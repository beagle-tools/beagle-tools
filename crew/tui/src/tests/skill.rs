//! `beagle crew skill install | status` against a temp HOME (never the
//! real one): fresh install, stale copy, and a symlink replaced without
//! writing through it.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::ExitCode;

use crate::cli::{parse, Command};
use crate::skill::{self, Skill, Status, FILES, NAME};

fn skill_md(home: &Path) -> std::path::PathBuf {
    skill::dir(home).join("SKILL.md")
}

#[test]
fn parses_install_and_status() {
    let p = |w: &[&str]| parse(w.iter().map(OsString::from).collect());
    assert_eq!(p(&["skill", "install"]), Ok(Command::Skill(Skill::Install)));
    assert_eq!(p(&["skill", "status"]), Ok(Command::Skill(Skill::Status)));
    assert!(p(&["skill"]).unwrap_err().contains("skill install"));
    assert!(p(&["skill", "install", "x"]).is_err());
}

#[test]
fn every_file_in_skills_crew_is_embedded() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/crew");
    let mut on_disk: Vec<String> = fs::read_dir(&src)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    let mut embedded: Vec<String> = FILES.iter().map(|(rel, _)| (*rel).to_owned()).collect();
    embedded.sort();
    assert_eq!(
        on_disk, embedded,
        "add new skills/crew files to skill::FILES"
    );
    for (rel, text) in FILES {
        assert_eq!(fs::read_to_string(src.join(rel)).unwrap(), *text);
    }
    assert!(FILES[0].1.starts_with(&format!("---\nname: {NAME}\n")));
}

#[test]
fn the_skill_states_the_working_copy_rules() {
    let text = FILES[0].1;
    for phrase in [
        "**Start a new project from a repo.**",
        "`repo = \"<owner>/<name>\"`",
        "clones it into crew's work root",
        "**Never create folders in the user's repo directories**",
        "**Report stray copies, never touch them.**",
    ] {
        assert!(
            text.contains(phrase),
            "skills/crew/SKILL.md: missing {phrase:?}"
        );
    }
}

#[test]
fn install_then_current_then_stale() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(skill::status(home.path()), Status::Missing);
    let done = skill::install(home.path()).unwrap();
    assert_eq!(done.replaced_link, None);
    assert_eq!(done.dir, home.path().join(".claude/skills/crew"));
    assert_eq!(skill::status(home.path()), Status::Current);
    fs::write(skill_md(home.path()), "old").unwrap();
    assert_eq!(skill::status(home.path()), Status::Stale);
    skill::install(home.path()).unwrap();
    assert_eq!(skill::status(home.path()), Status::Current);
}

#[test]
fn a_symlinked_skill_folder_is_replaced_not_written_through() {
    let home = tempfile::tempdir().unwrap();
    let checkout = home.path().join("checkout/skills/crew");
    fs::create_dir_all(&checkout).unwrap();
    fs::write(checkout.join("SKILL.md"), "the checkout's copy").unwrap();
    fs::create_dir_all(home.path().join(".claude/skills")).unwrap();
    symlink(&checkout, skill::dir(home.path())).unwrap();
    assert_eq!(skill::status(home.path()), Status::Linked(checkout.clone()));

    let done = skill::install(home.path()).unwrap();
    assert_eq!(done.replaced_link, Some(checkout.clone()));
    let meta = fs::symlink_metadata(skill::dir(home.path())).unwrap();
    assert!(meta.is_dir() && !meta.file_type().is_symlink());
    assert_eq!(skill::status(home.path()), Status::Current);
    assert_eq!(
        fs::read_to_string(checkout.join("SKILL.md")).unwrap(),
        "the checkout's copy",
        "the link's target is untouched"
    );
}

#[test]
fn a_symlinked_skill_file_is_replaced_not_written_through() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = home.path().join("elsewhere.md");
    fs::write(&elsewhere, "mine").unwrap();
    fs::create_dir_all(skill::dir(home.path())).unwrap();
    symlink(&elsewhere, skill_md(home.path())).unwrap();
    assert_eq!(skill::status(home.path()), Status::Stale);
    skill::install(home.path()).unwrap();
    assert_eq!(skill::status(home.path()), Status::Current);
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "mine");
}

#[test]
fn a_plain_file_in_the_folders_place_is_left_alone() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join(".claude/skills")).unwrap();
    fs::write(skill::dir(home.path()), "not a folder").unwrap();
    assert!(skill::install(home.path())
        .unwrap_err()
        .contains("not a folder"));
    assert_eq!(
        fs::read_to_string(skill::dir(home.path())).unwrap(),
        "not a folder"
    );
}

#[test]
fn the_command_reports_what_it_did() {
    let home = tempfile::tempdir().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = skill::run_in(Skill::Status, home.path(), &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(String::from_utf8(out).unwrap().contains("not installed"));

    let target = home.path().join("checkout");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(home.path().join(".claude/skills")).unwrap();
    symlink(&target, skill::dir(home.path())).unwrap();
    let mut out = Vec::new();
    let code = skill::run_in(Skill::Install, home.path(), &mut out, &mut err);
    assert_eq!(code, ExitCode::SUCCESS);
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("replaced the symlink"), "{out}");
    assert!(out.contains("installed /crew"), "{out}");
    assert_eq!(err, Vec::<u8>::new());
}
