#!/bin/sh
# baseline/worktree-vacuum: removes git worktrees whose pull request is done.
#
# For every linked worktree on a branch, in the checkouts BASELINE_REPOS
# finds (see lib/repos.sh), it asks GitHub for that branch's newest PR.
# The worktree and its local branch go only when ALL of these hold:
#   - the PR is MERGED or CLOSED, and has been for VACUUM_GRACE_HOURS
#     (default 24), so a PR you just merged keeps its worktree a while;
#   - the worktree's commit is the PR's head commit: nothing was added
#     after the PR, so everything in it is on GitHub;
#   - the worktree has no uncommitted or untracked changes.
# Anything else is kept and logged with why. `-p dry_run=true` only reports.
set -eu
. "$(dirname "$0")/lib/repos.sh"

GRACE=$(( ${VACUUM_GRACE_HOURS:-24} * 3600 ))
DRY=${AGENTD_PARAM_DRY_RUN:-false}
now=$(date +%s)
removed=0
kept=0

# One worktree: <repo> <path> <head sha> <branch>.
vacuum_one() {
    repo=$1 wt=$2 head=$3 branch=$4
    if [ -n "$(git -C "$wt" status --porcelain 2>/dev/null)" ]; then
        echo "worktree-vacuum: keep $wt — uncommitted changes"
        kept=$((kept + 1)); return 0
    fi
    pr=$(cd "$repo" && gh pr list --head "$branch" --state all --limit 1 \
            --json number,state,headRefOid,closedAt \
            --jq '.[] | [.number, .state, .headRefOid, (.closedAt // "")] | @tsv' 2>/dev/null) || {
        echo "worktree-vacuum: keep $wt — could not ask GitHub about $branch"
        kept=$((kept + 1)); return 0
    }
    if [ -z "$pr" ]; then
        echo "worktree-vacuum: keep $wt — no PR for $branch"
        kept=$((kept + 1)); return 0
    fi
    num=$(echo "$pr" | cut -f1) state=$(echo "$pr" | cut -f2)
    pr_head=$(echo "$pr" | cut -f3) closed=$(echo "$pr" | cut -f4)
    case "$state" in
        MERGED | CLOSED) ;;
        *) echo "worktree-vacuum: keep $wt — PR #$num is $state"; kept=$((kept + 1)); return 0 ;;
    esac
    if [ "$head" != "$pr_head" ]; then
        echo "worktree-vacuum: keep $wt — its commit is not PR #$num's head (work after the PR?)"
        kept=$((kept + 1)); return 0
    fi
    closed_at=$(iso_to_epoch "$closed")
    if [ -z "$closed_at" ] || [ $((now - closed_at)) -lt "$GRACE" ]; then
        echo "worktree-vacuum: keep $wt — PR #$num $state less than ${VACUUM_GRACE_HOURS:-24}h ago"
        kept=$((kept + 1)); return 0
    fi
    if [ "$DRY" = true ]; then
        echo "worktree-vacuum: would remove $wt ($branch, PR #$num $state)"
        return 0
    fi
    git -C "$repo" worktree remove "$wt"
    git -C "$repo" branch -D "$branch" >/dev/null
    echo "worktree-vacuum: removed $wt ($branch, PR #$num $state)"
    removed=$((removed + 1))
}

for repo in $(baseline_repos); do
    git -C "$repo" worktree prune
    # Porcelain blocks: `worktree <path>`, `HEAD <sha>`, `branch refs/heads/<b>`
    # (or `detached`), then a blank line. The first block is the checkout itself.
    list=$(git -C "$repo" worktree list --porcelain | awk '
        /^worktree / { path = substr($0, 10); head = ""; branch = "" }
        /^HEAD /     { head = $2 }
        /^branch /   { branch = substr($2, 12) }
        /^$/         { if (n++ && branch != "") print path "\t" head "\t" branch; path = "" }
        END          { if (n++ && branch != "" && path != "") print path "\t" head "\t" branch }')
    [ -n "$list" ] || continue
    tab=$(printf '\t')
    # A here-document, not a pipe, so the counters survive the loop.
    while IFS="$tab" read -r w h b; do
        vacuum_one "$repo" "$w" "$h" "$b"
    done <<EOF
$list
EOF
done

echo "worktree-vacuum: done ($removed removed, $kept kept)"
if [ "$removed" -gt 0 ]; then
    echo "removed $removed worktree(s) whose PR is done" > "$AGENTD_DATA_DIR/notify.txt"
fi
