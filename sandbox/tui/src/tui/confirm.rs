//! The y/n questions in front of the keys that change a run: `s` stop,
//! `R` resume, `d` / `a` block / allow a host. Each builds the
//! `beagle sandbox …` command it will run, or says in the footer why not.

use beagle_tui::chrome::Tone;

use super::app::{App, Confirm, Job, Tab};
use super::data::Health;

impl App {
    pub(super) fn ask_stop(&mut self) {
        let Some(row) = self.selected() else { return };
        if !row.health.live() && row.health != Health::Orphaned {
            let message = format!("{} has already ended ({})", row.id, row.health.label());
            self.set_status(message, Tone::Info);
            return;
        }
        let id = row.id.clone();
        let body = if row.health == Health::Orphaned {
            "Its runner is gone, so stop tears the containers down itself.".to_owned()
        } else {
            "The runner ends the round, writes a checkpoint, pushes the WIP and tears down."
                .to_owned()
        };
        self.confirm = Some(Confirm {
            title: "STOP".to_owned(),
            body: vec![format!("Stop sandbox {id}?"), String::new(), body],
            job: Job {
                what: "stop".to_owned(),
                args: words(&["sandbox", "stop", &id]),
                id,
            },
        });
    }

    pub(super) fn ask_resume(&mut self) {
        let Some(row) = self.selected() else { return };
        let refusal = match row.health {
            h if h.live() => Some("is still running; s stops it first"),
            Health::Orphaned => Some("lost its runner; s tears it down, then R resumes"),
            Health::Done => Some("is done; a done run doesn't resume"),
            _ => None,
        };
        if let Some(why) = refusal {
            let message = format!("{} {why}", row.id);
            self.set_status(message, Tone::Info);
            return;
        }
        let id = row.id.clone();
        let next = row.state.attempt.max(1) + 1;
        let reason = row
            .state
            .stop_reason
            .as_deref()
            .unwrap_or("failed")
            .to_owned();
        self.confirm = Some(Confirm {
            title: "RESUME".to_owned(),
            body: vec![
                format!("Resume sandbox {id} as attempt {next}?"),
                String::new(),
                format!("It stopped: {reason}. The runner starts detached in tmux,"),
                "from the checkpoint and the pushed (or bundled) branch.".to_owned(),
            ],
            job: Job {
                what: "resume".to_owned(),
                args: words(&["sandbox", "resume", &id, "--detach"]),
                id,
            },
        });
    }

    pub(super) fn ask_net(&mut self, verb: &str) {
        let Some(open) = self.open.as_ref().filter(|o| o.tab == Tab::Traffic) else {
            self.set_status("n opens the traffic; d / a act on its rows", Tone::Info);
            return;
        };
        let Some(host) = open
            .feed
            .lines
            .get(open.cursor)
            .and_then(|l| l.host.clone())
        else {
            self.set_status("no host on this row", Tone::Info);
            return;
        };
        let id = open.id.clone();
        if !self.selected().is_some_and(|r| r.health.live()) {
            self.set_status("the proxy only runs while the sandbox does", Tone::Info);
            return;
        }
        let effect = if verb == "block" {
            "Requests to it are refused from now on, without a restart."
        } else {
            "Any block on it is lifted and it is allowed, without a restart."
        };
        self.confirm = Some(Confirm {
            title: verb.to_uppercase(),
            body: vec![
                format!("{} {host} in sandbox {id}?", capitalised(verb)),
                String::new(),
                effect.to_owned(),
            ],
            job: Job {
                what: format!("{verb} {host}"),
                args: words(&["sandbox", "net", &id, verb, &host]),
                id,
            },
        });
    }
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| (*s).to_owned()).collect()
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}
