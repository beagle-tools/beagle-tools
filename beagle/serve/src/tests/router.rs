// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{json, Value};

use super::*;
use crate::api::server_mode::{Checks, ServerMode, Startup};

pub(crate) const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn ctx() -> Ctx {
    Ctx::new(Token::parse(TOKEN).unwrap(), unavailable())
}

/// Stores that all fail to resolve, for tests that never reach one.
pub(crate) fn unavailable() -> Stores {
    Stores {
        scout: Err("none in tests".into()),
        rca: Err("none in tests".into()),
        recap: Err("none in tests".into()),
        standup: Err("none in tests".into()),
        tandem: Err("none in tests".into()),
        rex: Err("none in tests".into()),
        agent: Err("none in tests".into()),
        agent_investigations: None,
    }
}

fn bearer() -> String {
    format!("Bearer {TOKEN}")
}

#[test]
fn health_needs_no_token() {
    let r = handle(&ctx(), &Request::get("/v1/health", None));
    assert_eq!(r.status, 200);
    assert_eq!(r.body, json!({"ok": true}));
}

#[test]
fn everything_else_needs_the_token() {
    for path in ["/v1/version", "/v1/nope", "/", "/v1/health/x"] {
        let r = handle(&ctx(), &Request::get(path, None));
        assert_eq!(r.status, 401, "{path}");
        assert_eq!(r.body["error"]["code"], "unauthorized");
    }
}

#[test]
fn a_wrong_token_is_401() {
    let wrong = format!("Bearer {}", TOKEN.replace('f', "e"));
    let r = handle(&ctx(), &Request::get("/v1/version", Some(&wrong)));
    assert_eq!(r.status, 401);
}

#[test]
fn version_with_the_token() {
    let r = handle(&ctx(), &Request::get("/v1/version", Some(&bearer())));
    assert_eq!(r.status, 200);
    assert_eq!(r.body["api"], 1);
    assert_eq!(r.body["beagle"], env!("CARGO_PKG_VERSION"));
    assert_eq!(r.body["tools"][0], "scout");
}

#[test]
fn unknown_paths_are_404_once_authenticated() {
    let r = handle(&ctx(), &Request::get("/v1/nope", Some(&bearer())));
    assert_eq!(r.status, 404);
    assert_eq!(r.body["error"]["code"], "not_found");
}

#[test]
fn writes_are_405_even_without_a_token() {
    let mut req = Request::get("/v1/version", None);
    req.method = Method::Other("POST".into());
    let r = handle(&ctx(), &req);
    assert_eq!(r.status, 405);
    assert_eq!(r.body["error"]["code"], "method_not_allowed");
}

#[test]
fn an_unresolved_store_is_500_with_the_reason() {
    let r = handle(&ctx(), &Request::get("/v1/scout/projects", Some(&bearer())));
    assert_eq!(r.status, 500);
    assert_eq!(
        r.body["error"]["message"],
        "scout store unavailable: none in tests"
    );
}

#[test]
fn server_mode_needs_the_token_and_a_reader() {
    #[allow(clippy::unnecessary_wraps)] // a Reader returns a Result
    fn on() -> Result<ServerMode, String> {
        Ok(ServerMode {
            on: true,
            since: Some(1_800_000_000),
            until: Some(4_000_000_000),
            lid: true,
            startup: Some(Startup {
                file: "run.sh".into(),
                running: true,
            }),
            checks: Some(Checks {
                checked_at: 1_800_000_060,
                ok: 3,
                warnings: vec!["certificate: 9 days left".into()],
                failures: vec![],
            }),
        })
    }
    fn broken() -> Result<ServerMode, String> {
        Err("no home directory".into())
    }
    let path = "/v1/server-mode";
    assert_eq!(handle(&ctx(), &Request::get(path, None)).status, 401);
    let r = handle(&ctx(), &Request::get(path, Some(&bearer())));
    assert_eq!(r.status, 500, "no reader wired");

    let r = handle(
        &ctx().with_server_mode(on),
        &Request::get(path, Some(&bearer())),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.body["on"], true);
    assert_eq!(r.body["since"], "2027-01-15T08:00:00Z");
    assert!(r.body["seconds_left"].as_i64().unwrap() > 0);
    assert_eq!(r.body["lid"], true);
    assert_eq!(
        r.body["startup"],
        json!({"file": "run.sh", "running": true})
    );
    assert_eq!(r.body["checks"]["ok"], 3);
    assert_eq!(r.body["checks"]["warnings"][0], "certificate: 9 days left");

    let r = handle(
        &ctx().with_server_mode(broken),
        &Request::get(path, Some(&bearer())),
    );
    assert_eq!(r.status, 500);
    assert_eq!(r.body["error"]["message"], "server mode: no home directory");
}

#[test]
fn server_mode_off_and_past_its_end() {
    let off = ServerMode::default().to_json(100);
    assert_eq!(
        off,
        json!({"on": false, "since": null, "until": null, "seconds_left": null,
               "lid": false, "startup": null, "checks": null})
    );
    let mode = ServerMode {
        on: true,
        since: Some(0),
        until: Some(50),
        ..ServerMode::default()
    };
    assert_eq!(mode.to_json(100)["seconds_left"], 0, "never negative");
    let forever = ServerMode {
        on: true,
        since: Some(0),
        ..ServerMode::default()
    };
    assert_eq!(forever.to_json(100)["seconds_left"], Value::Null);
}

#[test]
fn only_rex_open_takes_a_post_outside_devices() {
    let fake = Arc::new(crate::api::rex_open::tests::Fake::default());
    let ctx = ctx().with_rex(fake.clone());
    let open = "/v1/rex/sessions/session%3A01a251ad-b1ef-7c3c-80b1-efb0837c514b/open";
    let post = |path: &str, auth: Option<&str>| {
        handle(&ctx, &Request::new(Method::Post, path, auth, None))
    };
    assert_eq!(post(open, None).status, 401);
    assert_eq!(post("/v1/rex/sessions", Some(&bearer())).status, 405);
    assert_eq!(
        post("/v1/rex/sessions/x/close", Some(&bearer())).status,
        405
    );
    let r = post(open, Some(&bearer()));
    assert_eq!((r.status, r.body.clone()), (202, json!({"queued": true})));
    let bad = post("/v1/rex/sessions/nope/open", Some(&bearer()));
    assert_eq!(bad.status, 400);
    let get = handle(&ctx, &Request::get(open, Some(&bearer())));
    assert_eq!(get.status, 500, "a GET goes to the read-only rex store");
}
