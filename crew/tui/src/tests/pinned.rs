//! Sessions run crew's own `beagle` (task 24): Claude Code's Bash tool
//! rebuilds `PATH` from the login shell, so a plain `beagle` in a lead may
//! be another version. Crew names its binary by absolute path in the
//! session's environment, prompt, tool rules and typed lines.

use std::path::Path;

use beagle_utils::claude_tools::ToolRules;

use super::lead::H;
use crate::fakes::flag;
use crate::lead::{stop_text, Actor, BEAGLE_BIN_ENV};
use crate::prompts::{render, Context, Role};
use crate::rules::{pin, pinned_beagle};

const BIN: &str = "/opt/beagle/bin/beagle";

#[test]
fn only_a_plain_absolute_path_is_pinned() {
    let ok = |p: &str| pinned_beagle(Some(Path::new(p)));
    assert_eq!(ok(BIN).as_deref(), Some(BIN));
    assert_eq!(
        ok("/Users/a.b/.cargo/bin/beagle").as_deref(),
        Some("/Users/a.b/.cargo/bin/beagle")
    );
    // Relative, spaces, quotes, `$`, `;`, `*`, newline: plain `beagle`.
    for bad in [
        "beagle",
        "bin/beagle",
        "/My Tools/beagle",
        "/x/'b'/beagle",
        "/x/$HOME/beagle",
        "/x;rm/beagle",
        "/x/*/beagle",
        "/x\n/beagle",
    ] {
        assert_eq!(ok(bad), None, "{bad:?}");
    }
    assert_eq!(pinned_beagle(None), None);
}

#[test]
fn pin_twins_every_beagle_rule_and_keeps_the_plain_ones() {
    let rules = ToolRules {
        allow: vec![
            "Bash(beagle scout:*)".to_owned(),
            "Bash(beagle crew ready:*)".to_owned(),
            "Bash(cargo test:*)".to_owned(),
        ],
        deny: vec![
            "Bash(beagle sandbox run:*)".to_owned(),
            "Edit(~/.claude/settings*)".to_owned(),
        ],
    };
    let p = pin(rules.clone(), BIN);
    assert_eq!(
        p.allow,
        [
            "Bash(beagle scout:*)",
            "Bash(/opt/beagle/bin/beagle scout:*)",
            "Bash(beagle crew ready:*)",
            "Bash(/opt/beagle/bin/beagle crew ready:*)",
            "Bash(cargo test:*)",
        ]
    );
    assert_eq!(
        p.deny,
        [
            "Bash(beagle sandbox run:*)",
            "Bash(/opt/beagle/bin/beagle sandbox run:*)",
            "Edit(~/.claude/settings*)",
        ]
    );
    assert_eq!(pin(rules.clone(), "beagle"), rules);
}

#[test]
fn a_pinned_prompt_spells_every_command_with_the_path() {
    for role in [Role::Lead, Role::Manager] {
        let plain = render(role, &Context::default());
        assert!(!plain.contains("Run beagle as"), "{role:?}");
        let ctx = Context {
            project: "alpha".into(),
            scout_project: "alpha".into(),
            brains: vec!["notes".into()],
            ..Context::default()
        }
        .with_beagle(BIN);
        let text = render(role, &ctx);
        assert!(
            text.contains("**Run beagle as `/opt/beagle/bin/beagle`**"),
            "{role:?}"
        );
        assert!(text.contains("`$BEAGLE_BIN`"), "{role:?}");
        assert!(
            text.contains("`/opt/beagle/bin/beagle crew"),
            "{role:?}: {text}"
        );
        // Every command the session is told to run is pinned; plain
        // `beagle` stays only where the rules name what it must not run.
        for line in text.lines() {
            for cmd in ["`beagle scout", "`beagle crew ready", "`beagle crew brain"] {
                assert!(!line.contains(cmd), "{role:?}: {line}");
            }
        }
    }
    let lead = render(
        Role::Lead,
        &Context {
            project: "alpha".into(),
            scout_project: "alpha".into(),
            brains: vec!["notes".into()],
            ..Context::default()
        }
        .with_beagle(BIN),
    );
    for cmd in [
        "`/opt/beagle/bin/beagle scout task start alpha <task>`",
        "`/opt/beagle/bin/beagle crew ready alpha`",
        "`/opt/beagle/bin/beagle crew brain ls --brain <name> --query",
        "`/opt/beagle/bin/beagle crew worker run <plan.md>`",
    ] {
        assert!(lead.contains(cmd), "{cmd}");
    }
    assert!(lead.contains("run `beagle sandbox run` or `resume` yourself"));
}

#[test]
fn a_lead_starts_pinned_to_crews_own_beagle() {
    let h = H::new("");
    h.world.borrow_mut().beagle_bin = Some(BIN.into());
    h.start("alpha").unwrap();
    let spec = {
        let w = h.world.borrow();
        w.open_windows()[0].spec.clone()
    };
    let env = |k: &str| {
        spec.env
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(env(BEAGLE_BIN_ENV).as_deref(), Some(BIN));
    // Its crew commands load the crew.toml it was started with.
    assert_eq!(
        env(crate::config::CONFIG_ENV),
        Some(h.fx.path("crew.toml").display().to_string())
    );
    let allow = flag(&spec.argv, "--allowedTools").unwrap();
    let deny = flag(&spec.argv, "--disallowedTools").unwrap();
    for rule in [
        "Bash(beagle crew ready:*)",
        "Bash(/opt/beagle/bin/beagle crew ready:*)",
        "Bash(/opt/beagle/bin/beagle scout:*)",
        "Bash(/opt/beagle/bin/beagle crew brain ls:*)",
        "Bash(/opt/beagle/bin/beagle crew brain show:*)",
    ] {
        assert!(allow.contains(rule), "{rule}: {allow}");
    }
    for rule in [
        "Bash(beagle sandbox run:*)",
        "Bash(/opt/beagle/bin/beagle sandbox run:*)",
        "Bash(/opt/beagle/bin/beagle crew start:*)",
    ] {
        assert!(deny.contains(rule), "{rule}: {deny}");
    }
    let prompt =
        std::fs::read_to_string(flag(&spec.argv, "--append-system-prompt-file").unwrap()).unwrap();
    assert!(prompt.contains("`/opt/beagle/bin/beagle crew ready alpha`"));
    // Stopping it asks for the pinned `crew ready`.
    h.run(Actor::User, |c| c.stop("alpha", false)).unwrap();
    assert!(
        h.typed().contains(&stop_text("alpha", BIN)),
        "{:?}",
        h.typed()
    );
    assert!(stop_text("alpha", BIN).ends_with("`/opt/beagle/bin/beagle crew ready alpha`."));
}

#[test]
fn without_an_own_beagle_sessions_run_plain_beagle() {
    let h = H::new("");
    h.start("alpha").unwrap();
    let w = h.world.borrow();
    let spec = &w.open_windows()[0].spec;
    assert!(!spec.env.iter().any(|(k, _)| k == BEAGLE_BIN_ENV));
    let allow = flag(&spec.argv, "--allowedTools").unwrap();
    assert!(!allow.contains("Bash(/"), "{allow}");
}
