#!/bin/sh
# pr-review: the facts about one PR that `beagle tandem claim`'s context
# leaves out, from one read-only GraphQL call: whether each review thread
# is resolved or outdated, who is a bot, CI results, mergeability, the base
# branch (stacked PRs), every review with its commit, and the gh user.
#
#   sh pr-facts.sh <owner/repo#n> <out dir>
#
# Writes <out>/facts.json (the raw answer), <out>/facts.md (for the
# reviewer) and <out>/files.txt (changed paths, for the guides). Prints why
# the PR should be skipped (draft, merged, closed, a person's open "changes
# requested", already approved by you at its head), or nothing to review
# it. Exits non-zero when GitHub cannot be read. Needs gh and jq.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
pr=${1:?usage: pr-facts.sh <owner/repo#n> <out dir>}
out=${2:?usage: pr-facts.sh <owner/repo#n> <out dir>}
slug=${pr%%#*}
number=${pr##*#}
mkdir -p "$out"

# A read: agentd's gh guard lets GraphQL queries through, never mutations.
# shellcheck disable=SC2016 # GraphQL variables, not shell ones
query='query($owner: String!, $name: String!, $number: Int!) {
  viewer { login }
  repository(owner: $owner, name: $name) {
    nameWithOwner
    defaultBranchRef { name }
    pullRequest(number: $number) {
      number state isDraft mergeable mergeStateStatus
      headRefOid baseRefName viewerDidAuthor
      author { __typename login }
      baseRef { associatedPullRequests(first: 1, states: [OPEN]) { nodes { number } } }
      reviews(last: 100) {
        nodes { state author { __typename login } commit { oid } }
      }
      reviewThreads(first: 100) {
        nodes {
          isResolved isOutdated path line originalLine
          comments(first: 20) { nodes { author { __typename login } body url } }
        }
      }
      files(first: 100) { nodes { path } }
      commits(last: 1) {
        nodes { commit { statusCheckRollup {
          state
          contexts(first: 100) { nodes {
            __typename
            ... on CheckRun { name conclusion status }
            ... on StatusContext { context state }
          } }
        } } }
      }
    }
  }
}'

gh api graphql -f query="$query" -f owner="${slug%%/*}" -f name="${slug#*/}" \
    -F number="$number" > "$out/facts.json"
jq -e '.data.repository.pullRequest' "$out/facts.json" > /dev/null || {
    echo "pr-facts: GitHub has no PR $pr" >&2
    exit 1
}
jq -r '.data.repository.pullRequest.files.nodes[].path' "$out/facts.json" > "$out/files.txt"
jq -r -L "$here/lib" -f "$here/lib/facts.jq" "$out/facts.json" > "$out/facts.md"
jq -r -L "$here/lib" -f "$here/lib/gates.jq" "$out/facts.json"
