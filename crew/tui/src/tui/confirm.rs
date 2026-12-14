//! What each action key does before anything runs (`crew/docs/tui.md`,
//! "Confirm"): refuse in the footer when it doesn't apply, else ask with a
//! confirm pane, as `beagle sandbox` does. Only `t` (a jump) runs without
//! asking. Pure, like `app.rs`.

use super::act::Job;
use super::app::{App, Effect, Item};
use super::keys::Action;
use super::open::Tab;

/// A question over the screen: `y` runs `job`, `n` drops it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Confirm {
    pub(crate) title: String,
    pub(crate) body: Vec<String>,
    pub(crate) job: Job,
    /// Drawn red: `stop --all`.
    pub(crate) danger: bool,
}

/// The seat a key acts on: a project's lead, or the manager (`None`).
struct Seat {
    project: Option<String>,
    state: &'static str,
}

impl Seat {
    fn who(&self) -> String {
        self.project
            .clone()
            .unwrap_or_else(|| "the manager".to_owned())
    }
}

fn ask(title: String, body: &[&str], job: Job) -> Confirm {
    Confirm {
        title,
        body: body.iter().map(|s| (*s).to_owned()).collect(),
        job,
        danger: false,
    }
}

impl App {
    /// One of `t R s F ! u`.
    pub(crate) fn act(&mut self, action: Action) -> Effect {
        if let Some(job) = &self.busy {
            let note = format!("wait: {job} is still running");
            return self.note(&note);
        }
        let stop_set = self.view.as_ref().is_some_and(|v| v.stop.is_some());
        if action == Action::Unstop {
            if !stop_set {
                return self.note("STOP isn't set");
            }
            self.confirm = Some(ask(
                "CLEAR STOP".to_owned(),
                &[
                    "Leads can start and resume again, and the watcher goes back",
                    "to work. Nothing restarts by itself until it does.",
                ],
                Job::Unstop,
            ));
            return Effect::None;
        }
        if action == Action::StopAll {
            self.confirm = Some(Confirm {
                title: "STOP EVERYTHING".to_owned(),
                body: vec![
                    "Latches STOP first: nothing starts and the watcher idles.".to_owned(),
                    "Then every lead writes its handoff (one shared wait of up".to_owned(),
                    "to 60 s) and ends, the manager ends, and every crew-started".to_owned(),
                    "sandbox run is stopped. u clears STOP afterwards.".to_owned(),
                ],
                job: Job::StopAll,
                danger: true,
            });
            return Effect::None;
        }
        if action == Action::Stop {
            if let Some(job) = self.run_to_stop() {
                let Job::StopRun { id, .. } = &job else {
                    return Effect::None;
                };
                self.confirm = Some(ask(
                    format!("STOP RUN {id}"),
                    &[
                        "Ends its round and tears it down (beagle sandbox stop).",
                        "Recorded as asked for, so the watcher won't resume it.",
                    ],
                    job,
                ));
                return Effect::None;
            }
        }
        self.act_seat(action, stop_set)
    }

    /// `t R s F` on the lead or the manager under the cursor.
    fn act_seat(&mut self, action: Action, stop_set: bool) -> Effect {
        let Some(seat) = self.seat() else {
            return Effect::None;
        };
        let who = seat.who();
        let alive = seat.state == "alive";
        let lead = seat.project.clone();
        match action {
            Action::Jump if alive => return Effect::Run(Job::Jump(lead)),
            Action::Jump => {
                return self.note(&format!("{who} isn't running: R starts or resumes it"))
            }
            Action::Start | Action::Fresh if stop_set => {
                return self.note("STOP is set: nothing starts until u clears it");
            }
            Action::Start if alive => return self.note(&format!("{who} is alive: t jumps to it")),
            Action::Start => {
                let resume = matches!(seat.state, "dead" | "stopped");
                let verb = if resume { "RESUME" } else { "START" };
                let body: &[&str] = if resume {
                    &[
                        "Resumes its Claude session in a new window in Rex, with",
                        "the same model and effort. If Claude Code asks to trust the",
                        "folder, answer in that window.",
                    ]
                } else {
                    &[
                        "Opens a new window in Rex with a new Claude session for it.",
                        "If Claude Code asks to trust the folder, answer in that window.",
                    ]
                };
                let job = lead.map_or(Job::StartManager, Job::Start);
                self.confirm = Some(ask(format!("{verb} {}", who.to_uppercase()), body, job));
            }
            Action::Stop if !alive => return self.note(&format!("{who} isn't running")),
            Action::Stop => {
                let body: &[&str] = if lead.is_some() {
                    &[
                        "Asks the lead to write its handoff, then ends it (/exit,",
                        "then SIGTERM) and closes its window. Its scout task stays",
                        "as it is; R resumes it later.",
                    ]
                } else {
                    &[
                        "Ends the manager (/exit, then SIGTERM) and closes its",
                        "window. R starts it again.",
                    ]
                };
                let job = lead.map_or(Job::StopManager, Job::Stop);
                self.confirm = Some(ask(format!("STOP {}", who.to_uppercase()), body, job));
            }
            Action::Fresh if seat.state == "none" => {
                return self.note(&format!("{who} has never run: R starts it"));
            }
            Action::Fresh => {
                let job = lead.map_or(Job::FreshManager, Job::Fresh);
                self.confirm = Some(ask(
                    format!("FRESH {}", who.to_uppercase()),
                    &[
                        "Stops it (the handoff first, if running), then starts a",
                        "new Claude session with the current role prompt. The old",
                        "session stays in its record.",
                    ],
                    job,
                ));
            }
            _ => {}
        }
        Effect::None
    }

    /// `y`/enter (`Some(true)`), `n`/esc/q (`Some(false)`), or any other
    /// key (`None`: still asking).
    pub(crate) fn confirm_key(&mut self, answer: Option<bool>) -> Effect {
        match answer {
            Some(true) => self
                .confirm
                .take()
                .map_or(Effect::None, |c| Effect::Run(c.job)),
            Some(false) => {
                self.confirm = None;
                Effect::None
            }
            None => Effect::None,
        }
    }

    /// The seat under the cursor, or the open detail's lead.
    fn seat(&self) -> Option<Seat> {
        let s = &self.view.as_ref()?.status;
        let project = match (&self.open, self.selected()?) {
            (Some(open), _) => Some(open.project.clone()),
            (None, Item::Manager) => None,
            (None, item) => Some(self.project_of(item)?.to_owned()),
        };
        let state = match &project {
            Some(p) => s.projects.iter().find(|r| &r.project == p)?.lead.state,
            None => s.manager.state,
        };
        Some(Seat { project, state })
    }

    /// On the Workers tab, the selected run while it is running.
    fn run_to_stop(&self) -> Option<Job> {
        let open = self.open.as_ref().filter(|o| o.tab == Tab::Workers)?;
        let w = self.worker()?;
        let running = w
            .run
            .as_ref()
            .map_or(w.worker.status == crate::worker::RUNNING, |r| {
                matches!(r.status.as_str(), "starting" | "running")
            });
        running.then(|| Job::StopRun {
            project: open.project.clone(),
            id: w.worker.sandbox_id.clone(),
        })
    }
}
