// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{json, Value};

use super::*;
use crate::push::apns::payload;
use crate::push::devices::{Device, Environment};
use crate::push::{settings, test_pending};

const PHONE: &str = "aaaaaaaa-0000-0000-0000-000000000001";

fn phone(mac_label: Option<&str>) -> Device {
    Device {
        apns_token: Some("ab".repeat(32)),
        environment: Environment::Development,
        topic: "dev.beagletools.beagle".into(),
        name: "iPhone".into(),
        registered: "2026-12-16T00:00:00Z".into(),
        last_seen: "2026-12-16T00:00:00Z".into(),
        settings: settings::defaults(),
        mac_label: mac_label.map(str::to_owned),
    }
}

fn studio() -> Machine {
    Machine {
        id: "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f".into(),
        host: "Studio".into(),
    }
}

/// The payload of a test push to a phone with `mac_label`, from `machine`.
fn sent(mac_label: Option<&str>, machine: Option<&Machine>) -> Value {
    let pending = test_pending(PHONE, &phone(mac_label)).unwrap();
    serde_json::from_slice(&payload(&pending, machine)).unwrap()
}

#[test]
fn the_id_is_made_once_private_and_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("state");
    let first = load_from(&dir, "Studio").unwrap();
    assert_eq!(first.host, "Studio");
    assert_eq!(device_id(&first.id).as_deref(), Some(first.id.as_str()));
    assert_eq!(first.id.as_bytes()[14], b'4', "a v4 UUID: {}", first.id);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(dir.join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let again = load_from(&dir, "Renamed").unwrap();
    assert_eq!(again.id, first.id, "the id survives a restart");
    assert_eq!(again.host, "Renamed", "the host is looked up each start");
}

#[test]
fn a_malformed_id_file_gets_a_new_id() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(FILE);
    for junk in ["", "not-a-uuid\n", "4f1c2d3e-5a6b-4c7d-8e9f"] {
        std::fs::write(&path, junk).unwrap();
        let machine = load_from(tmp.path(), "Studio").unwrap();
        assert_eq!(device_id(&machine.id).as_deref(), Some(machine.id.as_str()));
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(saved.trim(), machine.id, "{junk:?} was replaced");
    }
    std::fs::write(&path, "  4F1C2D3E-5A6B-4C7D-8E9F-0A1B2C3D4E5F\n").unwrap();
    assert_eq!(
        load_from(tmp.path(), "Studio").unwrap().id,
        "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f",
        "a well-formed id is kept, lowercased"
    );
}

#[test]
fn the_host_is_the_computer_name_else_the_host_name() {
    let name = |s: &str| Some(s.to_owned());
    assert_eq!(pick_host(name("Studio\n"), name("studio")), "Studio");
    assert_eq!(pick_host(name("  \n"), name("studio\n")), "studio");
    assert_eq!(pick_host(None, name("studio")), "studio");
    assert_eq!(pick_host(None, name("")), DEFAULT_HOST);
    assert_eq!(pick_host(None, None), DEFAULT_HOST);
    assert_ne!(host_name(), "");
}

#[test]
fn version_json_is_id_and_host() {
    assert_eq!(
        studio().json(),
        json!({"id": "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f", "host": "Studio"})
    );
}

#[test]
fn every_payload_names_the_mac_by_the_phones_label_else_its_host() {
    let labelled = sent(Some("Desk Mac"), Some(&studio()));
    assert_eq!(
        labelled["beagle"]["machine"],
        json!({"id": "4f1c2d3e-5a6b-4c7d-8e9f-0a1b2c3d4e5f", "label": "Desk Mac"})
    );
    assert_eq!(labelled["beagle"]["tool"], "beagle");
    assert_eq!(labelled["beagle"]["link"], "beagle://");

    let unnamed = sent(None, Some(&studio()));
    assert_eq!(unnamed["beagle"]["machine"]["label"], "Studio");

    let anonymous = sent(Some("Desk Mac"), None);
    assert!(anonymous["beagle"].get("machine").is_none());
    assert_eq!(anonymous["beagle"]["kind"], "test");
}

#[test]
fn a_named_payload_still_fits_in_four_kib() {
    let mut pending = test_pending(PHONE, &phone(Some(&"é".repeat(64)))).unwrap();
    pending.record.body = "é".repeat(5000);
    let bytes = payload(&pending, Some(&studio()));
    assert!(
        bytes.len() <= crate::push::apns::MAX_PAYLOAD,
        "{}",
        bytes.len()
    );
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(body["aps"]["alert"]["body"]
        .as_str()
        .unwrap()
        .ends_with('…'));
    assert_eq!(body["beagle"]["machine"]["label"], "é".repeat(64));
}
