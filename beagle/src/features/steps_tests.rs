//! Off and on steps over a temp HOME and state dir, with a fake [`Host`]
//! standing in for the tools' own (launchctl-calling) commands. Nothing
//! here runs a real command or touches the user's files.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests

use std::fs;

use super::*;

/// Records each command; "uninstall"/"install" remove or write the unit's
/// plist under the temp HOME the way the real commands would, and
/// `scout hook …` edits the temp settings.json.
struct Fake {
    home: PathBuf,
    calls: Vec<String>,
    fail: Option<&'static str>,
}

impl Fake {
    fn new(home: &Path) -> Self {
        Self {
            home: home.to_owned(),
            calls: Vec::new(),
            fail: None,
        }
    }
}

impl Host for Fake {
    fn run(&mut self, tool: &str, args: &[&str]) -> Result<String, String> {
        let call = format!("{tool} {}", args.join(" "));
        self.calls.push(call.clone());
        if self.fail == Some(tool) {
            return Err(format!("{call}: launchctl said no"));
        }
        let unit = parts::units(tool).next();
        match (unit, args.last().copied()) {
            (_, _) if tool == "scout" => {
                let path = beagle_scout::hooks::settings_path(&self.home);
                let mut settings = beagle_scout::hooks::load(&path).unwrap();
                if args[1] == "install" {
                    beagle_scout::hooks::install(&mut settings, "/bin/beagle scout hook");
                } else {
                    beagle_scout::hooks::uninstall(&mut settings);
                }
                beagle_scout::hooks::save(&path, &settings).unwrap();
            }
            (Some(u), Some("uninstall")) => fs::remove_file(plist(&self.home, u.label)).unwrap(),
            (Some(u), Some("install")) => write(&plist(&self.home, u.label), "<plist/>"),
            _ => panic!("unexpected {call}"),
        }
        Ok("done".to_owned())
    }
}

fn plist(home: &Path, label: &str) -> PathBuf {
    home.join(format!("Library/LaunchAgents/{label}.plist"))
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn paths(dir: &Path) -> Paths {
    Paths {
        home: dir.join("home"),
        config: dir.join("home/.config"),
        state: dir.join("state"),
    }
}

/// Applies `steps`, returning the actions.
fn apply(steps: &[Step], host: &mut Fake, p: &Paths, record: &mut Record) -> Vec<Action> {
    steps.iter().map(|s| s.apply(host, p, record)).collect()
}

#[test]
fn rca_off_removes_its_unit_and_parks_its_skills_and_on_brings_both_back() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let skill = p.home.join(".claude/skills/beagle");
    write(&skill.join("SKILL.md"), "edited locally");
    write(
        &p.home.join(".claude/skills/mine/SKILL.md"),
        "the user's own",
    );
    write(&plist(&p.home, "com.beagle.agentd"), "<plist/>");

    let steps = plan_off("rca", &p);
    assert_eq!(steps.len(), 2, "{steps:?}");
    assert_eq!(
        steps[0],
        Step::Uninstall(parts::unit("com.beagle.agentd").unwrap())
    );
    let mut host = Fake::new(&p.home);
    let mut record = Record::default();
    let acts = apply(&steps, &mut host, &p, &mut record);
    assert!(acts.iter().all(|a| a.ok), "{acts:?}");
    assert_eq!(host.calls, ["rca agent uninstall"]);
    assert!(!skill.exists());
    let parked = p.parked("rca").join(".claude/skills/beagle/SKILL.md");
    assert_eq!(fs::read_to_string(&parked).unwrap(), "edited locally");
    assert!(
        p.home.join(".claude/skills/mine/SKILL.md").is_file(),
        "never touched"
    );
    assert_eq!(record.units, ["com.beagle.agentd"]);
    record.save(&p, "rca").unwrap();

    let record = Record::load(&p, "rca");
    let steps = plan_on("rca", &p, &record);
    assert_eq!(steps.len(), 2, "{steps:?}");
    let mut record = record;
    let acts = apply(&steps, &mut host, &p, &mut record);
    assert!(acts.iter().all(|a| a.ok), "{acts:?}");
    assert_eq!(host.calls, ["rca agent uninstall", "rca agent install"]);
    assert_eq!(
        fs::read_to_string(skill.join("SKILL.md")).unwrap(),
        "edited locally"
    );
    assert_eq!(record, Record::default());
    record.save(&p, "rca").unwrap();
    assert!(!p.record("rca").exists(), "nothing left to undo");
}

#[test]
fn a_unit_that_was_never_installed_is_never_installed_by_on() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    assert_eq!(plan_off("agent", &p), Vec::new());
    assert_eq!(plan_off("crew", &p), Vec::new());
    assert_eq!(plan_on("agent", &p, &Record::default()), Vec::new());
    assert_eq!(plan_off("recap", &p), Vec::<_>::new(), "recap has no parts");
}

#[test]
fn a_symlinked_skill_is_parked_and_restored_as_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let checkout = dir.path().join("checkout/skills/crew");
    write(&checkout.join("SKILL.md"), "the checkout's copy");
    let link = p.home.join(".claude/skills/crew");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&checkout, &link).unwrap();

    let mut host = Fake::new(&p.home);
    let mut record = Record::default();
    let acts = apply(&plan_off("crew", &p), &mut host, &p, &mut record);
    assert_eq!(acts.len(), 1, "{acts:?}");
    let parked = p.parked("crew").join(".claude/skills/crew");
    assert!(parked.symlink_metadata().unwrap().file_type().is_symlink());
    assert!(!parts::exists(&link));

    apply(&plan_on("crew", &p, &record), &mut host, &p, &mut record);
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), checkout);
    assert_eq!(host.calls, Vec::<String>::new(), "no unit was installed");
}

#[test]
fn on_keeps_a_skill_that_came_back_and_leaves_the_parked_copy() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let skill = p.home.join(".agents/skills/scout");
    write(&skill.join("SKILL.md"), "old");
    let mut host = Fake::new(&p.home);
    let mut record = Record::default();
    apply(&plan_off("scout", &p), &mut host, &p, &mut record);
    write(&skill.join("SKILL.md"), "reinstalled");

    let acts = apply(&plan_on("scout", &p, &record), &mut host, &p, &mut record);
    assert!(
        acts.iter().any(|a| a.ok && a.message.contains("kept")),
        "{acts:?}"
    );
    assert_eq!(
        fs::read_to_string(skill.join("SKILL.md")).unwrap(),
        "reinstalled"
    );
    let parked = p.parked("scout").join(".agents/skills/scout");
    assert_eq!(
        fs::read_to_string(parked.join("SKILL.md")).unwrap(),
        "old",
        "never deleted"
    );

    // Parking again doesn't clobber the earlier parked copy.
    let steps = plan_off("scout", &p);
    let Step::Park(again) = &steps[0] else {
        panic!("{steps:?}")
    };
    assert!(again.to.to_string_lossy().ends_with("scout.1"), "{again:?}");
}

#[test]
fn scout_hooks_come_out_and_go_back_only_if_they_were_in() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let mut host = Fake::new(&p.home);
    assert_eq!(
        plan_off("scout", &p),
        Vec::<_>::new(),
        "no hooks, no skills"
    );

    let settings = beagle_scout::hooks::settings_path(&p.home);
    write(&settings, "{}");
    let mut value = beagle_scout::hooks::load(&settings).unwrap();
    beagle_scout::hooks::install(&mut value, "/bin/beagle scout hook");
    beagle_scout::hooks::save(&settings, &value).unwrap();

    let mut record = Record::default();
    let steps = plan_off("scout", &p);
    assert_eq!(steps, [Step::HooksOff]);
    apply(&steps, &mut host, &p, &mut record);
    assert!(record.hooks);
    assert!(!parts::hooks_installed(&p.home));

    assert_eq!(plan_on("scout", &p, &record), [Step::HooksOn]);
    apply(&[Step::HooksOn], &mut host, &p, &mut record);
    assert!(parts::hooks_installed(&p.home));
    assert!(!record.hooks);
    assert_eq!(host.calls, ["scout hook uninstall", "scout hook install"]);
}

#[test]
fn a_failed_uninstall_is_reported_and_still_recorded_for_on() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    write(&plist(&p.home, "com.agentd.daemon"), "<plist/>");
    let mut host = Fake::new(&p.home);
    host.fail = Some("agent");
    let mut record = Record::default();
    let acts = apply(&plan_off("agent", &p), &mut host, &p, &mut record);
    assert!(!acts[0].ok);
    assert!(acts[0].message.contains("launchctl said no"), "{acts:?}");
    assert_eq!(record.units, ["com.agentd.daemon"]);
}

#[test]
fn a_dry_run_says_each_step_and_does_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    write(&plist(&p.home, "com.beagle.crew.watch"), "<plist/>");
    let steps = plan_off("crew", &p);
    let dry: Vec<Action> = steps.iter().map(|s| s.dry(&p.home)).collect();
    assert_eq!(
        dry[0].what,
        "beagle crew watch uninstall (com.beagle.crew.watch)"
    );
    assert!(plist(&p.home, "com.beagle.crew.watch").is_file());
}
