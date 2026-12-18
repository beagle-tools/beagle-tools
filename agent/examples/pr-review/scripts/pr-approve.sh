#!/bin/sh
# pr-review/pr-approve: the only step that writes to GitHub
# (`allow_github_writes: true`). The reviewer starts it last, with
# --parent <its run>, so its decision.json is in $AGENTD_PARENT_DATA_DIR.
#
# It re-reads the PR (pr-facts.sh) and posts an APPROVE review pinned to
# the reviewed head commit only when the decision is approve or
# approve_with_notes AND the PR is still open and not a draft, its head is
# still that commit, no person has an open "changes requested", it is not
# your own PR, no check failed that the reviewer did not judge, and you
# have not already approved that commit (so a re-run posts nothing).
# With dry_run=true it writes would-post.json instead of posting.
#
# Env: AGENTD_PARAM_PR, AGENTD_PARAM_DRY_RUN (default false),
# AGENTD_PARENT_DATA_DIR, AGENTD_DATA_DIR.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
OUT="${AGENTD_DATA_DIR:?no data dir}"
PR="${AGENTD_PARAM_PR:-}"
DRY_RUN="${AGENTD_PARAM_DRY_RUN:-false}"
DECISION="${AGENTD_PARENT_DATA_DIR:-}/decision.json"

stop() {
    echo "pr-approve: $1" >&2
    echo "pr-review: $1" > "$OUT/notify.txt"
    exit 1
}
short() { printf '%.7s' "$1"; }
# A clean end that posts nothing.
hold() {
    echo "pr-approve: $PR: $1; not approving"
    exit 0
}

printf '%s' "$PR" | grep -Eq '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+#[0-9]+$' \
    || stop "pr must be owner/repo#n, got '$PR'"
case "$DRY_RUN" in
    true | false) ;;
    *) stop "dry_run must be true or false, got '$DRY_RUN'" ;;
esac
command -v jq >/dev/null 2>&1 || stop "jq is not on PATH (install it, then re-run)"
[ -n "${AGENTD_PARENT_DATA_DIR:-}" ] || stop "no parent run: start it from the reviewer with --parent"
[ -f "$DECISION" ] || stop "the reviewer wrote no decision.json for $PR"
jq -e 'type == "object"' "$DECISION" > /dev/null 2>&1 || stop "decision.json for $PR is not a JSON object"

field() { jq -r "$1" "$DECISION"; }
action=$(field '.action // ""')
sha=$(field '.head_sha // ""')
summary=$(field '.summary // ""')
said=$(field '.pr // ""')
[ -z "$said" ] || [ "$said" = "$PR" ] || stop "decision.json is about $said, not $PR"

case "$action" in
    tandem) hold "the reviewer sent it to Tandem${summary:+ ($summary)}" ;;
    approve | approve_with_notes) ;;
    *) stop "decision.json has action '$action'; want approve, approve_with_notes or tandem" ;;
esac
printf '%s' "$sha" | grep -Eq '^[0-9a-f]{40}$' || stop "decision.json has no 40-hex head_sha"
[ "$(field '.risky // false')" = false ] || hold "the reviewer marked it risky"

# Fresh facts: the PR may have moved since the review.
reason=$(sh "$HERE/pr-facts.sh" "$PR" "$OUT/now" 2>"$OUT/now.err") \
    || stop "could not read $PR from GitHub: $(cat "$OUT/now.err")"
now="$OUT/now/facts.json"
q() { jq -r -L "$HERE/lib" "include \"pr\"; $1" "$now"; }

head=$(q 'pr.headRefOid')
if [ "$(q "approved_by_me(\"$sha\")")" = true ]; then
    echo "pr-approve: $PR: you already approved $(short "$sha"); nothing to post"
    exit 0
fi
[ -z "$reason" ] || hold "$reason"
[ "$head" = "$sha" ] || hold "new commits since the review ($(short "$sha") -> $(short "$head"))"
[ "$(q 'pr.viewerDidAuthor')" = false ] || hold "it is your own PR (GitHub does not let you approve it); the review is in Tandem"

# A check that failed after the review, which the reviewer never judged.
judged=$(jq -r '[.ci // "", (.notes // [])[]] | join("\n")' "$DECISION")
q 'failing[]' > "$OUT/failing.txt"
while IFS= read -r name; do
    printf '%s' "$judged" | grep -Fq -- "$name" || hold "check '$name' failed and the review did not judge it"
done < "$OUT/failing.txt"

if [ "$action" = approve ]; then
    body="LGTM"
else
    body=$(jq -r '(.notes // []) | map("- " + .) | join("\n")' "$DECISION")
    [ -n "$body" ] || stop "approve_with_notes needs at least one note"
    body=$(printf 'LGTM, with notes:\n\n%s' "$body")
fi

slug=${PR%%#*}
number=${PR##*#}
if [ "$DRY_RUN" = true ]; then
    jq -n --arg repo "$slug" --argjson number "$number" --arg sha "$sha" --arg body "$body" \
        '{repo: $repo, number: $number, event: "APPROVE", commit_id: $sha, body: $body}' \
        > "$OUT/would-post.json"
    echo "pr-approve: dry run: would approve $PR at $(short "$sha"); see $OUT/would-post.json"
    exit 0
fi

gh api -X POST "repos/$slug/pulls/$number/reviews" \
    -f event=APPROVE -f commit_id="$sha" -f body="$body" > "$OUT/posted.json" \
    || stop "GitHub refused the approval of $PR: $(cat "$OUT/posted.json")"
echo "pr-approve: approved $PR at $(short "$sha")"
