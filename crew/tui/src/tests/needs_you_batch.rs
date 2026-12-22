//! The batched `needs you` line against scout's list: every open block
//! with its title, question and code, the new ones first; a new block
//! while one batch is unanswered lists them all again; a block that
//! already ended is never asked about.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::lead::H;
use super::needs_you::blocked;
use super::status::task_file;
use crate::lead::Actor;
use crate::ports::ScoutRow;
use crate::relay::code_for;
use crate::watch::{Every, NoHooks, Watcher};

const T1: &str = "2026-12-14T21:00:00Z";
const T2: &str = "2026-12-14T21:05:00Z";

/// One open block: project, task, title, block time, question.
type Open<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str);

/// Scout's list: alpha and beta active, with `open` blocked (each
/// logged with its question, its task file titled).
fn set_blocks(h: &H, open: &[Open<'_>]) {
    let rows = ["alpha", "beta"]
        .iter()
        .map(|p| {
            let dir = h.fx.path(&format!("store/{p}"));
            std::fs::create_dir_all(&dir).unwrap();
            let mut log = "# log\n".to_owned();
            let mut row = ScoutRow {
                id: (*p).to_owned(),
                status: "active".to_owned(),
                tasks_total: 9,
                changed: BTreeMap::new(),
                dir: dir.clone(),
                ..ScoutRow::default()
            };
            for (_, task, title, at, q) in open.iter().filter(|o| o.0 == *p) {
                task_file(&dir, task, title);
                writeln!(log, "- **2026-12-14 21:00 UTC** `{task}` blocked: {q}").unwrap();
                row.blocked.push((*task).to_owned());
                row.changed.insert((*task).to_owned(), (*at).to_owned());
            }
            std::fs::write(dir.join("log.md"), log).unwrap();
            row
        })
        .collect();
    h.world.borrow_mut().rows = rows;
}

fn tick(h: &H, w: &mut Watcher<NoHooks>, secs: i64) -> Vec<String> {
    h.world.borrow_mut().clock += secs;
    let now = h.world.borrow().clock;
    h.run(Actor::Watcher, |c| w.tick(c, now))
}

fn needs_you(h: &H) -> Vec<String> {
    h.typed()
        .into_iter()
        .filter(|t| t.starts_with("[crew] needs you"))
        .collect()
}

fn setup() -> (H, Watcher<NoHooks>) {
    let h = H::new("");
    h.start("alpha").unwrap();
    h.start("beta").unwrap();
    h.run(Actor::User, |c| c.manager(false)).unwrap();
    let mut w = Watcher::new(&h.state(), h.fx.path("events"), NoHooks, Every::default());
    tick(&h, &mut w, 0);
    (h, w)
}

fn emit(h: &H, project: &str, task: &str, at: &str) {
    beagle_utils::events::append(&h.fx.path("events"), &blocked(project, task, at, "q")).unwrap();
}

#[test]
fn a_new_block_lists_every_open_block_with_codes_at_the_end() {
    let (h, mut w) = setup();
    let merge = (
        "alpha",
        "03-add-retry",
        "Add retry",
        T1,
        "PR #12 is green: merge it?",
    );
    set_blocks(&h, &[merge]);
    emit(&h, "alpha", "03-add-retry", T1);
    tick(&h, &mut w, 1);
    let c1 = code_for("alpha", "03-add-retry", T1);
    assert_eq!(
        needs_you(&h),
        [format!(
            "[crew] needs you: 1 block waits on the user: new: alpha 03-add-retry \"Add retry\": \
             PR #12 is green: merge it? [{c1}]. Ask the user once, in one message: one plain \
             line per block (project, task, question), the codes at the end, as \"Answer with: \
             {c1} <answer>\". Never one message per block. They answer here in plain \
             words or with the codes; crew relays each."
        )]
    );

    // Unanswered, a second block arrives: the next line lists both, the
    // new one first and marked.
    let host = ("beta", "02-ship", "Ship it", T2, "Which host?");
    set_blocks(&h, &[merge, host]);
    emit(&h, "beta", "02-ship", T2);
    tick(&h, &mut w, 1);
    let c2 = code_for("beta", "02-ship", T2);
    let lines = needs_you(&h);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[1].starts_with(&format!(
            "[crew] needs you: 2 blocks wait on the user (1 new): new: beta 02-ship \"Ship \
             it\": Which host? [{c2}]; alpha 03-add-retry \"Add retry\": PR #12 is green: \
             merge it? [{c1}]."
        )),
        "{lines:?}"
    );
    assert!(
        lines[1].contains(&format!("\"Answer with: {c2} <answer>, {c1} <answer>\"")),
        "{lines:?}"
    );
    // Nothing new: nothing typed again.
    tick(&h, &mut w, 60);
    assert_eq!(needs_you(&h).len(), 2);
}

#[test]
fn a_block_that_already_ended_is_never_asked_about() {
    let (h, mut w) = setup();
    // Scout shows alpha with nothing blocked: 03 was unblocked before
    // the watcher read its event.
    set_blocks(&h, &[]);
    emit(&h, "alpha", "03-add-retry", T1);
    let log = tick(&h, &mut w, 1);
    assert_eq!(needs_you(&h), Vec::<String>::new());
    assert!(!log.iter().any(|l| l.contains("needs you")), "{log:?}");
}
