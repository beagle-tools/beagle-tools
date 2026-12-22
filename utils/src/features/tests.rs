#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests

use std::ffi::OsStr;
use std::path::Path;

use super::*;

fn ids(list: &[&'static Feature]) -> Vec<&'static str> {
    list.iter().map(|f| f.id).collect()
}

#[test]
fn registry_is_consistent() {
    let mut seen = Vec::new();
    for f in FEATURES {
        assert!(!seen.contains(&f.id), "{} twice", f.id);
        seen.push(f.id);
        assert!(!ALWAYS_ON.contains(&f.id), "{} is a builtin", f.id);
        for dep in f.needs.iter().chain(f.uses) {
            let dep = find(dep).unwrap_or_else(|| panic!("{} → unknown {dep}", f.id));
            assert!(!dep.core, "{} depends on core {}", f.id, dep.id);
        }
        assert!(!f.core || f.needs.is_empty(), "core tools need nothing");
    }
    let core: Vec<&str> = FEATURES.iter().filter(|f| f.core).map(|f| f.id).collect();
    assert_eq!(core, ["serve", "server-mode"]);
    assert_eq!(ids(&needed_by("scout").collect::<Vec<_>>()), ["crew"]);
}

#[test]
fn paths_follow_xdg_then_home() {
    let os = |s: &'static str| Some(OsStr::new(s));
    assert_eq!(
        path_from(os("/x"), os("/h")).unwrap(),
        Path::new("/x/beagle/features.toml")
    );
    assert_eq!(
        path_from(None, os("/h")).unwrap(),
        Path::new("/h/.config/beagle/features.toml")
    );
    assert_eq!(path_from(os(""), None), None);
    assert_eq!(
        state_dir_from(None, os("/h")).unwrap(),
        Path::new("/h/.local/state/beagle/features")
    );
}

#[test]
fn everything_is_on_by_default() {
    let dir = tempfile::tempdir().unwrap();
    for s in [
        Switches::load(&dir.path().join("missing.toml")),
        Switches::parse(""),
        Switches::parse("[features]\n"),
    ] {
        assert!(FEATURES.iter().all(|f| s.is_on(f.id)));
        assert!(s.problems().is_empty() && !s.is_broken());
    }
}

#[test]
fn false_lines_turn_tools_off_and_the_rest_warn() {
    let s = Switches::parse(
        "[features]\nrca = false\nscout = true\nserve = false\nwidget = false\nstandup = \"no\"\n",
    );
    assert_eq!(ids(&s.off().collect::<Vec<_>>()), ["rca"]);
    assert!(s.is_on("serve") && s.is_on("standup") && s.is_on("widget"));
    assert!(!s.is_broken());
    let problems = s.problems().join("\n");
    assert!(problems.contains("`serve` is core"), "{problems}");
    assert!(problems.contains("`widget` is not a tool"), "{problems}");
    assert!(
        problems.contains("`standup` must be true or false"),
        "{problems}"
    );
}

#[test]
fn a_broken_file_means_everything_on_and_is_never_overwritten() {
    for text in ["[features\nrca = false", "features = 3\n"] {
        let s = Switches::parse(text);
        assert!(s.is_broken(), "{text}");
        assert!(s.is_on("rca"));
        assert_eq!(s.problems().len(), 1, "{:?}", s.problems());
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("features.toml");
    std::fs::write(&path, "[features\n").unwrap();
    let mut s = Switches::load(&path);
    s.set(find("rca").unwrap(), false);
    let err = s.save(&path).unwrap_err().to_string();
    assert!(err.contains("nothing was changed"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "[features\n");
}

#[test]
fn on_and_off_round_trip_keeping_lines_it_does_not_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("beagle/features.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "[features]\nwidget = false\n").unwrap();

    let mut s = Switches::load(&path);
    s.set(find("rca").unwrap(), false);
    s.set(find("standup").unwrap(), false);
    s.set(find("serve").unwrap(), false); // core: ignored
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# Which beagle tools are on."), "{text}");
    assert!(
        text.contains("rca = false\nstandup = false\nwidget = false\n"),
        "{text}"
    );
    assert!(!text.contains("serve"), "{text}");

    let mut s = Switches::load(&path);
    assert_eq!(ids(&s.off().collect::<Vec<_>>()), ["rca", "standup"]);
    s.set(find("rca").unwrap(), true);
    s.set(find("standup").unwrap(), true);
    s.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("true"), "on removes the line: {text}");
    assert!(text.contains("[features]\nwidget = false\n"), "{text}");
    assert!(Switches::load(&path).off().next().is_none());
}

#[test]
fn core_tools_refuse_to_go_off() {
    let err = plan(&Switches::default(), false, &["serve"]).unwrap_err();
    assert_eq!(err, Refusal::Core("serve"));
    assert_eq!(err.code(), "feature_core");
    assert_eq!(err.to_string(), "serve is core and can't be turned off");
    let err = plan(&Switches::default(), false, &["nope"]).unwrap_err();
    assert_eq!(err.code(), "not_found");
}

#[test]
fn a_hard_need_stays_on_while_its_dependent_is_on() {
    let err = plan(&Switches::default(), false, &["scout"]).unwrap_err();
    assert_eq!(err.code(), "feature_needed");
    assert_eq!(
        err.to_string(),
        "crew needs scout — turn crew off first: beagle features off crew scout"
    );
    // Both together work, dependents first whatever the order asked.
    let p = plan(&Switches::default(), false, &["scout", "crew"]).unwrap();
    assert_eq!(ids(&p.changes), ["crew", "scout"]);
    // With crew already off, scout can go.
    let s = Switches::parse("[features]\ncrew = false\n");
    assert_eq!(
        ids(&plan(&s, false, &["scout"]).unwrap().changes),
        ["scout"]
    );
}

#[test]
fn turning_on_brings_hard_needs_and_says_so() {
    let s = Switches::parse("[features]\ncrew = false\nscout = false\n");
    let p = plan(&s, true, &["crew"]).unwrap();
    assert_eq!(ids(&p.changes), ["scout", "crew"]);
    assert_eq!(p.notes, ["also turning on scout (crew needs it)"]);
}

#[test]
fn soft_uses_only_warn_and_repeats_are_noted() {
    let p = plan(&Switches::default(), false, &["agent"]).unwrap();
    assert_eq!(ids(&p.changes), ["agent"]);
    assert_eq!(
        p.notes,
        ["rca, recap, standup, tandem use agent: they stay on, but the parts that need agent won't work"]
    );
    let p = plan(
        &Switches::parse("[features]\ncrew = false\n"),
        false,
        &["scout"],
    )
    .unwrap();
    assert_eq!(
        p.notes,
        ["sandbox uses scout: it stays on, but the parts that need scout won't work"]
    );
    let s = Switches::parse("[features]\nrca = false\n");
    let p = plan(&s, false, &["rca"]).unwrap();
    assert_eq!(ids(&p.changes), Vec::<&str>::new());
    assert_eq!(p.notes, ["rca is already off"]);
    let p = plan(&s, true, &["scout"]).unwrap();
    assert_eq!(ids(&p.changes), Vec::<&str>::new());
    assert_eq!(p.notes, ["scout is already on"]);
}

#[test]
fn the_document_pins_its_json() {
    let s = Switches::parse("[features]\nrca = false\nwidget = 1\n");
    let doc = document(&s);
    let json = serde_json::to_value(&doc).unwrap();
    let rca = &json["features"][2];
    assert_eq!(
        *rca,
        serde_json::json!({
            "id": "rca", "name": "RCA", "on": false, "core": false, "needs": [],
            "uses": ["agent"], "needed_by": [], "summary": "Root-cause write-ups"
        })
    );
    assert_eq!(
        json["features"][6]["needed_by"],
        serde_json::json!(["crew"])
    );
    assert_eq!(json["problems"].as_array().unwrap().len(), 1);
    let report = SwitchReport {
        document: doc,
        dry_run: true,
        actions: vec![Action {
            what: "rca off".into(),
            ok: true,
            message: "rca is off".into(),
        }],
    };
    let json = serde_json::to_value(&report).unwrap();
    assert!(json["features"].is_array() && json["dry_run"] == true);
    assert_eq!(json["actions"][0]["what"], "rca off");
    let back: SwitchReport = serde_json::from_value(json).unwrap();
    assert_eq!(back, report);
}

#[test]
fn the_off_message_names_both_ways_back() {
    let m = off_message("rca");
    assert!(m.starts_with("beagle rca: rca is turned off on this Mac.\n"));
    assert!(m.contains("`beagle features on rca`"));
    assert!(m.contains("Settings → Features"));
}

#[test]
fn a_registry_entry_is_an_optional_tool() {
    let f = feature("demo", "Demo", "A demo tool", &["scout"], &["agent"]);
    assert_eq!(
        (f.id, f.name, f.summary, f.core),
        ("demo", "Demo", "A demo tool", false)
    );
    assert_eq!((f.needs, f.uses), (&["scout"][..], &["agent"][..]));
}

#[test]
fn an_unknown_tool_refusal_points_to_the_list() {
    assert_eq!(
        Refusal::Unknown("nope".into()).to_string(),
        "unknown tool `nope` — run `beagle features` for the list"
    );
}
