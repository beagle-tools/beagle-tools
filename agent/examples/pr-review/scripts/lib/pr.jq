# Shared definitions over the GraphQL answer `pr-facts.sh` saves as
# facts.json (`.data.viewer`, `.data.repository.pullRequest`). Used by
# facts.jq (the reviewer's facts.md), gates.jq (skip or review) and
# pr-approve.sh (the re-check before posting).

def pr: .data.repository.pullRequest;
def me: .data.viewer.login;

# A review or comment author, as the reviewer sees it.
def who:
  if . == null then "@ghost (person)"
  elif .__typename == "Bot" then "@\(.login) (bot)"
  else "@\(.login) (person)" end;
def person: .author != null and .author.__typename != "Bot";

# Every check on the head commit, as {name, result}.
def checks:
  [(pr.commits.nodes[0].commit.statusCheckRollup.contexts.nodes // [])[]
   | {name: (.name // .context // "?"),
      result: (.conclusion // .state // .status // "PENDING")}];
def failed:
  .result | IN("FAILURE", "ERROR", "TIMED_OUT", "CANCELLED",
               "ACTION_REQUIRED", "STARTUP_FAILURE");
def failing: [checks[] | select(failed) | .name];

# People (not bots) whose latest deciding review asks for changes. A
# COMMENTED review does not clear an earlier CHANGES_REQUESTED.
def blocking_reviewers:
  [pr.reviews.nodes[]
   | select(person and (.state | IN("APPROVED", "CHANGES_REQUESTED", "DISMISSED")))]
  | group_by(.author.login) | map(last)
  | map(select(.state == "CHANGES_REQUESTED") | "@" + .author.login);

# Whether the gh user already approved commit `sha`.
def approved_by_me($sha):
  me as $me
  | any(pr.reviews.nodes[];
        .author.login == $me and .state == "APPROVED" and .commit.oid == $sha);

# Why this PR is not reviewed at all, or "" to review it.
def skip_reason:
  pr as $p
  | if $p == null then "not found"
    elif $p.state == "MERGED" then "merged"
    elif $p.state == "CLOSED" then "closed"
    elif $p.isDraft then "draft"
    elif (blocking_reviewers | length) > 0 then
      "changes requested by " + (blocking_reviewers | join(", "))
    elif approved_by_me($p.headRefOid) then
      "you already approved \($p.headRefOid[0:7]) and nothing was pushed since"
    else "" end;

# The open PR the base branch comes from, when this PR is stacked.
def stacked_on:
  pr as $p
  | if $p.baseRefName == .data.repository.defaultBranchRef.name then null
    else ($p.baseRef.associatedPullRequests.nodes // [])[0].number end;
