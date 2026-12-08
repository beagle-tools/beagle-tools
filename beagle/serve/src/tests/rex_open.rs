// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Mutex;

use super::*;

const SESSION: &str = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b";
const LS: &str = r#"{"sessions": [{"session_id": "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b", "label": "api"}]}"#;

fn clients(ios: bool) -> String {
    let mac = r#"{"client_id": "client:mac", "info": {"kind": "app", "platform": "macos"},
        "connection_state": "connected", "connected_at": "2026-12-08T09:00:00Z"}"#;
    let phone = r#"{"client_id": "client:phone", "info": {"kind": "app", "platform": "ios"},
        "connection_state": "connected", "connected_at": "2026-12-08T08:00:00Z"}"#;
    let list = if ios {
        format!("{mac}, {phone}")
    } else {
        mac.to_owned()
    };
    format!(r#"{{"clients": [{list}]}}"#)
}

/// Answers `client ls` without an iOS client `absent` times, then with one;
/// records every call.
#[derive(Debug, Default)]
pub(crate) struct Fake {
    absent: Mutex<usize>,
    pub calls: Mutex<Vec<String>>,
}

impl Fake {
    pub(crate) fn absent_for(n: usize) -> Self {
        Self {
            absent: Mutex::new(n),
            calls: Mutex::default(),
        }
    }
}

impl RexCli for Fake {
    fn run(&self, args: &[&str]) -> Result<String, String> {
        self.calls.lock().unwrap().push(args.join(" "));
        match args {
            ["ls", "--json"] => Ok(LS.to_owned()),
            ["client", "ls", "--json"] => {
                let mut absent = self.absent.lock().unwrap();
                let ios = *absent == 0;
                *absent = absent.saturating_sub(1);
                Ok(clients(ios))
            }
            ["-C", _, "do", "session.select", _] => Ok("{}".to_owned()),
            _ => Err(format!("unexpected {args:?}")),
        }
    }
}

#[test]
fn session_ids_are_checked_strictly() {
    assert!(valid_id(SESSION));
    assert!(valid_id("session:01a251ad"));
    for bad in [
        "",
        "session:",
        "01a251ad",
        "session:01a2 51ad",
        "session:01a2;rm",
        "session:$(x)",
        "session:../x",
        "window:01a251ad",
        &format!("session:{}", "a".repeat(65)),
    ] {
        assert!(!valid_id(bad), "{bad:?}");
    }
}

#[test]
fn rex_output_is_parsed() {
    assert_eq!(session_ids(LS), [SESSION]);
    assert_eq!(session_ids("not json"), Vec::<String>::new());
    assert_eq!(ios_client(&clients(true)).as_deref(), Some("client:phone"));
    assert_eq!(ios_client(&clients(false)), None);
    let two = r#"{"clients": [
        {"client_id": "client:old", "info": {"platform": "ios"}, "connection_state": "connected", "connected_at": "2026-12-08T08:00:00Z"},
        {"client_id": "client:gone", "info": {"platform": "ios"}, "connection_state": "disconnected", "connected_at": "2026-12-08T10:00:00Z"},
        {"client_id": "client:new", "info": {"platform": "ios"}, "connection_state": "connected", "connected_at": "2026-12-08T09:00:00Z"},
        {"client_id": "client:cli", "connection_state": "connected"}]}"#;
    assert_eq!(ios_client(two).as_deref(), Some("client:new"));
}

#[test]
fn select_waits_for_the_ios_app_then_selects_the_session() {
    let fake = Fake::absent_for(3);
    let mut slept = Vec::new();
    let client = select(&fake, SESSION, WAIT, POLL, |d| slept.push(d)).unwrap();
    assert_eq!(client, "client:phone");
    assert_eq!(slept, [POLL; 3]);
    let calls = fake.calls.lock().unwrap();
    assert_eq!(
        calls.last().unwrap(),
        &format!("-C client:phone do session.select session_id={SESSION}")
    );
}

#[test]
fn select_gives_up_after_the_wait() {
    let fake = Fake::absent_for(usize::MAX);
    let mut slept = 0;
    let err = select(&fake, SESSION, WAIT, POLL, |_| slept += 1).unwrap_err();
    assert_eq!(slept, 30, "15s at 500ms");
    assert!(err.contains("no Rex iOS app connected within 15s"), "{err}");
    assert!(fake
        .calls
        .lock()
        .unwrap()
        .iter()
        .all(|c| c == "client ls --json"));
}

#[test]
fn open_checks_the_id_and_that_rex_knows_it() {
    let fake: Shared = Arc::new(Fake::default());
    let bad = open(&fake, "session%3A01a2%3Brm").unwrap_err();
    assert_eq!(bad.status, 400);
    let unknown = open(&fake, "session:01a251ad").unwrap_err();
    assert_eq!(unknown.status, 404);
    let encoded = SESSION.replace(':', "%3A");
    assert_eq!(open(&fake, &encoded).unwrap(), json!({"queued": true}));
}

#[derive(Debug)]
struct Down;

impl RexCli for Down {
    fn run(&self, _: &[&str]) -> Result<String, String> {
        Err("no server".into())
    }
}

#[test]
fn open_without_rex_is_502() {
    let down: Shared = Arc::new(Down);
    let err = open(&down, SESSION).unwrap_err();
    assert_eq!((err.status, err.code), (502, "rex_unavailable"));
}
