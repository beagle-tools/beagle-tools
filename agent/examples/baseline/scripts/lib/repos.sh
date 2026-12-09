# Shared by worktree-vacuum and branch-sweep (sourced, not run).
#
# BASELINE_REPOS: the directories to look for git checkouts in, separated by
# spaces (default ~/GitHub). A checkout is a directory holding a `.git`
# DIRECTORY up to three levels down (~/GitHub/<org>/<repo>); linked worktrees
# hold a `.git` FILE, so they are reached through their main checkout.

# Prints one main checkout per line.
baseline_repos() {
    for root in ${BASELINE_REPOS:-$HOME/GitHub}; do
        [ -d "$root" ] || continue
        find "$root" -maxdepth 3 -name .git -type d -prune 2>/dev/null \
            | sed 's#/\.git$##'
    done | sort -u
}

# Seconds since the epoch for an ISO 8601 UTC time (2026-12-01T10:00:00Z),
# with GNU date or BSD (macOS) date. Prints nothing when it cannot parse.
iso_to_epoch() {
    date -u -d "$1" +%s 2>/dev/null \
        || date -u -j -f '%Y-%m-%dT%H:%M:%SZ' "$1" +%s 2>/dev/null \
        || true
}
