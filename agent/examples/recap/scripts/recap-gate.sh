#!/bin/sh
# recap/recap: the gate in front of the recap writer.
#
# Before any model runs, checks that the `pr` param (if given) looks like a
# PR, that beagle and gh are installed and gh is logged in, and that the
# recap store `beagle recap path` prints is one the writer may edit. With
# no `pr`, it asks GitHub whether you have any PRs to recap and stops
# quietly when you have none. Then it starts recap-write.
#
# Env: AGENTD_PARAM_PR (optional), AGENTD_DATA_DIR, AGENTD_RUN_ID,
# AGENTD_CTL.
set -eu

OUT="${AGENTD_DATA_DIR:?no data dir}"
PR="${AGENTD_PARAM_PR:-}"
HERE=$(dirname "$0")
WRITER="$HERE/../recap-write.yaml"

CTL=${AGENTD_CTL:-}
case "${CTL%% *}" in
    *beagle) BEAGLE=${CTL%% *} ;;
    *) BEAGLE=beagle ;;
esac
[ -n "$CTL" ] || CTL="$BEAGLE agent"

stop() {
    echo "recap-gate: $1" >&2
    echo "recap: $1" > "$OUT/notify.txt"
    exit 1
}

if [ -n "$PR" ]; then
    printf '%s' "$PR" | grep -Eq '^(https://github\.com/[A-Za-z0-9._-]+/[A-Za-z0-9._-]+/pull/[0-9]+/?|[A-Za-z0-9._-]+/[A-Za-z0-9._-]+#[0-9]+)$' \
        || stop "pr must be a PR URL or owner/repo#n, got '$PR'"
fi
command -v "$BEAGLE" >/dev/null 2>&1 || stop "beagle is not on PATH (install it, then re-run)"
command -v gh >/dev/null 2>&1 || stop "gh is not installed: a recap needs the PR's diff (https://cli.github.com)"
gh auth status >/dev/null 2>&1 || stop "gh is not logged in: run gh auth login"

store=$("$BEAGLE" recap path 2>&1) || stop "beagle recap path failed: $store"
mkdir -p "$store" || stop "cannot create the recap store $store"

# The writer may only edit the store its manifest names. Claude Code
# writes a home path as ~/… and any other absolute path as //….
case "$store" in
    "$HOME"/*) rule="Edit(~/${store#"$HOME"/}/**)" ;;
    *) rule="Edit(/$store/**)" ;;
esac
grep -Fq -- "$rule" "$WRITER" \
    || stop "the writer may not edit the recap store $store: add '- $rule' to allowed_tools in recap-write.yaml"

since=$(date -v-7d +%F 2>/dev/null || date -d '7 days ago' +%F)

if [ -z "$PR" ]; then
    open=$(gh search prs --author @me --state open --limit 100 --json number --jq length 2>&1) \
        || stop "gh search prs failed: $open"
    merged=$(gh search prs --author @me --merged ">=$since" --limit 100 --json number --jq length 2>&1) \
        || stop "gh search prs failed: $merged"
    if [ "$open" = 0 ] && [ "$merged" = 0 ]; then
        echo "recap-gate: no open PRs and none merged since $since; nothing to recap"
        exit 0
    fi
fi

{
    echo "# Sources this run"
    echo
    echo "- recap store: $store"
    echo "- merged since: $since"
    echo "- scope: ${PR:-sweep of your open PRs and those merged since $since}"
} > "$OUT/sources.md"

echo "recap-gate: recap ${PR:-sweep} into $store; starting the writer"
if [ -n "$PR" ]; then
    $CTL run recap/recap-write --parent "$AGENTD_RUN_ID" --param "pr=$PR"
else
    $CTL run recap/recap-write --parent "$AGENTD_RUN_ID"
fi
