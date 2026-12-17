//! `beagle crew gh api`'s GraphQL allowlist (`ghapi/graphql.rs`): reads,
//! the three review-thread mutations and everything else refused.

use super::ghapi::{args, call, no, ok, OWN};
use crate::ghapi::{classify, Kind};

const THREADS: &str =
    "query { repository(owner: \"acme\", name: \"widgets\") { pullRequest(number: 1) \
     { reviewThreads(first: 100) { nodes { id isResolved } } } } }";

#[test]
fn graphql_reads_are_allowed_in_any_shape_the_skills_use() {
    let read = call(Kind::GraphqlRead, "graphql", None);
    let q = format!("query={THREADS}");
    assert_eq!(ok(&["graphql", "-f", &q]), read);
    let vars = "query=query($owner:String!,$repo:String!,$pr:Int!){ repository(owner:$owner, \
                name:$repo){ pullRequest(number:$pr){ title } } }";
    assert_eq!(
        ok(&["graphql", "-F", "owner=o", "-F", "repo=r", "-F", "pr=1", "-f", vars]),
        read
    );
    // Any repo: a read can't change anything.
    let other = "query={ repository(owner:\"other\", name:\"thing\") { id } }";
    assert_eq!(ok(&["graphql", "-f", other, "--paginate", "--slurp"]), read);
    // `mutation` in a string, a block string or a comment is no mutation.
    let hidden = "query=# mutation { mergePullRequest }\nquery Q { search(query: \"mutation \
                  {\", type: ISSUE, first: 1) { issueCount } a: viewer { login } \
                  b: viewer { bio } } fragment F on User { name }";
    assert_eq!(ok(&["graphql", "-f", hidden, "-q", ".data"]), read);
    let block = "query={ viewer { login(x: \"\"\"mutation { x }\"\"\") } }";
    assert_eq!(ok(&["graphql", "--raw-field", block, "-X", "POST"]), read);
}

#[test]
fn the_three_review_thread_mutations_are_allowed_with_their_thread() {
    let literal = "query=mutation { resolveReviewThread(input: {threadId: \"PRRT_x\"}) \
                   { thread { isResolved } } }";
    assert_eq!(
        ok(&["graphql", "-f", literal]),
        call(Kind::GraphqlMutation, "resolveReviewThread", Some("PRRT_x"))
    );
    let var = "query=mutation($id:ID!){ resolveReviewThread(input:{threadId:$id}){ \
               thread{ isResolved } } }";
    assert_eq!(
        ok(&["graphql", "-f", var, "-f", "id=PRRT_x"]),
        call(Kind::GraphqlMutation, "resolveReviewThread", Some("PRRT_x"))
    );
    let un = "query=mutation { done: unresolveReviewThread(input: {threadId: \"PRRT_y\"}) \
              @include(if: true) { thread { id } } }";
    assert_eq!(
        ok(&["graphql", "-f", un]),
        call(
            Kind::GraphqlMutation,
            "unresolveReviewThread",
            Some("PRRT_y")
        )
    );
    let reply = "query=mutation($t:ID!,$b:String!){ addPullRequestReviewThreadReply(input:\
                 {pullRequestReviewThreadId:$t, body:$b}) { comment { id } } }";
    assert_eq!(
        ok(&[
            "graphql",
            "-f",
            reply,
            "-F",
            "t=PRRT_z",
            "-f",
            "b=Fixed in abc."
        ]),
        call(
            Kind::GraphqlMutation,
            "addPullRequestReviewThreadReply",
            Some("PRRT_z")
        )
    );
}

#[test]
fn graphql_beyond_the_three_mutations_is_refused() {
    let refuse = |doc: &str, rest: &[&str]| {
        let q = format!("query={doc}");
        let mut a = vec!["graphql", "-f", q.as_str()];
        a.extend_from_slice(rest);
        no(&a)
    };
    let merge =
        "mutation { mergePullRequest(input: {pullRequestId: \"PR_1\"}) { clientMutationId } }";
    assert!(refuse(merge, &[]).contains("`mergePullRequest` is not allowed"));
    let two = "mutation { a: resolveReviewThread(input: {threadId: \"T1\"}) { clientMutationId } \
               b: unresolveReviewThread(input: {threadId: \"T2\"}) { clientMutationId } }";
    assert!(refuse(two, &[]).contains("one mutation at a time"));
    let sneaky = "mutation { resolveReviewThread(input: {threadId: \"T1\"}) { thread { id } } \
                  deleteRef(input: {refId: \"R\"}) { clientMutationId } }";
    assert!(refuse(sneaky, &[]).contains("resolveReviewThread, deleteRef"));
    let mixed = "query A { viewer { login } } mutation B { mergePullRequest(input: {}) { x } }";
    assert!(refuse(mixed, &["-f", "operationName=B"]).contains("that one mutation"));
    let spread = "mutation { ...M } fragment M on Mutation { mergePullRequest(input: {}) { x } }";
    assert!(refuse(spread, &[]).contains("that one mutation"));
    let inline = "mutation { ... on Mutation { mergePullRequest(input: {}) { x } } }";
    assert!(refuse(inline, &[]).contains("fragments are not allowed"));
    let sub = "subscription { x }";
    assert!(refuse(sub, &[]).contains("subscriptions"));
    let whole_input = "mutation($input: ResolveReviewThreadInput!) { resolveReviewThread(input: \
                       $input) { thread { id } } }";
    assert!(refuse(whole_input, &["-F", "input[threadId]=T"]).contains("give the thread id"));
    let var =
        "mutation($id: ID!) { resolveReviewThread(input: {threadId: $id}) { thread { id } } }";
    assert!(refuse(var, &[]).contains("-f id="));
    assert!(refuse(var, &["-f", "id=a b"]).contains("not a review thread id"));
    assert!(refuse("{ viewer { login }", &[]).contains("incomplete"));
    assert!(refuse("query { a(x: \"open) }", &[]).contains("unterminated"));
    assert!(refuse("hello", &[]).contains("not a GraphQL document"));
    let r = classify(&args(&["graphql", "-f", "query={ a }", "-X", "GET"]), OWN).unwrap_err();
    assert_eq!(
        (r.kind, r.reason.as_str()),
        (Some(Kind::GraphqlRead), "GraphQL goes by POST")
    );
    // A refused document with a mutation in it is audited as one.
    let r = classify(&args(&["graphql", "-f", &format!("query={merge}")]), OWN).unwrap_err();
    assert_eq!(r.kind, Some(Kind::GraphqlMutation));
    assert_eq!(r.endpoint.as_deref(), Some("graphql"));
    assert!(no(&["graphql", "-f", "q={ a }"]).contains("one `-f query=…`"));
}
