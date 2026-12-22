// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::auth::Token;
use crate::features::tests::{fake_beagle, runs};
use crate::features::Features;
use crate::http::{Method, Request, Response};
use crate::push::devices::DeviceStore;
use crate::router::tests::{unavailable, TOKEN};
use crate::router::{handle, Ctx};

const DEVICE: &str = "9b1deb4d-3b7d-4bad-9bdd-2b0d7b3dcb6d";

/// A context whose `features.toml` is `toml`, in a temp dir.
fn ctx_with(dir: &Path, toml: &str) -> (Ctx, PathBuf) {
    let file = dir.join("features.toml");
    std::fs::write(&file, toml).unwrap();
    let ctx = Ctx::new(Token::parse(TOKEN).unwrap(), unavailable())
        .with_features(Arc::new(Features::at(Some(file.clone()))));
    (ctx, file)
}

fn bearer() -> String {
    format!("Bearer {TOKEN}")
}

fn get(ctx: &Ctx, path: &str) -> Response {
    handle(ctx, &Request::get(path, Some(&bearer())))
}

fn put(ctx: &Ctx, path: &str, auth: Option<&str>, body: &Value) -> Response {
    handle(ctx, &Request::new(Method::Put, path, auth, Some(body)))
}

fn report() -> String {
    json!({
        "features": [{"id": "rca", "name": "RCA", "on": false, "core": false, "needs": [],
                      "uses": ["agent"], "needed_by": [], "summary": "Root-cause write-ups"}],
        "problems": [],
        "dry_run": false,
        "actions": [{"what": "beagle rca agent uninstall (com.beagle.agentd)", "ok": true,
                     "message": "not installed, skipped"}],
    })
    .to_string()
}

#[test]
fn get_lists_every_tool_as_the_file_says() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, file) = ctx_with(tmp.path(), "[features]\nrca = false\nbogus = false\n");
    assert_eq!(
        handle(&ctx, &Request::get("/v1/features", None)).status,
        401
    );
    let r = get(&ctx, "/v1/features");
    assert_eq!(r.status, 200, "{}", r.body);
    let rca = r.body["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == "rca")
        .unwrap();
    assert_eq!(rca["on"], false);
    assert_eq!(rca["name"], "RCA");
    assert_eq!(rca["uses"], json!(["agent"]));
    let scout = &r.body["features"][7];
    assert_eq!(
        (&scout["id"], &scout["needed_by"]),
        (&json!("scout"), &json!(["crew"]))
    );
    assert!(r.body["problems"][0].as_str().unwrap().contains("bogus"));

    std::fs::write(&file, "").unwrap();
    let r = get(&ctx, "/v1/features");
    assert!(r.body["features"]
        .as_array()
        .unwrap()
        .iter()
        .all(|f| f["on"] == true));
}

#[test]
fn put_runs_beagle_features_and_answers_its_report() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, _) = ctx_with(tmp.path(), "");
    let fake = tempfile::tempdir().unwrap();
    let ctx = ctx.with_switcher(fake_beagle(fake.path(), &report(), 0));

    let r = put(
        &ctx,
        "/v1/features/rca",
        Some(&bearer()),
        &json!({"on": false}),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["features"][0]["on"], false);
    assert_eq!(r.body["dry_run"], false);
    assert_eq!(r.body["actions"][0]["ok"], true);

    let dry = json!({"on": false, "dry_run": true, "force": true});
    assert_eq!(
        put(&ctx, "/v1/features/agent", Some(&bearer()), &dry).status,
        200
    );
    let on = json!({"on": true, "force": true});
    assert_eq!(
        put(&ctx, "/v1/features/crew", Some(&bearer()), &on).status,
        200
    );
    assert_eq!(
        runs(fake.path()),
        [
            "features off --json rca",
            "features off --json --dry-run --force agent",
            "features on --json crew",
        ]
    );
}

#[test]
fn put_needs_the_token_and_a_good_body_before_anything_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, _) = ctx_with(tmp.path(), "");
    let fake = tempfile::tempdir().unwrap();
    let ctx = ctx.with_switcher(fake_beagle(fake.path(), &report(), 0));
    let off = json!({"on": false});

    assert_eq!(put(&ctx, "/v1/features/rca", None, &off).status, 401);
    let wrong = format!("Bearer {}", TOKEN.replace('f', "e"));
    assert_eq!(
        put(&ctx, "/v1/features/rca", Some(&wrong), &off).status,
        401
    );
    for bad in [
        json!({}),
        json!({"on": "no"}),
        json!({"on": true, "x": 1}),
        json!([1]),
    ] {
        let r = put(&ctx, "/v1/features/rca", Some(&bearer()), &bad);
        assert_eq!(
            (r.status, &r.body["error"]["code"]),
            (400, &json!("bad_request")),
            "{bad}"
        );
    }
    let r = put(&ctx, "/v1/features/--force", Some(&bearer()), &off);
    assert_eq!(
        (r.status, &r.body["error"]["code"]),
        (404, &json!("not_found"))
    );
    let mut text = Request::new(Method::Put, "/v1/features/rca", Some(&bearer()), Some(&off));
    text.content_type = Some("text/plain".into());
    assert_eq!(handle(&ctx, &text).status, 415);
    assert!(runs(fake.path()).is_empty(), "the switch never ran");

    for (method, path, allow) in [
        (Method::Get, "/v1/features/rca", "PUT"),
        (Method::Post, "/v1/features/rca", "PUT"),
        (Method::Delete, "/v1/features/rca", "PUT"),
    ] {
        let r = handle(&ctx, &Request::new(method, path, Some(&bearer()), None));
        assert_eq!(r.status, 405);
        assert!(r.headers.contains(&("Allow", allow.to_owned())));
    }
    assert_eq!(put(&ctx, "/v1/features", Some(&bearer()), &off).status, 405);
    let none = ctx_with(tmp.path(), "").0;
    assert_eq!(
        put(&none, "/v1/features/rca", Some(&bearer()), &off).status,
        500
    );
}

#[test]
fn refusals_map_to_409_404_and_500_with_the_message_as_is() {
    let cases = [
        ("feature_core", 409),
        ("feature_needed", 409),
        ("feature_busy", 409),
        ("not_found", 404),
        ("internal", 500),
        ("something_new", 500),
    ];
    for (code, status) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let (ctx, _) = ctx_with(tmp.path(), "");
        let message = format!("crew needs scout — {code}");
        let body = json!({"error": {"code": code, "message": message}}).to_string();
        let ctx = ctx.with_switcher(fake_beagle(tmp.path(), &body, 1));
        let r = put(
            &ctx,
            "/v1/features/scout",
            Some(&bearer()),
            &json!({"on": false}),
        );
        assert_eq!(r.status, status, "{code}");
        let want = if status == 500 { "internal" } else { code };
        assert_eq!(r.body["error"]["code"], want);
        assert_eq!(r.body["error"]["message"], message);
    }
}

#[test]
fn an_off_tools_routes_answer_feature_off_and_core_routes_still_work() {
    let tmp = tempfile::tempdir().unwrap();
    let every: Vec<&str> = beagle_utils::features::FEATURES
        .iter()
        .filter(|f| !f.core)
        .map(|f| f.id)
        .collect();
    let all_off: Vec<String> = every.iter().map(|id| format!("{id} = false")).collect();
    let (ctx, file) = ctx_with(tmp.path(), &format!("[features]\n{}\n", all_off.join("\n")));
    for id in &every {
        for path in [format!("/v1/{id}"), format!("/v1/{id}/x/y")] {
            let r = get(&ctx, &path);
            assert_eq!(
                (r.status, &r.body["error"]["code"]),
                (404, &json!("feature_off")),
                "{path}"
            );
        }
        assert_eq!(
            handle(&ctx, &Request::get(&format!("/v1/{id}"), None)).status,
            401
        );
    }
    assert_eq!(get(&ctx, "/v1/version").status, 200);
    assert_eq!(get(&ctx, "/v1/features").status, 200);
    assert_eq!(
        get(&ctx, "/v1/server-mode").status,
        500,
        "no reader, not feature_off"
    );
    assert_eq!(handle(&ctx, &Request::get("/v1/health", None)).status, 200);

    // On again: the routes reach their stores (unavailable in tests: 500).
    std::fs::write(&file, "").unwrap();
    assert_eq!(get(&ctx, "/v1/rca").status, 500);
    assert_eq!(get(&ctx, "/v1/agent").status, 500);
}

#[test]
fn notifications_hide_off_tools_and_keep_their_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, file) = ctx_with(tmp.path(), "");
    let store = Arc::new(DeviceStore::new(tmp.path().join("devices.json")));
    let ctx = ctx.with_devices(Arc::clone(&store));
    let registration = json!({ "apns_token": "AB".repeat(32), "environment": "development",
                               "topic": "dev.beagletools.beagle", "name": "iPhone" });
    let device = format!("/v1/devices/{DEVICE}");
    let notifications = format!("{device}/notifications");
    assert_eq!(
        put(&ctx, &device, Some(&bearer()), &registration).status,
        201
    );
    let quiet_rca = json!({"rca": {"enabled": false}, "scout": {"enabled": false}});
    assert_eq!(
        put(&ctx, &notifications, Some(&bearer()), &quiet_rca).status,
        200
    );

    std::fs::write(&file, "[features]\nrca = false\n").unwrap();
    let r = get(&ctx, &notifications);
    let tools: Vec<&Value> = r.body["catalog"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["tool"])
        .collect();
    assert!(
        !tools.contains(&&json!("rca")) && tools.contains(&&json!("scout")),
        "{tools:?}"
    );
    assert!(
        tools.contains(&&json!("server-mode")),
        "core is always listed"
    );

    // The phone saves what it sees (no rca): rca's choice survives, scout's
    // missing entry goes back to its defaults as before.
    let r = put(
        &ctx,
        &notifications,
        Some(&bearer()),
        &json!({"rex": {"enabled": true}}),
    );
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["settings"]["rca"]["enabled"], false);
    assert_eq!(r.body["settings"]["scout"]["enabled"], true);
    let saved = store.load().unwrap();
    assert!(!saved.devices[DEVICE].settings["rca"].enabled);

    std::fs::write(&file, "").unwrap();
    let r = get(&ctx, &notifications);
    assert_eq!(
        r.body["settings"]["rca"]["enabled"], false,
        "kept for when it is on"
    );
    assert!(r.body["catalog"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["tool"] == "rca"));
}
