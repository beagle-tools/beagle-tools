//! `beagle crew setup` against fakes: a fresh machine walked to ready,
//! `--check` changing nothing, and a second run finding it all in place.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::Fixture;
use crate::fakes::{FakeHost, FakeRex, FakeScout, UserAct, World};
use crate::lead::Timing;
use crate::setup::{Setup, SetupEnv, Summary};
use crate::state::StateDir;

#[derive(Default)]
struct Env {
    claude: Option<PathBuf>,
    say_no: bool,
    asked: RefCell<Vec<String>>,
    said: RefCell<Vec<String>>,
    gitleaks: RefCell<bool>,
    watcher: RefCell<bool>,
    skill: RefCell<bool>,
}

impl SetupEnv for Env {
    fn home(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/home/test"))
    }
    fn which(&self, program: &str) -> Option<PathBuf> {
        match program {
            "claude" => self.claude.clone(),
            "brew" => Some(PathBuf::from("/opt/homebrew/bin/brew")),
            "beagle" => Some(PathBuf::from("/opt/homebrew/bin/beagle")),
            _ => None,
        }
    }
    fn own_beagle(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/opt/homebrew/bin/beagle"))
    }
    fn version_of(&self, _program: &Path) -> Option<String> {
        Some("beagle 1.2.3".to_owned())
    }
    fn gitleaks(&self) -> Option<PathBuf> {
        self.gitleaks
            .borrow()
            .then(|| PathBuf::from("/opt/homebrew/bin/gitleaks"))
    }
    fn ask(&self, question: &str) -> bool {
        self.asked.borrow_mut().push(question.to_owned());
        !self.say_no
    }
    fn say(&self, line: &str) {
        self.said.borrow_mut().push(line.to_owned());
    }
    fn brew_install(&self, formula: &str) -> Result<(), String> {
        assert_eq!(formula, "gitleaks");
        *self.gitleaks.borrow_mut() = true;
        Ok(())
    }
    fn watcher_status(&self, _state: &StateDir) -> Result<String, String> {
        Ok(if *self.watcher.borrow() {
            "com.beagle.crew.watch: running (pid 42)".to_owned()
        } else {
            "com.beagle.crew.watch: not installed (`beagle crew watch install`)".to_owned()
        })
    }
    fn install_watcher(&self, _state: &StateDir, _config: &Path) -> Result<String, String> {
        *self.watcher.borrow_mut() = true;
        Ok("installed".to_owned())
    }
    fn skill_current(&self, _home: &Path) -> Result<bool, String> {
        Ok(*self.skill.borrow())
    }
    fn install_skill(&self, _home: &Path) -> Result<(), String> {
        *self.skill.borrow_mut() = true;
        Ok(())
    }
}

fn run(fx: &Fixture, world: &RefCell<World>, env: &Env, check: bool) -> Summary {
    let (rex, host, scout) = (FakeRex(world), FakeHost(world), FakeScout(world));
    let config_path = fx.path("crew.toml");
    Setup {
        check,
        config_path: &config_path,
        state: StateDir::new(fx.path("state")),
        rex: &rex,
        host: &host,
        scout: &scout,
        rex_label: "crew-test".to_owned(),
        timing: Timing {
            ready: Duration::from_secs(3),
            poll: Duration::from_millis(300),
            exit: Duration::from_secs(1),
            trust: Duration::from_secs(10),
        },
        env,
    }
    .run()
}

fn fresh() -> (Fixture, RefCell<World>, Env) {
    let fx = Fixture::new();
    let env = Env {
        claude: Some(fx.path("claude")),
        ..Env::default()
    };
    let world = World::new();
    world.borrow_mut().untrusted = true;
    (fx, world, env)
}

#[test]
fn check_reports_a_fresh_machine_and_changes_nothing() {
    let (fx, world, env) = fresh();
    let sum = run(&fx, &world, &env, true);
    assert!(env.asked.borrow().is_empty(), "{:?}", env.asked.borrow());
    assert!(!fx.path("crew.toml").exists());
    let steps: Vec<&str> = sum.todo.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(
        steps,
        ["crew.toml", "/crew skill", "gitleaks"],
        "{:?}",
        sum.todo
    );
    assert!(sum.todo[0]
        .1
        .contains("`beagle crew setup` writes a starter one"));
    assert!(sum.todo[2].1.contains("`brew install gitleaks`"));
    let said = env.said.borrow().join("\n");
    assert!(said.contains("· trust: skipped"), "{said}");
    assert!(said.contains("3 thing(s) left"), "{said}");
    assert!(
        world.borrow().windows.is_empty(),
        "{:?}",
        world.borrow().windows
    );
}

#[test]
fn a_fresh_machine_is_walked_to_ready_with_one_click() {
    let (fx, world, env) = fresh();
    world.borrow_mut().user_acts = Some((2, UserAct::Trust));
    let sum = run(&fx, &world, &env, false);
    assert_eq!(sum.todo, Vec::<(String, String)>::new());
    assert_eq!(sum.fixed, 5, "config, skill, gitleaks, watcher, trust");
    let config = crate::config::load(&fx.path("crew.toml")).expect("the starter is valid");
    assert!(config.projects.is_empty(), "{:?}", config.projects);
    let w = world.borrow();
    assert_eq!(w.notices.len(), 1, "{:?}", w.notices);
    assert!(w.typed.is_empty(), "crew typed nothing: {:?}", w.typed);
    assert!(w.open_windows().is_empty(), "the trust window is closed");
    assert_eq!(w.killed_sessions.len(), 1, "the session it made is gone");
    let said = env.said.borrow().join("\n");
    assert!(said.contains("✓ trust manager: trusted"), "{said}");
    assert!(
        said.contains("Next: `beagle crew manager --config"),
        "{said}"
    );
}

#[test]
fn in_a_terminal_setup_shows_the_prompt_there_and_opens_no_window() {
    let (fx, world, env) = fresh();
    {
        let mut w = world.borrow_mut();
        w.tty = true;
        w.user_acts = Some((2, UserAct::Trust));
    }
    let sum = run(&fx, &world, &env, false);
    assert_eq!(sum.todo, Vec::<(String, String)>::new());
    assert!(
        env.asked
            .borrow()
            .iter()
            .any(|q| q.contains("Show its prompt here")),
        "{:?}",
        env.asked.borrow()
    );
    let w = world.borrow();
    assert!(w.windows.is_empty(), "no Rex window");
    assert!(w.sessions.is_empty(), "no Rex session");
    assert_eq!(w.foreground_runs.len(), 1);
    assert_eq!(w.terminated.len(), 1, "SIGTERM after the trust");
    assert_eq!(w.terminal_restored, 1);
    assert!(w.typed.is_empty(), "{:?}", w.typed);
    let said = env.said.borrow().join("\n");
    assert!(said.contains("✓ trust manager: trusted"), "{said}");
}

#[test]
fn a_second_run_finds_everything_in_place_and_asks_nothing() {
    let (fx, world, env) = fresh();
    world.borrow_mut().user_acts = Some((0, UserAct::Trust));
    run(&fx, &world, &env, false);
    env.asked.borrow_mut().clear();
    env.said.borrow_mut().clear();
    let sum = run(&fx, &world, &env, false);
    assert_eq!(sum, Summary::default());
    assert!(env.asked.borrow().is_empty(), "{:?}", env.asked.borrow());
    let said = env.said.borrow().join("\n");
    assert!(said.contains("everything was already in place"), "{said}");
}

#[test]
fn declining_leaves_each_step_with_its_command() {
    let (fx, world, mut env) = fresh();
    env.say_no = true;
    fx.write(&fx.toml());
    let sum = run(&fx, &world, &env, false);
    let todo: Vec<String> = sum.todo.iter().map(|(s, t)| format!("{s}: {t}")).collect();
    let all = todo.join("\n");
    for want in [
        "/crew skill: missing or out of date; `beagle crew skill install`",
        "gitleaks: not installed",
        "`beagle crew watch install --config",
        "trust manager:",
        "trust alpha:",
        "`beagle crew setup --config",
    ] {
        assert!(all.contains(want), "{want} in:\n{all}");
    }
    assert!(world.borrow().windows.is_empty(), "no window without a yes");
}

#[test]
fn setup_parses_and_only_the_user_fixes() {
    use crate::cli::{parse, Command};
    use crate::lead::Actor;
    use std::ffi::OsString;
    let p = |a: &[&str]| parse(a.iter().map(OsString::from).collect());
    assert_eq!(
        p(&["setup"]),
        Ok(Command::Setup(crate::setup::Args {
            check: false,
            config: None,
        }))
    );
    assert_eq!(
        p(&["setup", "--check", "--config", "/c.toml"]),
        Ok(Command::Setup(crate::setup::Args {
            check: true,
            config: Some(OsString::from("/c.toml")),
        }))
    );
    assert!(p(&["setup", "--yes"]).is_err());
    let fix = Command::Setup(crate::setup::Args {
        check: false,
        config: None,
    });
    let check = Command::Setup(crate::setup::Args {
        check: true,
        config: None,
    });
    let tmp = tempfile::tempdir().unwrap();
    let state = StateDir::new(tmp.path());
    for actor in [Actor::Lead, Actor::Manager, Actor::Watcher] {
        assert!(
            crate::authority::authorize(&fix, actor, Some(&state)).is_err(),
            "{actor:?}"
        );
        assert!(
            crate::authority::authorize(&check, actor, Some(&state)).is_ok(),
            "{actor:?}"
        );
    }
}

#[test]
fn setup_clones_a_repo_project_after_asking_and_check_only_reports_it() {
    let (fx, world, env) = fresh();
    world.borrow_mut().untrusted = false;
    let url = super::workdir::bare(fx.dir.path(), "gamma");
    let work = fx.path("work");
    fx.write(&format!(
        "work_root = \"{}\"\n{}\n[projects.gamma]\nrepo = \"{url}\"\n",
        work.display(),
        fx.toml()
    ));
    let dest = work.join("gamma");
    let sum = run(&fx, &world, &env, true);
    let todo = sum.todo.iter().find(|(s, _)| s == "clone gamma").unwrap();
    assert!(todo.1.contains("isn't cloned yet"), "{todo:?}");
    assert!(!dest.exists(), "--check changes nothing");
    let sum = run(&fx, &world, &env, false);
    assert!(
        !sum.todo.iter().any(|(s, _)| s.contains("gamma")),
        "{:?}",
        sum.todo
    );
    assert!(dest.join("README.md").exists());
    assert!(
        env.asked
            .borrow()
            .iter()
            .any(|q| q == &format!("Clone {url} into {}?", dest.display())),
        "{:?}",
        env.asked.borrow()
    );
    let said = env.said.borrow().join("\n");
    assert!(said.contains("✓ clone gamma: cloned"), "{said}");
    assert!(said.contains("✓ trust gamma: Claude Code trusts"), "{said}");
}

#[test]
fn check_warns_of_a_repo_with_no_gh_user_when_gh_holds_two_logins() {
    use super::repo_rules_launch::origin;
    let said_for = |extra: &str, logins: &[&str]| {
        let (fx, world, env) = fresh();
        fx.write(&fx.toml());
        origin(&fx.path("alpha"), "git@github.com:acme/widgets.git");
        let rules = fx.path("crew").join("repos");
        std::fs::create_dir_all(&rules).unwrap();
        let rule = format!("+++\nmatch = \"acme/*\"\nmerge = \"never\"\n{extra}\n+++\n");
        std::fs::write(rules.join("acme.md"), rule).unwrap();
        world.borrow_mut().gh_logins = logins.iter().map(|l| (*l).to_owned()).collect();
        let sum = run(&fx, &world, &env, true);
        assert!(
            !sum.todo.iter().any(|(s, _)| s == "gh login"),
            "a warning, not a to-do"
        );
        let said = env.said.borrow().join("\n");
        said
    };
    let said = said_for("", &["me", "work"]);
    assert!(
        said.contains("! gh login: alpha: acme/widgets has no gh_user in any rule file"),
        "{said}"
    );
    for said in [
        said_for("", &["me"]),
        said_for("gh_user = \"me\"", &["me", "work"]),
    ] {
        assert!(!said.contains("! gh login"), "{said}");
        assert!(
            said.contains("✓ gh login: each project's repo has a gh_user"),
            "{said}"
        );
    }
}
