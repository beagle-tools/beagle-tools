//! `beagle crew setup`'s gh login step: a warning (never a to-do) for each
//! project whose repo no rule file gives a `gh_user` while gh holds more
//! than one login, since crew then runs that repo's gh as whichever login
//! is active.
//!
//! ```text
//! crew.toml projects ─▶ repo (origin, else `repo`) ─▶ rule file's gh_user?
//!   none for some ─▶ gh auth status ─▶ ≥ 2 logins ─▶ "! gh login: <p>: <repo> …"
//! ```

use super::Setup;
use crate::config::Config;
use crate::repo_rules;

impl Setup<'_> {
    pub(super) fn gh_login_step(&self, config: &Config) {
        let projects = repo_rules::configured(config);
        if projects.is_empty() {
            return;
        }
        let warnings = repo_rules::cli::warnings(config, self.config_path, &projects, self.host);
        if warnings.is_empty() {
            self.ok_line(
                "gh login",
                "each project's repo has a gh_user, or gh holds one login",
            );
        }
        for w in warnings {
            self.warn("gh login", &w);
        }
    }
}
