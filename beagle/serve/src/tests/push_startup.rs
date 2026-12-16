// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;
use crate::push::HeldSender;
use crate::secrets::tests_support::{p8, MemoryStore};
use crate::secrets::NEEDS_APPROVAL;

fn no_env(_: &str) -> Option<String> {
    None
}

fn held() -> SharedSender {
    Arc::new(Mutex::new(Box::new(HeldSender)))
}

fn devices(tmp: &tempfile::TempDir) -> Arc<DeviceStore> {
    Arc::new(DeviceStore::new(tmp.path().join("devices.json")))
}

/// A Keychain whose items all need approval.
#[derive(Debug)]
struct NeedsApproval;

impl SecretStore for NeedsApproval {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        Err(NEEDS_APPROVAL.to_owned())
    }
    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Err(NEEDS_APPROVAL.to_owned())
    }
    fn delete(&self, _: &str) -> Result<bool, String> {
        Err(NEEDS_APPROVAL.to_owned())
    }
}

/// A Keychain stuck on a dialog until the test releases it.
#[derive(Debug)]
struct Stuck(Mutex<mpsc::Receiver<()>>);

impl SecretStore for Stuck {
    fn get(&self, _: &str) -> Result<Option<String>, String> {
        let _ = self.0.lock().unwrap().recv();
        Ok(None)
    }
    fn set(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
}

#[test]
fn a_key_that_loads_turns_push_on() {
    let tmp = tempfile::tempdir().unwrap();
    let sender = held();
    let store = MemoryStore::full(&p8(), "KEY1234567", "ABC123DEFG");
    let summary = install(
        &Config::default(),
        &no_env,
        &store,
        devices(&tmp),
        &sender,
        None,
    )
    .unwrap();
    assert!(summary.contains("KEY1234567"), "{summary}");
    assert!(sender.lock().unwrap().configured());
}

#[test]
fn a_keychain_needing_approval_leaves_push_off_and_says_how_to_fix_it() {
    let tmp = tempfile::tempdir().unwrap();
    let sender = held();
    let why = install(
        &Config::default(),
        &no_env,
        &NeedsApproval,
        devices(&tmp),
        &sender,
        None,
    )
    .unwrap_err();
    assert!(why.contains(NEEDS_APPROVAL), "{why}");
    assert!(why.contains("beagle serve secrets sync"), "{why}");
    assert!(!sender.lock().unwrap().configured());
}

#[test]
fn no_key_anywhere_leaves_push_held() {
    let tmp = tempfile::tempdir().unwrap();
    let sender = held();
    let why = install(
        &Config::default(),
        &no_env,
        &MemoryStore::default(),
        devices(&tmp),
        &sender,
        None,
    )
    .unwrap_err();
    assert!(why.contains("not configured"), "{why}");
    assert!(!sender.lock().unwrap().configured());
}

#[test]
fn spawn_returns_while_the_keychain_is_stuck() {
    let tmp = tempfile::tempdir().unwrap();
    let (release, wait) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let store = Stuck(Mutex::new(wait));
    let devices = devices(&tmp);
    let sender = held();
    // On a helper thread so a regression (spawn waiting on the store)
    // fails the test instead of hanging it.
    std::thread::spawn(move || {
        let handle = spawn("push", Config::default(), store, devices, sender, None).unwrap();
        done.send(()).unwrap();
        handle.join().unwrap();
    });
    finished
        .recv_timeout(Duration::from_secs(5))
        .expect("spawn must not wait on the Keychain");
    release.send(()).unwrap();
}
