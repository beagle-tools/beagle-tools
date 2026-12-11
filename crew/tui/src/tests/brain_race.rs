//! Brain writes under contention and failure: several writers at once,
//! a remote that keeps moving, an unreachable one, the outbox retry, and
//! the real gitleaks when it is installed.

use std::path::{Path, PathBuf};

use super::brain_land::{audit, caller, note, quick, write, FakeScan, Origin};
use crate::brain::scan::Gitleaks;
use crate::brain::{outbox, BrainTiming, Outcome};
use crate::config::Config;
use crate::fakes::{FakeHost, FakeRex, FakeScout, World};
use crate::lead::{Actor, Crew, Timing};
use crate::state::StateDir;
use crate::watch::{BrainHooks, Hooks};

/// A lead's crew on its own fakes, with crew state in `state`.
fn as_lead<R>(config: &Path, state: &Path, f: impl FnOnce(&Crew<'_>) -> R) -> R {
    let loaded: Config = crate::config::load(config).unwrap();
    let world = World::new();
    let (rex, host, scout) = (FakeRex(&world), FakeHost(&world), FakeScout(&world));
    let crew = Crew {
        config: &loaded,
        config_path: config,
        state: StateDir::new(state),
        rex: &rex,
        host: &host,
        scout: &scout,
        rex_label: "crew-test".to_owned(),
        actor: Actor::Lead,
        timing: Timing::default(),
    };
    f(&crew)
}

#[test]
fn four_writers_on_two_clones_all_land_without_conflicts() {
    let o = Origin::new();
    let h = o.harness();
    let config = h.fx.path("crew.toml");
    let states: Vec<PathBuf> = vec![h.fx.path("state-a"), h.fx.path("state-b")];
    let timing = BrainTiming {
        attempts: 12,
        ..quick()
    };
    let queued = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for w in 0..4 {
            let (config, state) = (config.clone(), states[w % 2].clone());
            handles.push(s.spawn(move || {
                let mut queued = 0;
                for n in 0..5 {
                    let changes = note(&format!("Note {w}-{n}"), "body");
                    let out = as_lead(&config, &state, |c| {
                        c.brain_write("notes", &changes, &caller(), &FakeScan, timing)
                    });
                    match out.unwrap() {
                        Outcome::Pushed { .. } => {}
                        Outcome::Queued { .. } => queued += 1,
                        Outcome::AlreadyUpstream => panic!("a new note can't be upstream"),
                    }
                }
                queued
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .sum::<usize>()
    });
    // Anything that gave up lands on the outbox retry.
    if queued > 0 {
        for state in &states {
            as_lead(&config, state, |c| c.brain_retry_outbox(&FakeScan, timing));
        }
    }
    for state in &states {
        assert_eq!(outbox::list(&StateDir::new(state)).0, vec![]);
    }
    let hub = o.show("notes/Tools.md").unwrap();
    for w in 0..4 {
        for n in 0..5 {
            let name = format!("Note {w}-{n}");
            assert!(
                o.show(&format!("notes/{name}.md")).is_some(),
                "{name} missing"
            );
            assert_eq!(hub.matches(&format!("[[{name}]]")).count(), 1, "{hub}");
        }
    }
    assert_eq!(hub.matches("updated:").count(), 1, "{hub}");
    assert!(!hub.contains("<<<<<<<") && !hub.contains(">>>>>>>"));
    assert_eq!(o.commits(), 21, "seed + one commit per note");
}

/// Makes origin's pre-receive hook turn down the first `reject` pushes.
fn reject_pushes(o: &Origin, reject: u32) {
    let count = o.dir.path().join("pushes");
    let hook = o.dir.path().join("origin.git/hooks/pre-receive");
    let script = format!(
        "#!/bin/sh\nn=$(cat '{c}' 2>/dev/null || echo 0)\necho $((n+1)) > '{c}'\n\
         [ \"$n\" -ge {reject} ] && exit 0\necho 'busy' >&2\nexit 1\n",
        c = count.display()
    );
    std::fs::write(&hook, script).unwrap();
    let mut perm = std::fs::metadata(&hook).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    std::fs::set_permissions(&hook, perm).unwrap();
}

#[test]
fn a_rejected_push_is_retried_with_backoff() {
    let o = Origin::new();
    reject_pushes(&o, 2);
    let h = o.harness();
    let out = write(&h, Actor::Lead, &note("Busy", "x")).unwrap();
    assert!(
        matches!(out, Outcome::Pushed { attempts: 3, .. }),
        "{out:?}"
    );
    assert_eq!(o.commits(), 2);
}

#[test]
fn a_write_that_gives_up_waits_in_the_outbox_and_lands_on_the_next_sweep() {
    let o = Origin::new();
    reject_pushes(&o, 100);
    let h = o.harness();
    let out = write(&h, Actor::Lead, &note("Later", "x")).unwrap();
    let Outcome::Queued { id, reason } = out else {
        panic!("{out:?}")
    };
    assert!(
        reason.contains("moved on before each of 5 pushes"),
        "{reason}"
    );
    let text = crate::brain::describe(&Outcome::Queued {
        id: id.clone(),
        reason,
    });
    assert!(text.starts_with("NOT written yet"), "{text}");
    let (entries, _) = outbox::list(&h.state());
    assert_eq!((entries.len(), entries[0].attempts), (1, 5));
    assert_eq!(audit(&h, "brain.outbox")[0].result, "queued");
    // Still turned down: the sweep keeps it.
    let mut hooks = BrainHooks {
        scanner: FakeScan,
        timing: quick(),
    };
    let log = h.run(Actor::Watcher, |c| hooks.on_sweep(c));
    assert!(log[0].contains("NOT written yet"), "{log:?}");
    assert_eq!(outbox::list(&h.state()).0[0].attempts, 10);
    // The remote takes pushes again: the next sweep lands it.
    std::fs::remove_file(o.dir.path().join("origin.git/hooks/pre-receive")).unwrap();
    let log = h.run(Actor::Watcher, |c| hooks.on_sweep(c));
    assert!(log[0].contains("written and pushed"), "{log:?}");
    assert_eq!(outbox::list(&h.state()).0, vec![]);
    assert!(o.show("notes/Later.md").is_some());
    let landed = audit(&h, "brain.write");
    assert_eq!(landed.len(), 1);
    assert_eq!(landed[0].detail["from_outbox"], id.as_str());
    assert_eq!(landed[0].actor.kind, "watcher");
    // Nothing left to retry.
    assert_eq!(
        h.run(Actor::Watcher, |c| hooks.on_sweep(c)),
        Vec::<String>::new()
    );
}

#[test]
fn an_unreachable_remote_queues_at_once() {
    let o = Origin::new();
    let h = o.harness();
    write(&h, Actor::Lead, &note("First", "x")).unwrap();
    let origin = o.dir.path().join("origin.git");
    let away = o.dir.path().join("origin.away");
    std::fs::rename(&origin, &away).unwrap();
    let out = write(&h, Actor::Lead, &note("Second", "x")).unwrap();
    assert!(
        matches!(&out, Outcome::Queued { reason, .. } if reason.contains("fetch")),
        "{out:?}"
    );
    std::fs::rename(&away, &origin).unwrap();
    let log = h.run(Actor::Watcher, |c| c.brain_retry_outbox(&FakeScan, quick()));
    assert!(log[0].contains("written and pushed"), "{log:?}");
    assert!(o.show("notes/Second.md").is_some());
}

#[test]
fn a_brain_taken_off_the_allowlist_is_dropped_from_the_outbox() {
    let o = Origin::new();
    reject_pushes(&o, 100);
    let h = o.harness();
    write(&h, Actor::Lead, &note("Gone", "x")).unwrap();
    let toml = std::fs::read_to_string(h.fx.path("crew.toml"))
        .unwrap()
        .replace("brains = [\"notes\"]", "brains = []");
    let h = h.with_toml(&toml);
    let log = h.run(Actor::Watcher, |c| c.brain_retry_outbox(&FakeScan, quick()));
    assert!(log[0].contains("may no longer write"), "{log:?}");
    assert_eq!(outbox::list(&h.state()).0, vec![]);
}

#[test]
fn the_real_gitleaks_refuses_tokens_and_password_lines() {
    let scanner = Gitleaks::detect();
    if scanner.bin.is_none() {
        eprintln!("gitleaks is not installed; skipping the real scan");
        return;
    }
    let o = Origin::new();
    let h = o.harness();
    let leaks = [
        // Made-up tokens in the shape gitleaks' default rules know.
        concat!("key AKIA", "QYLPMN5HHHFPZAM2"),
        concat!("ghp_", "8fJk2LmN0pQr5StUvWx7YzAb3CdEf9GhIjKl"),
        // What the defaults miss (research K1): crew's own rule.
        concat!("pass", "word: hunter2-correct-horse"),
    ];
    for (i, leak) in leaks.iter().enumerate() {
        let changes = note(&format!("Leak {i}"), leak);
        let e = h
            .run(Actor::Lead, |c| {
                c.brain_write("notes", &changes, &caller(), &scanner, quick())
            })
            .unwrap_err();
        assert!(
            e.starts_with("brain_refused: the secret scan (gitleaks)"),
            "{e}"
        );
        assert!(!e.contains("hunter2") && !e.contains("HHHF"), "{e}");
    }
    assert_eq!(o.commits(), 1);
    // A clean note goes through the real scan.
    let ok = h.run(Actor::Lead, |c| {
        c.brain_write(
            "notes",
            &note("Clean", "Nothing secret here."),
            &caller(),
            &scanner,
            quick(),
        )
    });
    assert!(matches!(ok, Ok(Outcome::Pushed { .. })), "{ok:?}");
}
