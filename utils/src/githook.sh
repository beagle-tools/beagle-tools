#!/bin/sh
# The git hook dispatcher agent sessions run under (agentd's runs, crew's
# leads; beagle_utils::githook). git runs with core.hooksPath pointing at a
# directory holding this one file under every hook name. It does two things:
#
#   1. pre-push: refuses a push to main or master. The policy is written
#      into this file when the tool installs it (agentd: from
#      `protected_orgs:` in ~/.config/agentd/agentd.yaml), never read from
#      the environment, so a session cannot switch it off: `*` (the default,
#      no orgs configured) guards every remote; a list guards only those
#      orgs' repos, on any host (an SSH alias like `work:acme/widgets` still
#      names the org). Both the URL git passes and
#      `git ls-remote --get-url <remote>` are checked. With REFUSE_FORCE=1
#      (crew's leads) it also refuses, on a guarded remote, a push that
#      deletes a branch or is not a fast-forward of what the remote has
#      (a force push, however it is spelled on the command line).
#      ALLOW_MAIN (crew's `push-main` repo rule) lists host/owner/repo names
#      whose main or master may be pushed: only when the URL git pushes to
#      is that host (an SSH alias counts as its own host) and that path
#      (with or without .git); force and delete refusals still apply.
#   2. every hook: runs the repo's OWN hook of the same name afterwards —
#      its local core.hooksPath (husky) or .git/hooks — so overriding
#      hooksPath never skips a repo's secret scan or lint.
set -u
name=$(basename "$0")
WHO='__GUARD_WHO__'
PROTECTED_ORGS='__GUARD_PROTECTED_ORGS__'
REFUSE_FORCE='__GUARD_REFUSE_FORCE__'
ALLOW_MAIN='__GUARD_ALLOW_MAIN__'

# URL $1 as host/path, lower-cased, without user, port, .git or a trailing
# slash: https://[user@]host[:port]/path, ssh://[user@]host[:port]/path or
# [user@]host:path (an SSH alias is its own host). Nothing for a local path.
url_key() {
  url=$(printf '%s' "${1:-}" | tr '[:upper:]' '[:lower:]')
  url=${url%/}
  url=${url%.git}
  case "$url" in
    file://*|/*|.*) return 0 ;;
    *://*/*) rest=${url#*://}; host=${rest%%/*}; path=${rest#*/} ;;
    *://*) return 0 ;;
    *:*) host=${url%%:*}; path=${url#*:} ;;
    *) return 0 ;;
  esac
  case "$host" in */*) return 0 ;; esac
  host=${host##*@}
  host=${host%%:*}
  [ -n "$host" ] && printf '%s/%s' "$host" "${path#/}"
}

# Whether pushing main or master to URL $1 is allowed by ALLOW_MAIN.
main_allowed() {
  [ -n "$ALLOW_MAIN" ] || return 1
  key=$(url_key "${1:-}")
  [ -n "$key" ] || return 1
  for repo in $ALLOW_MAIN; do
    [ "$key" = "$repo" ] && return 0
  done
  return 1
}

# Whether a push to remote $1 (a name or URL) at URL $2 is guarded.
guarded() {
  [ "$PROTECTED_ORGS" = "*" ] && return 0
  urls=$(printf '%s\n%s\n' "${2:-}" "$(git ls-remote --get-url "${1:-}" 2>/dev/null)" |
    tr '[:upper:]' '[:lower:]')
  for org in $(printf '%s' "$PROTECTED_ORGS" | tr ',' ' ' | tr '[:upper:]' '[:lower:]'); do
    for url in $urls; do
      case "$url" in
        *[:/]"$org"/*) return 0 ;;
      esac
    done
  done
  return 1
}

input=""
if [ "$name" = "pre-push" ]; then
  input=$(cat)
  if guarded "${1:-}" "${2:-}"; then
    printf '%s\n' "$input" | while read -r _lref lsha rref rsha; do
      [ -n "$rref" ] || continue
      case "$rref" in
        refs/heads/main|refs/heads/master)
          if ! main_allowed "${2:-}"; then
            echo "$WHO: BLOCKED push to ${rref#refs/heads/} on ${2:-${1:-}} — agent runs never push to main directly; push a branch and open a PR" >&2
            exit 1
          fi ;;
      esac
      [ "$REFUSE_FORCE" = 1 ] || continue
      case "$lsha" in
        *[!0]*) ;;
        *) echo "$WHO: BLOCKED deleting $rref on ${2:-${1:-}} — agent sessions never delete remote branches" >&2
           exit 1 ;;
      esac
      case "$rsha" in
        *[!0]*)
          if ! git merge-base --is-ancestor "$rsha" "$lsha" 2>/dev/null; then
            echo "$WHO: BLOCKED non-fast-forward (force) push to $rref on ${2:-${1:-}} — agent sessions never force push; fetch, rebase or merge, then push again" >&2
            exit 1
          fi ;;
      esac
    done || exit 1
  fi
fi

# The repo's own hook: a repo-local hooksPath (relative paths are from the
# worktree top, where git runs hooks), else the common .git/hooks.
own=$(git config --local --get core.hooksPath 2>/dev/null || true)
[ -n "$own" ] || own="$(git rev-parse --git-common-dir 2>/dev/null)/hooks"
hook="$own/$name"
[ -x "$hook" ] || exit 0
if [ "$name" = "pre-push" ]; then
  printf '%s\n' "$input" | "$hook" "$@"
else
  exec "$hook" "$@"
fi
