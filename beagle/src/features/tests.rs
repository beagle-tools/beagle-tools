#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// panicking is the correct failure mode in tests

use super::gate::{check, off_line, Verdict};
use super::*;

fn os(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

fn switch(verb: Verb, tools: &[&str], dry_run: bool, json: bool) -> Cmd {
    Cmd::Switch(Switch {
        verb,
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
        Ok(switch(
            Verb::Off { force: true },
            &["rca", "standup"],
            true,
            false
        ))
    );
    assert_eq!(
        parse(&os(&["on", "crew", "--json"])),
        Ok(switch(Verb::On, &["crew"], false, true))
    );
    assert_eq!(
        parse(&os(&["sync", "--dry-run"])),
        Ok(Cmd::Sync {
            dry_run: true,
            json: false
        })
    );
}

#[test]
fn rejects_bad_usage() {
    for (args, want) in [
        (&["off"][..], "needs at least one tool"),
        (&["on", "rca", "--force"], "--force is only for `off`"),
        (&["off", "rca", "--now"], "unknown flag `--now`"),
        (&["list", "rca"], "takes only --json"),
        (&["sync", "rca"], "`sync` takes only"),
        (&["sync", "--force"], "`sync` takes only"),
        (&["toggle", "rca"], "unknown command `toggle`"),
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
        report(&on, false, &[]),
        "→ also turning on scout (crew needs it)\n✓ scout, crew on.\n"
    );
    let off = features::plan(&Switches::default(), false, &["rca"]).unwrap();
    assert_eq!(
        report(&off, false, &[]),
        "✓ rca is off. Data is kept.\n  Turn back on with `beagle features on rca`.\n"
    );
    assert_eq!(
        report(&off, true, &[]),
        "Would turn off: rca (dry run, nothing changed)\n"
    );
    let step = Action {
        what: "beagle scout hook install".to_owned(),
        ok: false,
        message: "no settings".to_owned(),
    };
    let acts = actions(&on, std::slice::from_ref(&step));
    assert_eq!(acts[0].what, "note");
    assert_eq!(acts[1], step);
    assert_eq!(acts[2].what, "scout on");
    assert_eq!(acts[3].what, "crew on");
    assert_eq!(
        report(&off, false, &[step]),
        "✗ beagle scout hook install — no settings\n✓ rca is off. Data is kept.\n  \
         Turn back on with `beagle features on rca`.\n"
    );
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
    // launchd daemons idle (exiting would only get them restarted).
    assert_eq!(check("agent", &os(&["daemon", "run"]), &s), Verdict::Idle);
    assert_eq!(check("rca", &os(&["agentd", "run"]), &s), Verdict::Idle);
    assert!(matches!(
        check("agent", &os(&["daemon", "install"]), &s),
        Verdict::Refuse(_)
    ));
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

/// A host that records each command and whether the tool was on in the
/// file when it ran; it removes/writes the unit's plist as the real
/// command would.
struct Recorder {
    config: PathBuf,
    home: PathBuf,
    calls: Vec<(String, bool)>,
}

impl Host for Recorder {
    fn run(&mut self, tool: &str, args: &[&str]) -> Result<String, String> {
        let on = Switches::load(&self.config).is_on(tool);
        self.calls.push((format!("{tool} {}", args.join(" ")), on));
        let unit = parts::units(tool).next().unwrap();
        let plist = self
            .home
            .join(format!("Library/LaunchAgents/{}.plist", unit.label));
        if args.last() == Some(&"uninstall") {
            std::fs::remove_file(plist).unwrap();
        } else {
            std::fs::write(plist, "<plist/>").unwrap();
        }
        Ok("done".to_owned())
    }
}

fn env_in(dir: &std::path::Path) -> Env {
    let state = dir.join("state/beagle/features");
    Env {
        config: dir.join("config/beagle/features.toml"),
        state: state.clone(),
        paths: Paths {
            home: dir.join("home"),
            config: dir.join("config"),
            state,
        },
    }
}

fn sw(on: bool, tool: &str, force: bool) -> Switch {
    Switch {
        verb: if on { Verb::On } else { Verb::Off { force } },
        tools: vec![tool.to_owned()],
        dry_run: false,
        json: false,
    }
}

#[test]
fn off_stops_parts_while_on_then_saves_and_on_saves_then_restores() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path());
    let plist = env
        .paths
        .home
        .join("Library/LaunchAgents/com.beagle.crew.watch.plist");
    std::fs::create_dir_all(plist.parent().unwrap()).unwrap();
    std::fs::write(&plist, "<plist/>").unwrap();
    let src = busy::Sources {
        agentd_db: None,
        home: env.paths.home.clone(),
        crew_state: Some(dir.path().join("crew")),
    };
    let mut host = Recorder {
        config: env.config.clone(),
        home: env.paths.home.clone(),
        calls: Vec::new(),
    };

    assert_eq!(
        super::switch(&env, &sw(false, "crew", false), &src, &mut host),
        ExitCode::SUCCESS
    );
    assert!(!Switches::load(&env.config).is_on("crew"));
    assert!(!plist.exists());
    assert!(env.paths.record("crew").is_file());

    assert_eq!(
        super::switch(&env, &sw(true, "crew", false), &src, &mut host),
        ExitCode::SUCCESS
    );
    assert!(Switches::load(&env.config).is_on("crew"));
    assert!(plist.is_file());
    assert!(!env.paths.record("crew").exists());
    assert_eq!(
        host.calls,
        [
            ("crew watch uninstall".to_owned(), true),
            ("crew watch install".to_owned(), true),
        ]
    );

    // Sync after a hand edit stops what the file says is off.
    std::fs::write(&env.config, "[features]\ncrew = false\n").unwrap();
    assert_eq!(sync(&env, false, false, &mut host), ExitCode::SUCCESS);
    assert!(!plist.exists());
    assert_eq!(host.calls.len(), 3);
    assert_eq!(sync(&env, false, false, &mut host), ExitCode::SUCCESS);
    assert_eq!(host.calls.len(), 3, "already matches");
}

#[test]
fn off_refuses_live_work_unless_forced_and_never_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_in(dir.path());
    let leads = dir.path().join("crew/leads");
    std::fs::create_dir_all(&leads).unwrap();
    let record = serde_json::json!({
        "v": 1, "project": "p", "state": "alive", "session_id": "s",
        "name": "lead-p", "dir": "/tmp", "claude": {"path": "/bin/claude", "version": null},
        "model": "m", "effort": null, "role_prompt_file": "/tmp/r.md",
        "role_prompt_sha256": "x", "rex": {"session_id": "", "window_id": "", "block_id": ""},
        "pid": std::process::id(), "window_label": "l", "started_at": "2026-12-14T00:00:00Z",
    });
    std::fs::write(leads.join("p.json"), record.to_string()).unwrap();
    let src = busy::Sources {
        agentd_db: None,
        home: env.paths.home.clone(),
        crew_state: Some(dir.path().join("crew")),
    };
    let mut host = Recorder {
        config: env.config.clone(),
        home: env.paths.home.clone(),
        calls: Vec::new(),
    };
    assert_eq!(
        super::switch(&env, &sw(false, "crew", false), &src, &mut host),
        ExitCode::FAILURE
    );
    assert!(Switches::load(&env.config).is_on("crew"), "nothing changed");
    assert_eq!(
        super::switch(&env, &sw(false, "crew", true), &src, &mut host),
        ExitCode::SUCCESS
    );
    assert!(!Switches::load(&env.config).is_on("crew"));
    assert!(leads.join("p.json").is_file(), "the session is left alone");
}

#[test]
fn an_idle_daemon_waits_until_its_tool_is_on() {
    let mut checks = 0;
    let mut sleeps = 0;
    idle::wait(
        || {
            checks += 1;
            checks == 3
        },
        || sleeps += 1,
    );
    assert_eq!((checks, sleeps), (3, 2));
}
