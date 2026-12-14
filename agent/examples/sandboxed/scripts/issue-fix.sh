#!/bin/sh
# sandboxed/issue-fix: the host step in front of the sandboxed fix.
#
# Reads issue `issue` of `repo` with this Mac's `gh` into context.md in
# this run's data dir, then starts issue-fix-sandbox with --parent, so its
# plan inlines that file (`inputs: [context.md]`). The sandbox never sees
# a tracker token: whatever it needs from outside the repo is fetched here.
#
# Env: AGENTD_PARAM_REPO, AGENTD_PARAM_ISSUE, AGENTD_DATA_DIR,
# AGENTD_RUN_ID, AGENTD_CTL.
set -eu

OUT="${AGENTD_DATA_DIR:?no data dir}"
REPO="${AGENTD_PARAM_REPO:-acme/widgets}"
ISSUE="${AGENTD_PARAM_ISSUE:-}"
CTL=${AGENTD_CTL:-beagle agent}

stop() {
    echo "issue-fix: $1" >&2
    echo "issue-fix: $1" > "$OUT/notify.txt"
    exit 1
}

printf '%s' "$REPO" | grep -Eq '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$' \
    || stop "repo must be owner/name, got '$REPO'"
printf '%s' "$ISSUE" | grep -Eq '^[0-9]+$' \
    || stop "issue must be an issue number, got '$ISSUE'"
command -v gh >/dev/null 2>&1 || stop "gh is not on PATH (install it and run gh auth login)"

# A template, not --jq: the body stays as written, Markdown and all.
template='# {{.title}}

{{.url}}

{{.body}}
'
if ! gh issue view "$ISSUE" --repo "$REPO" --json title,url,body \
    --template "$template" > "$OUT/context.md" 2> "$OUT/gh.err"; then
    stop "could not read $REPO#$ISSUE: $(cat "$OUT/gh.err")"
fi
echo "issue-fix: wrote context.md for $REPO#$ISSUE"

$CTL run sandboxed/issue-fix-sandbox --parent "$AGENTD_RUN_ID" \
    --param "repo=$REPO" --param "issue=$ISSUE" \
    || stop "could not start issue-fix-sandbox"
echo "issue-fix: started issue-fix-sandbox"
