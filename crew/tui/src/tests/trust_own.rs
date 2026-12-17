//! Crew trusts the folders it creates under its own work root (decision
//! D4): a lead there starts and resumes with no trust prompt; any other
//! folder keeps Claude Code's own prompt (`tests/trust.rs`).

use std::path::Path;

use super::lead::H;
use crate::fakes::UserAct;
use crate::lead::{Actor, Recovery};
use crate::state::LeadState;
use crate::system::trust_in_file;

/// A harness whose crew.toml has `work_root = <fx>/work`, an untrusted
/// world, and a git checkout at `<work>/beta`.
fn setup() -> (H, std::path::PathBuf) {
    let h = H::new("");
    let work = h.fx.path("work");
    let toml = format!("work_root = \"{}\"\n{}", work.display(), h.fx.toml());
    let h = H::with_toml(h, &toml);
    let beta = work.join("beta");
    std::fs::create_dir_all(beta.join(".git")).unwrap();
    h.world.borrow_mut().untrusted = true;
    (h, std::fs::canonicalize(beta).unwrap())
}

fn audit(h: &H) -> String {
    std::fs::read_to_string(h.fx.path("state/audit.jsonl")).unwrap_or_default()
}

#[test]
fn a_lead_in_crews_own_folder_starts_with_no_prompt() {
    let (h, beta) = setup();
    let report = h
        .run(Actor::User, |c| c.start("beta", Some(&beta)))
        .unwrap();
    assert!(report[0].contains("lead started"), "{report:?}");
    let w = h.world.borrow();
    assert_eq!(w.trusted_by_crew, std::slice::from_ref(&beta));
    assert_eq!(w.notices, Vec::<String>::new(), "no trust prompt shown");
    drop(w);
    assert!(audit(&h).contains("\"trust.granted\""), "{}", audit(&h));
}

#[test]
fn a_crashed_lead_there_is_resumed_by_the_watcher_without_the_user() {
    let (h, beta) = setup();
    h.world.borrow_mut().untrusted = false;
    h.run(Actor::User, |c| c.start("beta", Some(&beta)))
        .unwrap();
    let pid = h.state().read_lead("beta").unwrap().unwrap().pid.unwrap();
    h.world.borrow_mut().kill9(pid);
    h.world.borrow_mut().untrusted = true;
    let r = h.run(Actor::Watcher, |c| c.recover("beta")).unwrap();
    assert!(matches!(r, Recovery::Resumed(_)), "{r:?}");
    assert_eq!(
        h.state().read_lead("beta").unwrap().unwrap().state,
        LeadState::Alive
    );
}

#[test]
fn other_folders_keep_claudes_prompt() {
    // alpha's folder is outside the work root: Claude's prompt, the user clicks.
    let (h, _) = setup();
    h.world.borrow_mut().user_acts = Some((3, UserAct::Trust));
    h.run(Actor::User, |c| c.start("alpha", None)).unwrap();
    let w = h.world.borrow();
    assert_eq!(w.trusted_by_crew, Vec::<std::path::PathBuf>::new());
    assert!(
        w.notices
            .iter()
            .any(|n| n.contains("Yes, I trust this folder")),
        "{:?}",
        w.notices
    );
    drop(w);
    // Inside the work root but not a checkout: the prompt too.
    let (h, beta) = setup();
    std::fs::remove_dir(beta.join(".git")).unwrap();
    h.world.borrow_mut().user_acts = Some((3, UserAct::Trust));
    h.run(Actor::User, |c| c.start("beta", Some(&beta)))
        .unwrap();
    let w = h.world.borrow();
    assert_eq!(w.trusted_by_crew, Vec::<std::path::PathBuf>::new());
    assert!(w
        .notices
        .iter()
        .any(|n| n.contains("Yes, I trust this folder")));
}

#[test]
fn a_lost_write_falls_back_to_the_prompt() {
    let (h, beta) = setup();
    {
        let mut w = h.world.borrow_mut();
        w.trust_write_lost = true;
        w.user_acts = Some((3, UserAct::Trust));
    }
    h.run(Actor::User, |c| c.start("beta", Some(&beta)))
        .unwrap();
    let w = h.world.borrow();
    assert_eq!(w.trusted_by_crew, std::slice::from_ref(&beta), "crew tried");
    assert!(
        w.notices
            .iter()
            .any(|n| n.contains("Yes, I trust this folder")),
        "then the prompt"
    );
    drop(w);
    let audit = audit(&h);
    let line = audit.lines().find(|l| l.contains("trust.granted")).unwrap();
    assert!(line.contains("\"result\":\"error\""), "{line}");
}

#[test]
fn the_trust_write_keeps_every_other_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".claude.json");
    std::fs::write(
        &path,
        r#"{"numStartups":7,"projects":{"/other":{"hasTrustDialogAccepted":true,"x":1}},"oauthAccount":{"a":"b"}}"#,
    )
    .unwrap();
    trust_in_file(&path, Path::new("/work/beta")).unwrap();
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["numStartups"], 7);
    assert_eq!(v["oauthAccount"]["a"], "b");
    assert_eq!(v["projects"]["/other"]["x"], 1);
    assert_eq!(v["projects"]["/work/beta"]["hasTrustDialogAccepted"], true);
    assert!(crate::system::folder_trusted_in(
        &std::fs::read_to_string(&path).unwrap(),
        Path::new("/work/beta")
    ));
    // A missing file is created; a file that isn't an object is left alone.
    let fresh = dir.path().join("new.json");
    trust_in_file(&fresh, Path::new("/w")).unwrap();
    assert!(std::fs::read_to_string(&fresh)
        .unwrap()
        .contains("hasTrustDialogAccepted"));
    let bad = dir.path().join("bad.json");
    std::fs::write(&bad, "[1,2]").unwrap();
    assert!(trust_in_file(&bad, Path::new("/w")).is_err());
    assert_eq!(std::fs::read_to_string(&bad).unwrap(), "[1,2]");
}
