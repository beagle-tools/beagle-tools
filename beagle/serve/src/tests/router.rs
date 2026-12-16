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
        sandbox: Err("none in tests".into()),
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
    assert!(r.body.get("machine").is_none(), "no machine, no key");
}

#[test]
fn version_names_the_machine_when_it_has_one() {
    let machine = crate::machine::Machine {
        id: "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f".into(),
        host: "Studio".into(),
    };
    let ctx = ctx().with_machine(std::sync::Arc::new(machine));
    let r = handle(&ctx, &Request::get("/v1/version", Some(&bearer())));
    assert_eq!(r.status, 200);
    assert_eq!(r.body["api"], 1);
    assert_eq!(
        r.body["machine"],
        json!({"id": "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f", "host": "Studio"})
    );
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
fn sandbox_is_read_only_and_needs_the_token() {
    let r = handle(&ctx(), &Request::get("/v1/sandbox", None));
    assert_eq!(r.status, 401);
    let r = handle(&ctx(), &Request::get("/v1/sandbox", Some(&bearer())));
    assert_eq!(r.status, 500);
    assert_eq!(
        r.body["error"]["message"],
        "sandbox store unavailable: none in tests"
    );
    let mut stop = Request::get("/v1/sandbox/fix-retry-3f9a", Some(&bearer()));
    stop.method = Method::Post;
    assert_eq!(handle(&ctx(), &stop).status, 405);
    let r = handle(&ctx(), &Request::get("/v1/version", Some(&bearer())));
    assert!(r.body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "sandbox"));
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
fn only_devices_takes_writes() {
    let open = "/v1/rex/sessions/session%3A01a251ad-b1ef-7c3c-80b1-efb0837c514b/open";
    for method in [Method::Post, Method::Put, Method::Delete] {
        for path in [open, "/v1/rex/sessions", "/v1/scout/projects"] {
            for auth in [None, Some(bearer())] {
                let r = handle(
                    &ctx(),
                    &Request::new(method.clone(), path, auth.as_deref(), None),
                );
                assert_eq!(r.status, 405, "{} {path}", method.as_str());
                assert_eq!(r.body["error"]["code"], "method_not_allowed");
            }
        }
    }
    let get = handle(&ctx(), &Request::get(open, Some(&bearer())));
    assert_eq!(get.status, 500, "a GET goes to the read-only rex store");
}

#[test]
fn server_mode_extend_needs_the_token_a_post_and_good_hours() {
    use crate::api::server_mode::ExtendError;
    #[allow(clippy::unnecessary_wraps, clippy::cast_possible_truncation)] // an Extender returns a Result
    fn extended(hours: f64) -> Result<ServerMode, ExtendError> {
        Ok(ServerMode {
            on: true,
            since: Some(1_800_000_000),
            until: Some(4_000_000_000 + (hours * 3600.0) as i64),
            ..ServerMode::default()
        })
    }
    fn off(_: f64) -> Result<ServerMode, ExtendError> {
        Err(ExtendError::Refused(
            "server mode is off — nothing to extend".into(),
        ))
    }
    fn broken(_: f64) -> Result<ServerMode, ExtendError> {
        Err(ExtendError::Failed("couldn't start caffeinate".into()))
    }
    fn never(_: f64) -> Result<ServerMode, ExtendError> {
        Err(ExtendError::Failed(
            "a bad request reached the extender".into(),
        ))
    }
    let path = "/v1/server-mode/extend";
    let post = |ctx: &Ctx, auth: Option<&str>, body: Value| {
        handle(ctx, &Request::new(Method::Post, path, auth, Some(&body)))
    };
    let two = json!({"hours": 2});

    // No token: 401, and the extender never runs.
    let guarded = ctx().with_server_mode_extend(never);
    assert_eq!(post(&guarded, None, two.clone()).status, 401);
    let wrong = format!("Bearer {}", TOKEN.replace('f', "e"));
    assert_eq!(post(&guarded, Some(&wrong), two.clone()).status, 401);

    // Happy path: the same JSON as GET /v1/server-mode, with the new end.
    let r = post(
        &ctx().with_server_mode_extend(extended),
        Some(&bearer()),
        json!({"hours": 1.5}),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["on"], true);
    assert_eq!(r.body["until"], "2096-10-02T08:36:40Z");
    assert!(r.body["seconds_left"].as_i64().unwrap() > 0);
    assert_eq!(r.body["lid"], false);

    // Off (or no timer): 409 with the reason.
    let r = post(
        &ctx().with_server_mode_extend(off),
        Some(&bearer()),
        two.clone(),
    );
    assert_eq!(r.status, 409);
    assert_eq!(r.body["error"]["code"], "not_extendable");
    assert_eq!(
        r.body["error"]["message"],
        "server mode is off — nothing to extend"
    );

    // Failed: 500.
    let r = post(
        &ctx().with_server_mode_extend(broken),
        Some(&bearer()),
        two.clone(),
    );
    assert_eq!(r.status, 500);
    assert_eq!(
        r.body["error"]["message"],
        "server mode: couldn't extend: couldn't start caffeinate"
    );
}

fn never(_: f64) -> Result<ServerMode, crate::api::server_mode::ExtendError> {
    Err(crate::api::server_mode::ExtendError::Failed(
        "a bad request reached the extender".into(),
    ))
}

#[allow(clippy::unnecessary_wraps)] // an Extender returns a Result
fn extended_a_day(_: f64) -> Result<ServerMode, crate::api::server_mode::ExtendError> {
    Ok(ServerMode {
        on: true,
        until: Some(4_000_000_000),
        ..ServerMode::default()
    })
}

#[test]
fn server_mode_extend_refuses_bad_bodies_and_methods() {
    let path = "/v1/server-mode/extend";
    let post = |ctx: &Ctx, auth: Option<&str>, body: Value| {
        handle(ctx, &Request::new(Method::Post, path, auth, Some(&body)))
    };
    let two = json!({"hours": 2});
    let guarded = ctx().with_server_mode_extend(never);
    // Bad bodies: 400, never reaching the extender.
    for bad in [
        json!({"hours": 0}),
        json!({"hours": -1}),
        json!({"hours": 24.01}),
        json!({"hours": "2"}),
        json!({}),
        json!({"hours": 2, "until": 5}),
        json!([2]),
    ] {
        let r = post(&guarded, Some(&bearer()), bad.clone());
        assert_eq!(r.status, 400, "{bad}");
        assert_eq!(r.body["error"]["code"], "bad_request");
    }
    assert_eq!(
        post(
            &ctx().with_server_mode_extend(extended_a_day),
            Some(&bearer()),
            json!({"hours": 24})
        )
        .status,
        200,
        "24 hours is the most"
    );

    // Not declared JSON: 415.
    let mut req = Request::new(Method::Post, path, Some(&bearer()), Some(&two));
    req.content_type = Some("text/plain".into());
    assert_eq!(handle(&guarded, &req).status, 415);

    // GET (or PUT) there: 405, Allow: POST.
    let r = handle(&guarded, &Request::get(path, Some(&bearer())));
    assert_eq!(r.status, 405);
    assert!(r.headers.contains(&("Allow", "POST".to_owned())));
    let r = handle(
        &guarded,
        &Request::new(Method::Put, path, Some(&bearer()), Some(&two)),
    );
    assert_eq!(r.status, 405);

    // No extender wired: 404.
    let r = post(&ctx(), Some(&bearer()), two);
    assert_eq!(r.status, 404);

    // POST on GET /v1/server-mode itself stays read-only.
    let r = handle(
        &ctx(),
        &Request::new(Method::Post, "/v1/server-mode", Some(&bearer()), None),
    );
    assert_eq!(r.status, 405);
}
