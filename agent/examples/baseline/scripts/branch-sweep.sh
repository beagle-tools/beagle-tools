#!/bin/sh
# baseline/branch-sweep: lists your old remote branches that no open PR uses.
#
# In every checkout BASELINE_REPOS finds (see lib/repos.sh), it fetches
# origin and looks at each branch there whose last commit is yours (the
# checkout's user.email) and older than SWEEP_MIN_AGE_DAYS (default 14).
# A branch with no open PR is listed in $AGENTD_DATA_DIR/branches.md.
# It never deletes anything: the list is for you to act on.
set -eu
. "$(dirname "$0")/lib/repos.sh"

MIN_AGE=$(( ${SWEEP_MIN_AGE_DAYS:-14} * 86400 ))
now=$(date +%s)
report="$AGENTD_DATA_DIR/branches.md"
found=0
repos=0
tab=$(printf '\t')

for repo in $(baseline_repos); do
    git -C "$repo" remote get-url origin >/dev/null 2>&1 || continue
    me=$(git -C "$repo" config user.email || true)
    [ -n "$me" ] || continue
    git -C "$repo" fetch --prune --quiet origin 2>/dev/null \
        || echo "branch-sweep: could not fetch $repo — using the branches it last saw"
    default=$(git -C "$repo" symbolic-ref --quiet --short refs/remotes/origin/HEAD 2>/dev/null || true)
    default=${default#origin/}
    branches=$(git -C "$repo" for-each-ref \
        --format="%(refname:lstrip=3)$tab%(committerdate:unix)$tab%(authoremail)" refs/remotes/origin)
    hits=""
    while IFS="$tab" read -r branch when email; do
        [ -n "$branch" ] || continue
        case "$branch" in HEAD | main | master | "$default") continue ;; esac
        [ "$email" = "<$me>" ] || continue
        [ $((now - when)) -ge "$MIN_AGE" ] || continue
        open=$(cd "$repo" && gh pr list --head "$branch" --state open --json number --jq length 2>/dev/null) || {
            echo "branch-sweep: could not ask GitHub about $branch in $repo — skipping it"
            continue
        }
        [ "$open" = 0 ] || continue
        days=$(( (now - when) / 86400 ))
        hits="$hits- \`$branch\` — last commit ${days} days ago\n"
        found=$((found + 1))
    done <<EOF
$branches
EOF
    if [ -n "$hits" ]; then
        repos=$((repos + 1))
        printf '## %s\n\n%b\n' "$repo" "$hits" >> "$report"
    fi
done

echo "branch-sweep: $found old branch(es) with no open PR in $repos checkout(s)"
if [ "$found" -gt 0 ]; then
    cat "$report"
    echo "$found old branch(es) with no open PR — see branches.md" > "$AGENTD_DATA_DIR/notify.txt"
fi
