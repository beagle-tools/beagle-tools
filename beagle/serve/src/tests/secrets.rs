// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::tests_support::{p8, MemoryStore};
use super::*;
use crate::push::source::{ENV_KEY, ENV_KEY_ID, ENV_TEAM_ID};

const KEY_ID: &str = "KEY1234567";
const TEAM_ID: &str = "ABC123DEFG";

fn json_output(pem: &str) -> String {
    serde_json::json!({
        ENV_KEY: pem,
        ENV_KEY_ID: KEY_ID,
        ENV_TEAM_ID: TEAM_ID,
        "UNRELATED_SECRET": "do-not-store",
        "DOPPLER_PROJECT": "example",
    })
    .to_string()
}

#[test]
fn json_objects_parse_with_multi_line_values() {
    let pem = p8();
    let parsed = parse::parse(&json_output(&pem)).unwrap();
    assert_eq!(parsed[ENV_KEY], pem);
    assert_eq!(parsed[ENV_KEY_ID], KEY_ID);
}

#[test]
fn dotenv_handles_quotes_export_comments_and_multi_line_values() {
    let text = "# a comment\n\
        export PLAIN=value one \n\
        SINGLE='it''s'\n\
        DOUBLE=\"a \\\"quoted\\\" \\n line\"\n\
        MULTI=\"-----BEGIN-----\n\
        abc\n\
        -----END-----\"\n\
        \n\
        EMPTY=\n";
    let parsed = parse::parse(text).unwrap();
    assert_eq!(parsed["PLAIN"], "value one");
    assert_eq!(parsed["SINGLE"], "it");
    assert_eq!(parsed["DOUBLE"], "a \"quoted\" \n line");
    assert_eq!(parsed["MULTI"], "-----BEGIN-----\nabc\n-----END-----");
    assert_eq!(parsed["EMPTY"], "");
}

#[test]
fn malformed_output_errors_without_echoing_values() {
    let why = parse::parse("GOOD=1\nthis line has TOPSECRET and no equals\n").unwrap_err();
    assert!(
        why.contains("line 2") && !why.contains("TOPSECRET"),
        "{why}"
    );
    let why = parse::parse("KEY=\"TOPSECRET never closed\n").unwrap_err();
    assert!(why.contains("KEY") && !why.contains("TOPSECRET"), "{why}");
    let why = parse::parse("{\"KEY\": \"TOPSECRET\",, }").unwrap_err();
    assert!(!why.contains("TOPSECRET"), "{why}");
}

#[test]
fn sync_stores_only_the_three_names() {
    let store = MemoryStore::default();
    let stored = sync_output(&store, &json_output(&p8())).unwrap();
    assert_eq!(stored, ENV_VARS.to_vec());
    let keys: Vec<String> = store.0.borrow().keys().cloned().collect();
    assert_eq!(keys.len(), 3);
    assert!(!keys.iter().any(|k| k == "UNRELATED_SECRET"));
}

#[test]
fn sync_of_a_bad_key_stores_nothing() {
    let store = MemoryStore::default();
    let output = json_output("-----BEGIN PRIVATE KEY-----\nbroken\n-----END PRIVATE KEY-----");
    assert!(sync_output(&store, &output).is_err());
    assert!(store.0.borrow().is_empty());
}

/// Records every call, and fails `set` for one name.
#[derive(Debug, Default)]
struct LogStore {
    calls: std::cell::RefCell<Vec<String>>,
    fail_set: Option<&'static str>,
}

impl SecretStore for LogStore {
    fn get(&self, _: &str) -> std::result::Result<Option<String>, String> {
        Ok(None)
    }
    fn set(&self, name: &str, _: &str) -> std::result::Result<(), String> {
        self.calls.borrow_mut().push(format!("set {name}"));
        if self.fail_set == Some(name) {
            return Err("Keychain: denied".to_owned());
        }
        Ok(())
    }
    fn delete(&self, name: &str) -> std::result::Result<bool, String> {
        self.calls.borrow_mut().push(format!("delete {name}"));
        Ok(true)
    }
}

/// An item updated in place stays bound to the binary that made it, so a
/// sync after `brew upgrade` left push broken: each item is deleted and
/// created again instead.
#[test]
fn sync_deletes_each_item_before_creating_it() {
    let store = LogStore::default();
    sync_output(&store, &json_output(&p8())).unwrap();
    let expected: Vec<String> = ENV_VARS
        .iter()
        .flat_map(|n| [format!("delete {n}"), format!("set {n}")])
        .collect();
    assert_eq!(*store.calls.borrow(), expected);
}

#[test]
fn sync_of_a_bad_key_deletes_nothing() {
    let store = LogStore::default();
    let output = json_output("-----BEGIN PRIVATE KEY-----\nbroken\n-----END PRIVATE KEY-----");
    assert!(sync_output(&store, &output).is_err());
    assert!(store.calls.borrow().is_empty());
}

#[test]
fn a_failed_set_names_the_item_and_what_was_rewritten() {
    let store = LogStore {
        fail_set: Some(ENV_KEY_ID),
        ..LogStore::default()
    };
    let why = sync_output(&store, &json_output(&p8())).unwrap_err();
    assert!(
        why.starts_with(&format!("{ENV_KEY_ID}: Keychain: denied")),
        "{why}"
    );
    assert!(why.contains(&format!("{ENV_KEY} rewritten")), "{why}");
    assert!(why.contains("beagle serve secrets sync"), "{why}");
    assert!(
        !store
            .calls
            .borrow()
            .iter()
            .any(|c| c.ends_with(ENV_TEAM_ID)),
        "stopped at the failure"
    );
}

#[test]
fn sync_without_any_name_says_so() {
    let why = sync_output(&MemoryStore::default(), "OTHER=1\n").unwrap_err();
    assert!(why.contains("none of"), "{why}");
}

#[test]
fn present_and_clear_report_names_never_values() {
    let store = MemoryStore::full(&p8(), KEY_ID, TEAM_ID);
    assert!(present(&store).iter().all(|(_, p)| *p == Ok(true)));
    assert_eq!(clear(&store).unwrap(), ENV_VARS.to_vec());
    assert!(present(&store).iter().all(|(_, p)| *p == Ok(false)));
    assert_eq!(clear(&store).unwrap(), Vec::<&str>::new());
}

/// A fake secret manager: a shell script in a temp dir, run as the
/// user's command would be.
#[cfg(unix)]
#[test]
fn a_fake_command_syncs_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("secrets.json");
    std::fs::write(&out, json_output(&p8())).unwrap();
    let command = format!("cat '{}'", out.display());
    let stdout = run_command(&command, COMMAND_TIMEOUT).unwrap();
    let store = MemoryStore::default();
    sync_output(&store, &stdout).unwrap();
    assert_eq!(store.0.borrow()[ENV_KEY_ID], KEY_ID);
}

#[cfg(unix)]
#[test]
fn a_failing_command_reports_its_exit_and_stderr() {
    let why = run_command("echo 'not logged in' >&2; exit 3", COMMAND_TIMEOUT).unwrap_err();
    assert!(why.contains("not logged in"), "{why}");
}

#[cfg(unix)]
#[test]
fn a_hanging_command_times_out() {
    let why = run_command("sleep 5", Duration::from_millis(200)).unwrap_err();
    assert!(why.contains("timed out"), "{why}");
}

/// A [`SecretStore`] a background thread can own.
#[derive(Debug, Default)]
struct SharedStore(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl SecretStore for SharedStore {
    fn get(&self, _: &str) -> std::result::Result<Option<String>, String> {
        Ok(None)
    }
    fn set(&self, name: &str, _: &str) -> std::result::Result<(), String> {
        self.0.lock().unwrap().push(name.to_owned());
        Ok(())
    }
    fn delete(&self, _: &str) -> std::result::Result<bool, String> {
        Ok(false)
    }
}

/// `beagle serve` used to rerun the secrets command between binding and
/// serving, so phones timed out while a slow secret manager ran.
#[cfg(unix)]
#[test]
fn the_server_answers_while_a_slow_startup_sync_still_runs() {
    use std::io::{Read as _, Write as _};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    // A secret manager that takes a while, then prints a working key.
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("secrets.json");
    std::fs::write(&out, json_output(&p8())).unwrap();
    let command = format!("sleep 2; cat '{}'", out.display());
    let stored = SharedStore::default();
    let names = Arc::clone(&stored.0);
    let done = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&done);
    let sync = spawn_startup_sync(command, stored, move |r| {
        assert!(r.is_ok(), "{r:?}");
        flag.store(true, Ordering::SeqCst);
    })
    .unwrap();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let ctx = Arc::new(crate::router::Ctx::new(
        crate::auth::Token::parse(&"0".repeat(64)).unwrap(),
        crate::router::tests::unavailable(),
    ));
    let limits = crate::conn::Limits::default();
    let conns = crate::conn::Connections::new(limits.max);
    std::thread::spawn(move || crate::server::serve(&listener, &ctx, None, &conns, limits));

    let mut sock = std::net::TcpStream::connect(addr).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    sock.write_all(b"GET /v1/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut reply = String::new();
    let _ = sock.read_to_string(&mut reply);
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    assert!(
        !done.load(Ordering::SeqCst),
        "answered before the sync ended"
    );

    sync.join().unwrap();
    assert!(done.load(Ordering::SeqCst));
    assert_eq!(names.lock().unwrap().len(), 3);
}

/// A Keychain that refuses every read, as one that wants a click does.
struct Refusing;

impl SecretStore for Refusing {
    fn get(&self, _: &str) -> std::result::Result<Option<String>, String> {
        Err(NEEDS_APPROVAL.to_owned())
    }

    fn set(&self, _: &str, _: &str) -> std::result::Result<(), String> {
        Err(NEEDS_APPROVAL.to_owned())
    }

    fn delete(&self, _: &str) -> std::result::Result<bool, String> {
        Err(NEEDS_APPROVAL.to_owned())
    }
}

#[test]
fn install_asks_the_keychain_only_for_items_it_cannot_read_quietly() {
    let store = MemoryStore::full(&p8(), KEY_ID, TEAM_ID);
    assert_eq!(approve(&store, &Refusing), None, "nothing to approve");
    let done = approve(&Refusing, &store).unwrap();
    assert!(done.contains("may now read BEAGLE_APNS_KEY"), "{done}");
    let still = approve(&Refusing, &Refusing).unwrap();
    assert!(still.contains("still can't read"), "{still}");
    assert!(still.contains("beagle serve secrets sync"), "{still}");
}

/// Items live under a new service, written through `/usr/bin/security` so
/// later builds read them; an older build's item says to sync once.
#[test]
fn the_push_key_lives_under_the_v2_service_and_old_items_say_sync() {
    assert_eq!(
        keychain::SERVICE,
        format!("{}.v2", keychain::LEGACY_SERVICE)
    );
    assert!(NEEDS_APPROVAL.contains("`beagle serve secrets sync`"));
}
