// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::path::PathBuf;

use super::*;
use crate::error::Error;

/// A fake launchd for one agent: loaded? running? disabled? Records every
/// call. Never runs the real `launchctl`.
///
/// Like launchd, `bootstrap` only queues the `RunAtLoad` launch: a
/// `disable` straight after it drops the launch; any other call lets it
/// happen first.
#[derive(Default)]
struct Fake {
    loaded: RefCell<bool>,
    running: RefCell<bool>,
    pending: RefCell<bool>,
    disabled: RefCell<bool>,
    calls: RefCell<Vec<String>>,
}

impl Launchctl for Fake {
    fn domain(&self) -> Result<String> {
        Ok("gui/501".into())
    }

    fn run(&self, args: &[&str]) -> Result<Out> {
        self.calls.borrow_mut().push(args[0].to_owned());
        if self.pending.replace(false) && args[0] != "disable" {
            *self.running.borrow_mut() = true;
        }
        let ok = |stdout: String| Out {
            ok: true,
            stdout,
            stderr: String::new(),
        };
        let fail = Out::default();
        Ok(match args[0] {
            "print" if *self.loaded.borrow() => ok(if *self.running.borrow() {
                "\tstate = running\n\tpid = 42\n".into()
            } else {
                "\tstate = waiting\n".into()
            }),
            "print-disabled" => ok(format!(
                "disabled services = {{\n\t\t\"{LABEL}\" => {}\n\t}}\n",
                if *self.disabled.borrow() {
                    "disabled"
                } else {
                    "enabled"
                }
            )),
            "enable" | "disable" => {
                *self.disabled.borrow_mut() = args[0] == "disable";
                ok(String::new())
            }
            "bootstrap" if *self.disabled.borrow() => fail,
            "bootstrap" => {
                *self.loaded.borrow_mut() = true;
                *self.pending.borrow_mut() = true;
                ok(String::new())
            }
            "kickstart" if *self.loaded.borrow() => {
                *self.running.borrow_mut() = true;
                ok(String::new())
            }
            "bootout" if *self.loaded.borrow() => {
                *self.loaded.borrow_mut() = false;
                *self.running.borrow_mut() = false;
                ok(String::new())
            }
            _ => fail,
        })
    }
}

impl Fake {
    /// launchd at the next login: loads the agent only if it is enabled.
    fn reboot(&self) {
        let enabled = !*self.disabled.borrow();
        *self.loaded.borrow_mut() = enabled;
        *self.running.borrow_mut() = enabled;
    }
}

fn plist() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("com.beagle.serve.plist");
    std::fs::write(&path, "<plist/>").unwrap();
    (dir, path)
}

fn installer<'a>(lc: &'a Fake, plist: &'a Path) -> impl FnOnce() -> Result<String> + 'a {
    move || load(lc, plist).map(|()| "installed".to_owned())
}

#[test]
fn print_disabled_output_is_read_for_this_label_only() {
    let out = format!(
        "disabled services = {{\n\t\t\"{LABEL}\" => disabled\n\t\t\"com.other\" => enabled\n\t}}\n"
    );
    assert!(parse_disabled(&out));
    assert!(!parse_disabled(&out.replace("=> disabled", "=> enabled")));
    assert!(!parse_disabled(
        "\t\t\"com.beagle.serve.other\" => disabled\n"
    ));
}

#[test]
fn server_mode_on_then_reboot_leaves_nothing_listening() {
    let (_dir, plist) = plist();
    let lc = Fake::default();
    assert_eq!(
        start(&lc, &plist, installer(&lc, &plist)).unwrap(),
        "installed"
    );
    assert!(status(&lc, &plist).unwrap().is_running());
    // A reboot while server mode was on: launchd doesn't load it at login.
    lc.reboot();
    assert!(matches!(
        status(&lc, &plist).unwrap(),
        Status::ServerModeOnly(_)
    ));
    // The next `on` brings it back.
    start(&lc, &plist, installer(&lc, &plist)).unwrap();
    assert!(status(&lc, &plist).unwrap().is_running());
}

#[test]
fn off_unloads_it_and_keeps_it_off_after_a_reboot() {
    let (_dir, plist) = plist();
    let lc = Fake::default();
    start(&lc, &plist, installer(&lc, &plist)).unwrap();
    assert!(stop(&lc, &plist).unwrap());
    assert!(matches!(
        status(&lc, &plist).unwrap(),
        Status::ServerModeOnly(_)
    ));
    lc.reboot();
    assert!(!status(&lc, &plist).unwrap().is_running());
    assert!(!stop(&lc, &plist).unwrap(), "already stopped");
}

#[test]
fn a_running_login_agent_is_kept_but_no_longer_starts_at_login() {
    // Installed with `beagle serve install` (enabled, running), then
    // server mode takes it over.
    let (_dir, plist) = plist();
    let lc = Fake::default();
    load(&lc, &plist).unwrap();
    assert_eq!(
        start(&lc, &plist, || Err(Error::Service(
            "must not reinstall".into()
        )))
        .unwrap(),
        "already running"
    );
    assert!(*lc.disabled.borrow());
    assert!(status(&lc, &plist).unwrap().is_running());
}

#[test]
fn a_loaded_but_stopped_agent_is_kickstarted() {
    let (_dir, plist) = plist();
    let lc = Fake::default();
    *lc.loaded.borrow_mut() = true;
    assert_eq!(
        start(&lc, &plist, || Err(Error::Service(
            "must not reinstall".into()
        )))
        .unwrap(),
        "started"
    );
    assert!(lc.calls.borrow().contains(&"kickstart".to_owned()));
}

#[test]
fn install_re_enables_it_for_login() {
    let (_dir, plist) = plist();
    let lc = Fake::default();
    start(&lc, &plist, installer(&lc, &plist)).unwrap();
    stop(&lc, &plist).unwrap();
    // `beagle serve install` after server mode: starts at login again.
    load(&lc, &plist).unwrap();
    lc.reboot();
    assert!(status(&lc, &plist).unwrap().is_running());
}

#[test]
fn without_a_plist_it_is_not_installed_and_stop_touches_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let plist = dir.path().join("missing.plist");
    let lc = Fake::default();
    assert_eq!(status(&lc, &plist).unwrap(), Status::NotInstalled);
    assert!(!stop(&lc, &plist).unwrap());
    assert!(lc.calls.borrow().is_empty());
}

#[test]
fn a_disabled_unloaded_agent_is_not_reported_as_broken() {
    let line = Status::ServerModeOnly(PathBuf::from("/p")).describe();
    assert!(line.contains("server mode"), "{line}");
    assert!(!line.contains("install"), "{line}");
}

#[test]
fn a_fresh_load_is_kickstarted_after_it_is_disabled() {
    let (_dir, plist) = plist();
    let lc = Fake::default();
    start(&lc, &plist, installer(&lc, &plist)).unwrap();
    let calls = lc.calls.borrow();
    let at = |name: &str| calls.iter().rposition(|c| c == name).unwrap();
    assert!(at("bootstrap") < at("disable") && at("disable") < at("kickstart"));
    assert!(*lc.running.borrow());
}

#[test]
fn a_running_agent_is_not_kickstarted() {
    let (_dir, plist) = plist();
    let lc = Fake::default();
    *lc.loaded.borrow_mut() = true;
    *lc.running.borrow_mut() = true;
    assert_eq!(
        start(&lc, &plist, || Err(Error::Service(
            "must not reinstall".into()
        )))
        .unwrap(),
        "already running"
    );
    assert!(!lc.calls.borrow().contains(&"kickstart".to_owned()));
}
