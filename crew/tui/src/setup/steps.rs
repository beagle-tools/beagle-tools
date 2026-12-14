//! `beagle crew setup`'s steps, in the order [`Setup::run`] runs them.

use std::path::{Path, PathBuf};

use super::{starter_toml, Setup, Summary};
use crate::config::{self, Config, RoleName};
use crate::lead::{Actor, Crew, Trusted};

impl Setup<'_> {
    pub(super) fn config_step(&self, sum: &mut Summary) -> Option<Config> {
        let path = self.config_path;
        if !path.exists() {
            let claude = self.env.which("claude");
            let question = format!("No crew.toml at {}. Write a starter one?", path.display());
            match claude {
                None => {
                    self.todo(
                        "crew.toml",
                        format!(
                            "none at {}, and no `claude` on PATH to put in it: install Claude \
                             Code, then run `beagle crew setup` again",
                            path.display()
                        ),
                        sum,
                    );
                    return None;
                }
                Some(claude) if self.offer(&question) => {
                    if let Err(e) = write_new(path, &starter_toml(&claude)) {
                        self.todo("crew.toml", e, sum);
                        return None;
                    }
                    self.fixed(
                        "crew.toml",
                        &format!(
                            "wrote a starter at {} (add [projects.<slug>] folders as you go)",
                            path.display()
                        ),
                        sum,
                    );
                }
                Some(_) => {
                    self.todo(
                        "crew.toml",
                        format!(
                            "none at {}; `beagle crew setup` writes a starter one",
                            path.display()
                        ),
                        sum,
                    );
                    return None;
                }
            }
        }
        match config::load(path) {
            Ok(c) => {
                self.ok_line(
                    "crew.toml",
                    &format!(
                        "{} is valid ({} project(s))",
                        path.display(),
                        c.projects.len()
                    ),
                );
                Some(c)
            }
            Err(problems) => {
                let more = match problems.len() {
                    1 => String::new(),
                    n => format!(" (and {} more)", n - 1),
                };
                self.todo(
                    "crew.toml",
                    format!(
                        "{}: {}{more}; `beagle crew config check` lists every problem",
                        path.display(),
                        problems.first().map_or("invalid", String::as_str)
                    ),
                    sum,
                );
                None
            }
        }
    }

    pub(super) fn claude_step(&self, config: &Config, sum: &mut Summary) {
        let mut paths: Vec<PathBuf> = [RoleName::Manager, RoleName::Lead]
            .into_iter()
            .filter_map(|r| config.runner_for(r).map(|r| config::expand(&r.path)))
            .collect();
        paths.dedup();
        for path in paths {
            match self.host.claude_version(&path) {
                Some(v) => self.ok_line("claude", &format!("{v} at {}", path.display())),
                None => self.todo(
                    "claude",
                    format!(
                        "{} doesn't run (`--version`); fix [runners.claude] path in {} \
                         (`command -v claude` prints it)",
                        path.display(),
                        self.config_path.display()
                    ),
                    sum,
                ),
            }
        }
    }

    pub(super) fn beagle_step(&self, sum: &mut Summary) {
        let Some(own) = self.env.own_beagle() else {
            self.todo(
                "beagle",
                "this isn't an installed `beagle`; run `beagle crew setup` from the installed \
                 one (leads are pinned to the beagle that starts them)"
                    .to_owned(),
                sum,
            );
            return;
        };
        let version = self
            .env
            .version_of(&own)
            .unwrap_or_else(|| "beagle (version unknown)".to_owned());
        let on_path = self.env.which("beagle");
        let same = on_path.as_ref().is_some_and(|p| {
            std::fs::canonicalize(p).ok() == std::fs::canonicalize(&own).ok() || *p == own
        });
        if same {
            self.ok_line("beagle", &format!("{version} at {}", own.display()));
        } else {
            self.ok_line(
                "beagle",
                &format!(
                    "{version} at {}; crew's sessions use this one, though `beagle` on your \
                     PATH is {}",
                    own.display(),
                    on_path.map_or_else(|| "missing".to_owned(), |p| p.display().to_string())
                ),
            );
        }
    }

    pub(super) fn skill_step(&self, sum: &mut Summary) {
        let Some(home) = self.env.home() else {
            self.todo("/crew skill", "$HOME is not set".to_owned(), sum);
            return;
        };
        match self.env.skill_current(&home) {
            Ok(true) => self.ok_line("/crew skill", "installed and current"),
            Ok(false) | Err(_)
                if self.offer("Install the /crew skill into ~/.claude/skills/crew?") =>
            {
                match self.env.install_skill(&home) {
                    Ok(()) => self.fixed("/crew skill", "installed", sum),
                    Err(e) => self.todo("/crew skill", e, sum),
                }
            }
            _ => self.todo(
                "/crew skill",
                "missing or out of date; `beagle crew skill install`".to_owned(),
                sum,
            ),
        }
    }

    pub(super) fn gitleaks_step(&self, sum: &mut Summary) {
        if let Some(p) = self.env.gitleaks() {
            self.ok_line(
                "gitleaks",
                &format!("{} (brain notes are scanned)", p.display()),
            );
            return;
        }
        let brew = self.env.which("brew").is_some();
        if brew && self.offer(
            "gitleaks is missing (crew scans brain notes with it). Run `brew install gitleaks`?",
        ) {
            match self.env.brew_install("gitleaks") {
                Ok(()) => self.fixed("gitleaks", "installed with Homebrew", sum),
                Err(e) => self.todo(
                    "gitleaks",
                    format!("`brew install gitleaks` failed: {e}"),
                    sum,
                ),
            }
            return;
        }
        self.todo(
            "gitleaks",
            "not installed (brain notes need it); `brew install gitleaks`".to_owned(),
            sum,
        );
    }

    pub(super) fn rex_step(&self, sum: &mut Summary) -> bool {
        match self.rex.find_session(&self.rex_label) {
            Ok(_) => {
                self.ok_line("Rex", "reachable");
                true
            }
            Err(e) => {
                self.todo(
                    "Rex",
                    format!(
                        "not reachable ({}); open the Rex app, then `beagle crew setup` again",
                        crate::audit::first_line(&e)
                    ),
                    sum,
                );
                false
            }
        }
    }

    pub(super) fn watcher_step(&self, sum: &mut Summary) {
        let status = match self.env.watcher_status(&self.state) {
            Ok(s) => s,
            Err(e) => {
                self.say_skip("watcher", &crate::audit::first_line(&e));
                return;
            }
        };
        let first = status.lines().next().unwrap_or_default().to_owned();
        if first.contains("(pid ") {
            self.ok_line("watcher", &first);
            return;
        }
        if self
            .offer("The watcher (resumes crashed leads, follows scout) isn't running. Install it?")
        {
            match self.env.install_watcher(&self.state, self.config_path) {
                Ok(_) => self.fixed("watcher", "installed and started (launchd)", sum),
                Err(e) => self.todo("watcher", crate::audit::first_line(&e).clone(), sum),
            }
            return;
        }
        self.todo(
            "watcher",
            format!(
                "{}; `beagle crew watch install{}`",
                first.split(" (`").next().unwrap_or(&first),
                self.config_flag()
            ),
            sum,
        );
    }

    /// ` --config <path>` when it isn't the default file.
    pub(super) fn config_flag(&self) -> String {
        if config::default_path().as_deref() == Some(self.config_path) {
            String::new()
        } else {
            format!(" --config {}", self.config_path.display())
        }
    }

    pub(super) fn trust_steps(&self, config: &Config, sum: &mut Summary) {
        let crew = Crew {
            config,
            config_path: self.config_path,
            state: self.state.clone(),
            rex: self.rex,
            host: self.host,
            scout: self.scout,
            rex_label: self.rex_label.clone(),
            actor: Actor::User,
            timing: self.timing,
        };
        let manager = if self.check {
            Ok(config
                .roles
                .manager
                .as_ref()
                .and_then(|m| m.dir.as_deref())
                .map_or_else(|| self.state.root().join("manager"), config::expand))
        } else {
            crew.manager_dir()
        };
        let mut folders = Vec::new();
        match manager {
            Ok(d) => folders.push(("manager".to_owned(), d)),
            Err(e) => self.todo("trust manager", e, sum),
        }
        let again = format!("beagle crew setup{}", self.config_flag());
        for slug in config.projects.keys() {
            let Some(dir) = config.project_dir(slug) else {
                continue;
            };
            if self.clone_step(&crew, slug, &dir, &again, sum) {
                folders.push((slug.clone(), dir));
            }
        }
        for (who, dir) in folders {
            let step = format!("trust {who}");
            let Ok(real) = std::fs::canonicalize(&dir) else {
                let todo = if who == "manager" && self.check {
                    format!("{} doesn't exist yet; `{again}` makes it", dir.display())
                } else {
                    format!("{} doesn't exist; fix its dir in crew.toml", dir.display())
                };
                self.todo(&step, todo, sum);
                continue;
            };
            if self.host.folder_trusted(&real) {
                self.ok_line(&step, &format!("Claude Code trusts {}", real.display()));
                continue;
            }
            let question = if crew.from_terminal() {
                format!(
                    "Claude Code hasn't trusted {} yet. Show its prompt here so you can pick \
                     \"Yes, I trust this folder\"?",
                    real.display()
                )
            } else {
                format!(
                    "Claude Code hasn't trusted {} yet. Open it in a Rex window so you can \
                     click \"Yes, I trust this folder\"?",
                    real.display()
                )
            };
            if !self.offer(&question) {
                self.todo(
                    &step,
                    format!(
                        "{} isn't trusted yet; `{again}` opens its prompt",
                        real.display()
                    ),
                    sum,
                );
                continue;
            }
            match crew.trust_folder(&real, &again) {
                Ok(Trusted::Already) => {
                    self.ok_line(&step, &format!("Claude Code trusts {}", real.display()));
                }
                Ok(Trusted::Now) => self.fixed(&step, &format!("trusted {}", real.display()), sum),
                Err(e) => self.todo(&step, e, sum),
            }
        }
    }
}

/// Writes `text` to a new file at `path` (never over an existing one).
fn write_new(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}
