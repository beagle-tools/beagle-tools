#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests

use super::gate::{check, off_line, Verdict};
use super::*;

fn os(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

fn switch(on: bool, tools: &[&str], dry_run: bool, json: bool) -> Cmd {
    Cmd::Switch(Switch {
        on,
        tools: tools.iter().map(|t| (*t).to_owned()).collect(),
        dry_run,
        json,
    })
}

#[test]
fn parses_list_on_and_off() {
    assert_eq!(parse(&os(&[])), Ok(Cmd::List { json: false }));
    assert_eq!(parse(&os(&["--json"])), Ok(Cmd::List { json: true }));
    assert_eq!(
        parse(&os(&["list", "--json"])),
        Ok(Cmd::List { json: true })
    );
    assert_eq!(parse(&os(&["--help"])), Ok(Cmd::Help));
    assert_eq!(parse(&os(&["off", "rca", "-h"])), Ok(Cmd::Help));
    assert_eq!(
        parse(&os(&["off", "rca", "standup", "--dry-run", "--force"])),
        Ok(switch(false, &["rca", "standup"], true, false))
    );
    assert_eq!(
        parse(&os(&["on", "crew", "--json"])),
        Ok(switch(true, &["crew"], false, true))
    );
}

#[test]
fn rejects_bad_usage() {
    for (args, want) in [
        (&["off"][..], "needs at least one tool"),
        (&["on", "rca", "--force"], "--force is only for `off`"),
        (&["off", "rca", "--now"], "unknown flag `--now`"),
        (&["list", "rca"], "takes only --json"),
        (&["sync"], "unknown command `sync`"),
    ] {
        let err = parse(&os(args)).unwrap_err();
        assert!(err.contains(want), "{args:?}: {err}");
    }
}

#[test]
fn the_table_marks_state_needs_and_users() {
    let s = Switches::parse("[features]\nrca = false\n");
    let t = table(&s);
    let line = |id: &str| {
        t.lines()
            .find(|l| l.split_whitespace().next() == Some(id))
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert!(t.starts_with("TOOL "), "{t}");
    assert_eq!(line("rca"), "rca off ·agent");
    assert_eq!(line("crew"), "crew on scout ·sandbox");
    assert_eq!(line("scout"), "scout on crew, sandbox");
    assert_eq!(line("serve"), "serve core");
    assert!(t.ends_with("(· = soft: works without it, but some parts need it)\n"));
}

#[test]
fn reports_say_what_happened_and_how_back() {
    let s = Switches::parse("[features]\ncrew = false\nscout = false\n");
    let on = features::plan(&s, true, &["crew"]).unwrap();
    assert_eq!(
        report(&on, false),
        "→ also turning on scout (crew needs it)\n✓ scout, crew on.\n"
    );
    let off = features::plan(&Switches::default(), false, &["rca"]).unwrap();
    assert_eq!(
        report(&off, false),
        "✓ rca is off. Data is kept.\n  Turn back on with `beagle features on rca`.\n"
    );
    assert_eq!(
        report(&off, true),
        "Would turn off: rca (dry run, nothing changed)\n"
    );
    let acts = actions(&on);
    assert_eq!(acts[0].what, "note");
    assert_eq!(acts[1].what, "scout on");
    assert_eq!(acts[2].what, "crew on");
}

#[test]
fn the_gate_refuses_off_tools_and_quiets_hooks() {
    let s = Switches::parse("[features]\nrca = false\nscout = false\nagent = false\n");
    assert_eq!(check("crew", &os(&["status"]), &s), Verdict::Run);
    assert_eq!(check("serve", &os(&[]), &s), Verdict::Run);
    assert_eq!(
        check("rca", &os(&["list"]), &s),
        Verdict::Refuse(features::off_message("rca"))
    );
    assert_eq!(
        check("rca", &os(&["--help"]), &s),
        Verdict::Refuse(features::off_message("rca"))
    );
    assert_eq!(check("scout", &os(&["hook"]), &s), Verdict::Quiet);
    // Only the hook itself is quiet; a person's hook commands are refused.
    assert!(matches!(
        check("scout", &os(&["hook", "status"]), &s),
        Verdict::Refuse(_)
    ));
    // launchd daemons keep running until task 04 makes them idle.
    assert_eq!(check("agent", &os(&["daemon", "run"]), &s), Verdict::Run);
    assert_eq!(check("rca", &os(&["agentd", "run"]), &s), Verdict::Run);
}

#[test]
fn help_hides_off_tools_and_names_them_once() {
    let all = crate::help::text(&Switches::default());
    assert!(all.contains("\n  rca "), "{all}");
    assert!(!all.contains("Off:"), "{all}");
    assert!(all.contains("features [on|off …]"), "{all}");

    let s = Switches::parse("[features]\nrca = false\nstandup = false\n");
    let help = crate::help::text(&s);
    assert!(!help.contains("\n  rca "), "{help}");
    assert!(!help.contains("\n  standup "), "{help}");
    assert!(help.contains("\n  scout "), "{help}");
    assert!(
        help.contains("\nOff: rca, standup — beagle features\n"),
        "{help}"
    );
    assert_eq!(off_line(&Switches::default()), None);
}
