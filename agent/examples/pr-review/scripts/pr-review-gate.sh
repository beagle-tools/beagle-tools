#!/bin/sh
# pr-review/pr-review: the gate in front of the reviewer.
#
# With a `pr` param, queues that PR in Tandem's terminal review queue
# (`beagle tandem add --no-kick`: this job is the reviewer, so the config's
# `kick` must not start a second one), then claims queued PRs until it has
# claimed that one. `claim` always takes the OLDEST queued PR, so anything
# queued before it is claimed (and reviewed) first. Without `pr` it drains
# the queue. Before queueing a named PR, and again for each claimed one, it
# reads the PR's facts (pr-facts.sh) and skips drafts, merged and closed
# PRs, a person's open "changes requested", and PRs you already approved
# with nothing pushed since. Every PR it keeps gets its own reviewer step,
# told its run id, context, facts (with the matching review guides) and
# dry_run through params.
#
# Env: AGENTD_PARAM_PR (optional), AGENTD_PARAM_DRY_RUN (default false),
# PR_REVIEW_GUIDES (default ~/.config/beagle/pr-review/guides),
# AGENTD_DATA_DIR, AGENTD_RUN_ID, AGENTD_CTL.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
OUT="${AGENTD_DATA_DIR:?no data dir}"
PR="${AGENTD_PARAM_PR:-}"
DRY_RUN="${AGENTD_PARAM_DRY_RUN:-false}"
GUIDES="${PR_REVIEW_GUIDES:-$HOME/.config/beagle/pr-review/guides}"
# A bound on one run's claims, so a flooded queue never fans out unbounded.
MAX_CLAIMS=10

CTL=${AGENTD_CTL:-}
case "${CTL%% *}" in
    *beagle) BEAGLE=${CTL%% *} ;;
    *) BEAGLE=beagle ;;
esac
[ -n "$CTL" ] || CTL="$BEAGLE agent"

stop() {
    echo "pr-review-gate: $1" >&2
    echo "pr-review: $1" > "$OUT/notify.txt"
    exit 1
}

want=""
if [ -n "$PR" ]; then
    case "$PR" in
        https://github.com/*/pull/*)
            rest=${PR#https://github.com/}
            rest=${rest%/}
            want="${rest%%/pull/*}#${rest##*/pull/}"
            ;;
        *) want=$PR ;;
    esac
    printf '%s' "$want" | grep -Eq '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+#[0-9]+$' \
        || stop "pr must be a PR URL or owner/repo#n, got '$PR'"
fi
case "$DRY_RUN" in
    true | false) ;;
    *) stop "dry_run must be true or false, got '$DRY_RUN'" ;;
esac
command -v "$BEAGLE" >/dev/null 2>&1 || stop "beagle is not on PATH (install it, then re-run)"
command -v gh >/dev/null 2>&1 || stop "gh is not on PATH (install it and gh auth login, then re-run)"
command -v jq >/dev/null 2>&1 || stop "jq is not on PATH (install it, then re-run)"

# facts <owner/repo#n> <dir>: writes the PR's facts into dir and prints
# why to skip it (nothing to review it). Fails when GitHub can't be read.
facts() {
    sh "$HERE/pr-facts.sh" "$1" "$2" 2>"$2.facts.err"
}

# guides <owner/repo#n> <dir>: copies the matching review guides into
# dir/guides and lists them at the end of dir/facts.md.
guides() {
    sh "$HERE/pr-guides.sh" "${1%%#*}" "$2/files.txt" "$GUIDES" > "$2/guides.txt"
    {
        printf '\n## Review guides for this PR\n\n'
        [ -s "$2/guides.txt" ] || echo "(none matched in $GUIDES)"
        while IFS= read -r guide; do
            mkdir -p "$2/guides"
            cp "$guide" "$2/guides/"
            echo "- $2/guides/$(basename "$guide")"
        done < "$2/guides.txt"
    } >> "$2/facts.md"
}

if [ -n "$PR" ]; then
    reason=$(facts "$want" "$OUT/precheck") \
        || stop "could not read $want from GitHub: $(cat "$OUT/precheck.facts.err")"
    if [ -n "$reason" ]; then
        echo "pr-review-gate: skipping $want: $reason"
        echo "pr-review: skipped $want ($reason)" > "$OUT/notify.txt"
        exit 0
    fi
    added=$("$BEAGLE" tandem add "$want" --by pr-review --no-kick 2>&1) \
        || stop "beagle tandem add $want failed: $added"
    echo "pr-review-gate: queued $want"
fi

n=0
started=0
found=""
while [ "$n" -lt "$MAX_CLAIMS" ]; do
    n=$((n + 1))
    err="$OUT/claim-$n.err"
    claimed=$("$BEAGLE" tandem claim --out "$OUT/review-$n" 2>"$err") \
        || stop "beagle tandem claim failed: $(cat "$err")"
    [ -n "$claimed" ] || break

    run_id=${claimed%% *}
    context=${claimed#* }
    label=$(sed -n 's/^claimed //p' "$err" | tail -n 1)
    echo "pr-review-gate: claimed ${label:-a PR} as run $run_id"
    dir=$(dirname "$context")
    if ! reason=$(facts "$label" "$dir"); then
        "$BEAGLE" tandem fail --run "$run_id" --error "could not read the PR from GitHub" || true
        stop "could not read ${label:-run $run_id} from GitHub: $(cat "$dir.facts.err")"
    fi
    if [ -n "$reason" ]; then
        echo "pr-review-gate: skipping $label: $reason"
        "$BEAGLE" tandem fail --run "$run_id" --error "skipped: $reason" || true
        if [ "$label" = "$want" ]; then
            found=yes
            break
        fi
        continue
    fi
    guides "$label" "$dir"
    if ! $CTL run pr-review/pr-reviewer --parent "$AGENTD_RUN_ID" \
        --param "run=$run_id" --param "context=$context" --param "facts=$dir/facts.md" \
        --param "pr=$label" --param "dry_run=$DRY_RUN"; then
        # Best effort: the stop below is the error that matters.
        "$BEAGLE" tandem fail --run "$run_id" --error "could not start the reviewer" || true
        stop "could not start the reviewer for ${label:-run $run_id}"
    fi
    started=$((started + 1))
    if [ -n "$want" ] && [ "$label" = "$want" ]; then
        found=yes
        break
    fi
done

if [ -z "$want" ]; then
    echo "pr-review-gate: started $started reviewer(s); queue drained or $MAX_CLAIMS reached"
    exit 0
fi
if [ -n "$found" ] && [ -n "$reason" ]; then
    echo "pr-review-gate: $want changed before its review started; skipped"
    exit 0
fi
if [ -n "$found" ]; then
    echo "pr-review-gate: reviewer started for $want"
    exit 0
fi
if grep -hFq "could not fetch $want" "$OUT"/claim-*.err 2>/dev/null; then
    stop "could not fetch $want: is gh logged in with access to it? (beagle tandem list shows why)"
fi
if [ "$n" -ge "$MAX_CLAIMS" ] && [ -n "$claimed" ]; then
    stop "claimed $MAX_CLAIMS older queued PRs before reaching $want; run the job again"
fi
# Someone else's reviewer (a kick or a scheduled drain) claimed it first.
echo "pr-review-gate: $want was claimed by another reviewer; nothing more to do"
