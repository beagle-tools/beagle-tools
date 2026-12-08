// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]
//! A run's detail (its chain and write-up), and the routes end to end over
//! a loopback socket. The fixture is `tests/agent.rs`'s.

use serde_json::{json, Value};

use super::super::tests::{fixture, get};

#[test]
fn a_run_comes_with_its_whole_chain_and_its_write_up() {
    let (dir, ids) = fixture();
    let body = get(dir.path(), &format!("/v1/agent/runs/{}", ids.context)).unwrap();
    assert_eq!(body["run"]["id"], ids.context.as_str());
    assert_eq!(body["run"]["live"], false);
    assert_eq!(body["run"]["workdir"], "/work");
    assert_eq!(body["children"][0]["id"], ids.implement.as_str());
    assert_eq!(body["chain"]["root_run_id"], ids.root.as_str());
    let chain: Vec<(&str, u64)> = body["chain"]["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["id"].as_str().unwrap(), r["depth"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        chain,
        [
            (ids.root.as_str(), 0),
            (ids.context.as_str(), 1),
            (ids.implement.as_str(), 2)
        ]
    );
    // A step with no write-up of its own shows the chain's.
    assert_eq!(body["writeup"]["kind"], "chain");
    assert_eq!(body["writeup"]["markdown"], "# Chain\n");

    let root = get(dir.path(), &format!("/v1/agent/runs/{}", ids.root)).unwrap();
    assert_eq!(root["run"]["params"], json!({ "ticket": "ABC-123" }));
    assert_eq!(root["writeup"]["kind"], "run");

    let step = get(dir.path(), &format!("/v1/agent/runs/{}", ids.implement)).unwrap();
    assert_eq!(step["writeup"]["kind"], "step");
    assert_eq!(step["writeup"]["truncated"], false);
    assert_eq!(step["headline"], "build failed");
    assert_eq!(step["run"]["params"], json!({}));
    assert_eq!(step["children"], json!([]));
    let events = step["events"].as_array().unwrap();
    assert_eq!(events.len(), 20);
    assert_eq!(events[19]["body"], "step 29");
    assert_eq!(events[19]["source"], "build");

    assert_eq!(
        get(dir.path(), "/v1/agent/runs/nope-1").unwrap_err().status,
        404
    );
}

#[test]
fn over_a_loopback_socket_the_documented_shape_comes_back() {
    use std::io::{Read, Write};
    use std::sync::Arc;

    use crate::auth::Token;
    use crate::conn::{Connections, Limits};
    use crate::router::{tests::TOKEN, Ctx};

    let (dir, ids) = fixture();
    let mut stores = crate::router::tests::unavailable();
    stores.agent = Ok(dir.path().to_path_buf());
    let ctx = Arc::new(Ctx::new(Token::parse(TOKEN).unwrap(), stores));
    // Loopback only, plain HTTP (`tls: None` exists for exactly this).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let limits = Limits::default();
    let conns = Connections::new(limits.max);
    std::thread::spawn(move || crate::server::serve(&listener, &ctx, None, &conns, limits));
    let mut sock = std::net::TcpStream::connect(addr).unwrap();
    sock.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    write!(
        sock,
        "GET /v1/agent/runs/{}/log?lines=3 HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {TOKEN}\r\n\r\n",
        ids.implement
    )
    .unwrap();
    let mut out = String::new();
    sock.read_to_string(&mut out).unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["entries"].as_array().unwrap().len(), 3);
    assert_eq!(body["state"], "failed");
}
