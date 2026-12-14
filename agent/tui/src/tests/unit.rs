// Tests fail loudly on a broken fixture; unwrap is the clearest way.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::VecDeque;

use super::*;

/// Scripted answers for one verb.
type Answers = VecDeque<Result<String, String>>;

/// A launchctl that records every call and answers from a script per verb
/// (`Ok(stdout)` / `Err(stderr)`); a verb with no answers left succeeds
/// with no output, except `print`, which repeats its last answer.
#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
    answers: RefCell<Vec<(&'static str, Answers)>>,
    last_print: RefCell<Option<Result<String, String>>>,
}

impl Fake {
    fn answer(self, verb: &'static str, list: &[Result<&str, &str>]) -> Self {
        let list = list
            .iter()
            .map(|r| r.map(str::to_owned).map_err(str::to_owned))
            .collect();
        self.answers.borrow_mut().push((verb, list));
        self
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Launchctl for Fake {
    fn run(&self, args: &[&str]) -> Result<String> {
        self.calls.borrow_mut().push(args.join(" "));
        let verb = args[0];
        let next = self
            .answers
            .borrow_mut()
            .iter_mut()
            .find(|(v, _)| *v == verb)
            .and_then(|(_, list)| list.pop_front());
        let answer = match (verb, next) {
            ("print", Some(a)) => {
                *self.last_print.borrow_mut() = Some(a.clone());
                a
            }
            ("print", None) => self
                .last_print
                .borrow()
                .clone()
                .unwrap_or_else(|| Ok(String::new())),
            (_, Some(a)) => a,
            (_, None) => Ok(String::new()),
        };
        answer.map_err(|e| anyhow::anyhow!("launchctl {} failed: {e}", args.join(" ")))
    }

    fn pause(&self, _: Duration) {}
}

const RUNNING: &str = "gui/501/com.agentd.daemon = {\n\tstate = running\n\tpid = 4242\n}";
const EXIT_78: &str =
    "gui/501/com.agentd.daemon = {\n\tstate = not running\n\tlast exit code = 78: EX_CONFIG\n}";

#[test]
fn reregistering_boots_out_bootstraps_and_kickstarts() {
    let lc = Fake::default().answer("bootout", &[Err("Boot-out failed: 3: No such process")]);
    reregister(&lc, "gui/501", Path::new("/p/com.agentd.daemon.plist")).unwrap();
    assert_eq!(
        lc.calls(),
        [
            "bootout gui/501/com.agentd.daemon",
            "bootstrap gui/501 /p/com.agentd.daemon.plist",
            "kickstart gui/501/com.agentd.daemon",
        ]
    );
}

#[test]
fn bootstrap_is_retried_while_the_old_job_goes_away() {
    let lc = Fake::default().answer("bootstrap", &[Err("5: Input/output error")]);
    reregister(&lc, "gui/501", Path::new("/p.plist")).unwrap();
    assert_eq!(
        lc.calls()
            .iter()
            .filter(|c| c.starts_with("bootstrap"))
            .count(),
        2
    );

    let failing = [Err("5: Input/output error"); 3];
    let lc = Fake::default().answer("bootstrap", &failing);
    let err = reregister(&lc, "gui/501", Path::new("/p.plist")).unwrap_err();
    assert!(err.to_string().contains("Input/output"), "{err}");
    assert!(!lc.calls().iter().any(|c| c.starts_with("kickstart")));
}

#[test]
fn a_pid_means_running() {
    let lc = Fake::default().answer("print", &[Ok("state = spawn scheduled"), Ok(RUNNING)]);
    let pid = wait_running(&lc, "gui/501", Duration::from_secs(5), "beagle agent").unwrap();
    assert_eq!(pid, 4242);
}

#[test]
fn exit_78_fails_loudly_with_the_fix() {
    let lc = Fake::default().answer("print", &[Ok(EXIT_78)]);
    let err = wait_running(&lc, "gui/501", Duration::from_secs(2), "beagle agent")
        .unwrap_err()
        .to_string();
    assert!(err.contains("did not come up"), "{err}");
    assert!(err.contains("EX_CONFIG"), "{err}");
    assert!(err.contains("`beagle agent daemon install`"), "{err}");
}

#[test]
fn other_exit_codes_and_unloaded_units_are_named_too() {
    let lc = Fake::default().answer("print", &[Ok("\tlast exit code = 1\n")]);
    let err = wait_running(&lc, "d", Duration::from_secs(1), "agentctl").unwrap_err();
    assert!(err.to_string().contains("last exit code 1)"), "{err}");
    let lc = Fake::default().answer("print", &[Err("Could not find service")]);
    assert!(!loaded(&lc, "d"));
    let err = wait_running(&lc, "d", Duration::from_secs(1), "agentctl").unwrap_err();
    assert!(
        err.to_string().starts_with("agentd did not come up —"),
        "{err}"
    );
}

#[test]
fn last_exit_parsing() {
    assert_eq!(parse_last_exit(EXIT_78).as_deref(), Some("78"));
    assert_eq!(
        parse_last_exit("\tlast exit code = (never exited)\n").as_deref(),
        Some("(never exited)")
    );
    assert_eq!(parse_last_exit(RUNNING), None);
}
