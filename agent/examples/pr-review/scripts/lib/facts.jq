include "pr";
# facts.md: what the reviewer needs that `beagle tandem claim`'s context
# leaves out. Markdown, read alongside the context file.

def yesno: if . then "yes" else "no" end;
def indent: gsub("\n"; "\n  ");
def thread_place: "\(.path):\(.line // .originalLine // "?")";

. as $all
| pr as $p
| (checks) as $checks
| [
    "# Facts about \(.data.repository.nameWithOwner)#\($p.number) (read from GitHub when the gate ran)",
    "",
    "- you (the gh user): @\(me); your own PR: \($p.viewerDidAuthor | yesno)",
    "- author: \($p.author | who)",
    "- state: \($p.state); draft: \($p.isDraft | yesno)",
    "- head sha: \($p.headRefOid)",
    (stacked_on as $base
     | if $p.baseRefName == $all.data.repository.defaultBranchRef.name
       then "- base: `\($p.baseRefName)` (the default branch)"
       elif $base != null
       then "- base: `\($p.baseRefName)`, STACKED on #\($base) (still open); the default branch is `\($all.data.repository.defaultBranchRef.name)`"
       else "- base: `\($p.baseRefName)` (not the default branch `\($all.data.repository.defaultBranchRef.name)`; no open PR for it)" end),
    "- mergeable: \($p.mergeable) (merge state \($p.mergeStateStatus))",
    "- CI: \(pr.commits.nodes[0].commit.statusCheckRollup.state // "no checks")"
      + "; failing: \(failing | if length == 0 then "none" else join(", ") end)"
      + "; pending: \([$checks[] | select(.result | IN("PENDING", "QUEUED", "IN_PROGRESS", "EXPECTED", "WAITING", "REQUESTED")) | .name] | if length == 0 then "none" else join(", ") end)"
      + "; passed: \([$checks[] | select(.result | IN("SUCCESS", "NEUTRAL", "SKIPPED"))] | length)",
    "",
    "## Latest review per reviewer",
    "",
    ([$p.reviews.nodes[] | select(.author != null)] | group_by(.author.login) | map(last)
     | if length == 0 then "(none)"
       else .[] | "- \(.author | who): \(.state) at \((.commit.oid // "?")[0:7])" end),
    "",
    "## Open review threads (unresolved, not outdated): these still count",
    "",
    ([$p.reviewThreads.nodes[] | select((.isResolved or .isOutdated) | not)]
     | if length == 0 then "(none)"
       else .[] | "### \(thread_place) — \(.comments.nodes[0].url // "")\n\n"
         + ([.comments.nodes[] | "- \(.author | who): \(.body | indent)"] | join("\n")) + "\n" end),
    "",
    "## Resolved or outdated threads: done, ignore them",
    "",
    ([$p.reviewThreads.nodes[] | select(.isResolved or .isOutdated)]
     | if length == 0 then "(none)"
       else .[] | "- \(thread_place) — \(if .isResolved then "resolved" else "outdated" end) — \(.comments.nodes[0].url // "")" end),
    "",
    "## Changed files (\($p.files.nodes | length))",
    "",
    ($p.files.nodes[] | "- \(.path)")
  ]
| join("\n")
