//! Arguments → [`Command`]. Pure: no filesystem, no environment.

use std::ffi::OsString;

use crate::aws::plan::{is_profile, is_region};
use crate::github::check::CheckGithub;
use crate::github::user::{valid_login, UserChange};
use crate::github::SetGithub;
use crate::net::rules::Action;

/// What `beagle sandbox` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    /// `--help`, `-h` or `help`.
    Help,
    /// No arguments: the TUI on a terminal, else the help.
    Tui,
    /// `version`, `--version`, `-V`.
    Version,
    /// `plan new <name>`.
    PlanNew {
        /// The plan name (or path), as given.
        name: OsString,
    },
    /// `plan check <file>`.
    PlanCheck {
        /// The plan file.
        file: OsString,
    },
    /// `image build [--browser] [--toolchains <list>]`: the image (and
    /// the images it is built on).
    ImageBuild {
        /// The image to build.
        image: crate::image::Variant,
    },
    /// `net up <id> [<plan>]` (hidden): the network, proxy and agent pod,
    /// to check the network by hand until `run` exists.
    NetUp {
        /// The sandbox id.
        id: String,
        /// The plan whose `## Network` hosts to allow, if any.
        plan: Option<OsString>,
    },
    /// `auth set-claude`: store Claude's token, read from stdin.
    AuthSetClaude,
    /// `auth set-github --app-id <n> --installation-id <n> --key <file.pem>`.
    AuthSetGithub(crate::github::SetGithub),
    /// `auth status`: which credentials are stored (never shows them).
    AuthStatus,
    /// `auth check-github <owner/repo> [-- <command> …]`.
    AuthCheckGithub(crate::github::check::CheckGithub),
    /// `auth set-github-user <login> [--default]`, `--remove <login>` or
    /// `--clear`: edit the allow-list of GitHub logins runs may use
    /// instead of the App.
    AuthSetGithubUser(UserChange),
    /// `auth set-aws`: the AWS assumer user's key, from stdin, into the Keychain.
    AuthSetAws,
    /// `auth aws [--region <r>] [--profile <name>] <aws args…>`: one `aws`
    /// command as the sandbox's read-only role (or, with `--profile`, that
    /// SSO profile's current login), to check the setup.
    AuthAws {
        /// The region (default `us-east-1`).
        region: String,
        /// SSO mode's profile.
        profile: Option<String>,
        /// The arguments after `aws`.
        args: Vec<OsString>,
    },
    /// `net down <id>` (hidden): removes what `net up` made.
    NetDown {
        /// The sandbox id.
        id: String,
    },
    /// `net <id> [--follow|--no-follow] [--json]`: the proxy access log.
    NetWatch {
        /// The sandbox id.
        id: String,
        /// `--follow` / `--no-follow`; `None` = follow when stdout is a TTY.
        follow: Option<bool>,
        /// JSON lines instead of rows.
        json: bool,
    },
    /// `net <id> block|allow <domain>`.
    NetChange {
        /// The sandbox id.
        id: String,
        /// Block or allow.
        action: Action,
        /// The domain as typed; checked by `net::rules::parse_host`.
        domain: String,
    },
    /// `net <id> rules`: the allow and block lists.
    NetRules {
        /// The sandbox id.
        id: String,
    },
    /// `run`, `ls`, `logs`, `stop`, `doctor` (and the hidden `runner`).
    Run(crate::run::Cmd),
}

/// Parses the arguments after `sandbox`.
pub(crate) fn parse(args: Vec<OsString>) -> Result<Command, String> {
    let words: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if let Some(cmd) = crate::run::parse(&args) {
        return cmd.map(Command::Run);
    }
    match words.as_slice() {
        [] => Ok(Command::Tui),
        ["help" | "--help" | "-h"] => Ok(Command::Help),
        ["version" | "--version" | "-V"] => Ok(Command::Version),
        ["plan", "new", name] if !name.starts_with('-') => {
            Ok(Command::PlanNew { name: third(args) })
        }
        ["plan", "check", file] if !file.starts_with('-') => {
            Ok(Command::PlanCheck { file: third(args) })
        }
        ["image", "build", flags @ ..] => {
            image_flags(flags).map(|image| Command::ImageBuild { image })
        }
        ["net", "up", id] if !id.starts_with('-') => Ok(Command::NetUp {
            id: (*id).to_owned(),
            plan: None,
        }),
        ["net", "up", id, plan] if !id.starts_with('-') && !plan.starts_with('-') => {
            Ok(Command::NetUp {
                id: (*id).to_owned(),
                plan: args.into_iter().nth(3),
            })
        }
        ["net", "down", id] if !id.starts_with('-') => Ok(Command::NetDown {
            id: (*id).to_owned(),
        }),
        ["auth", "set-claude"] => Ok(Command::AuthSetClaude),
        ["auth", "status"] => Ok(Command::AuthStatus),
        ["auth", "set-github", ..] => set_github(&args[2..]).map(Command::AuthSetGithub),
        ["auth", "check-github", repo, rest @ ..] if !repo.starts_with('-') => {
            check_github(repo, rest, &args)
        }
        ["auth", "set-github-user", rest @ ..] => set_github_user(rest).map(Command::AuthSetGithubUser),
        ["auth", "set-aws"] => Ok(Command::AuthSetAws),
        ["auth", "aws", rest @ ..] => auth_aws(rest, args.into_iter().skip(2).collect()),
        ["auth", ..] => Err(format!(
            "auth: expected `set-claude`, `set-github …`, `set-github-user <login> [--default] | --remove <login> | --clear`, `check-github <owner/repo> [--as <login>]`, `set-aws`, `aws [--region <r>] [--profile <name>] <aws args…>` or `status`, got `{}`",
            words[1..].join(" ")
        )),
        ["net", id, rest @ ..] if !id.starts_with('-') && !matches!(*id, "up" | "down") => {
            net_on(id, rest).ok_or_else(|| {
                format!(
                    "net: expected `<id> [--follow|--no-follow] [--json]`, `<id> block|allow <domain>` or `<id> rules`, got `{}`",
                    words[1..].join(" ")
                )
            })
        }
        ["net", ..] => Err(format!(
            "net: expected `<id>`, `<id> block|allow <domain>` or `<id> rules`, got `{}`",
            words[1..].join(" ")
        )),
        ["image", ..] => Err(format!(
            "image: expected `build`, optionally with `--browser` and `--toolchains <list>`, got `{}`",
            words[1..].join(" ")
        )),
        ["plan", "new"] => {
            Err("plan new: give the plan a name, e.g. `plan new fix-retry`".to_owned())
        }
        ["plan", "check"] => {
            Err("plan check: give the plan file, e.g. `plan check fix-retry.md`".to_owned())
        }
        ["plan", ..] => Err(format!(
            "plan: expected `new <name>` or `check <file>`, got `{}`",
            words[1..].join(" ")
        )),
        [other, ..] => Err(format!("unknown command `{other}`")),
    }
}

/// `net <id> …` after the id; `None` when it isn't one of them.
fn net_on(id: &str, rest: &[&str]) -> Option<Command> {
    let id = id.to_owned();
    match rest {
        ["block", domain] => Some(Command::NetChange {
            id,
            action: Action::Block,
            domain: (*domain).to_owned(),
        }),
        ["allow", domain] => Some(Command::NetChange {
            id,
            action: Action::Allow,
            domain: (*domain).to_owned(),
        }),
        ["rules"] => Some(Command::NetRules { id }),
        flags => {
            let (mut follow, mut json) = (None, false);
            for flag in flags {
                match *flag {
                    "--follow" | "-f" => follow = Some(true),
                    "--no-follow" => follow = Some(false),
                    "--json" => json = true,
                    _ => return None,
                }
            }
            Some(Command::NetWatch { id, follow, json })
        }
    }
}

/// The third argument, unchanged (a path need not be UTF-8).
fn third(args: Vec<OsString>) -> OsString {
    args.into_iter().nth(2).unwrap_or_default()
}

/// `auth set-github`'s flags, in any order, each once.
fn set_github(args: &[OsString]) -> Result<SetGithub, String> {
    const USAGE: &str =
        "auth set-github: expected `--app-id <n> --installation-id <n> --key <file.pem>`";
    let (mut app_id, mut installation_id, mut key) = (None, None, None);
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let slot = match flag.to_str() {
            Some("--app-id") => &mut app_id,
            Some("--installation-id") => &mut installation_id,
            Some("--key") => &mut key,
            _ => return Err(USAGE.to_owned()),
        };
        let value = it.next().ok_or(USAGE)?;
        if slot.replace(value.clone()).is_some() {
            return Err(USAGE.to_owned());
        }
    }
    match (app_id, installation_id, key) {
        (Some(app_id), Some(installation_id), Some(key)) => Ok(SetGithub {
            app_id: app_id.to_string_lossy().into_owned(),
            installation_id: installation_id.to_string_lossy().into_owned(),
            key: key.into(),
        }),
        _ => Err(USAGE.to_owned()),
    }
}

/// `image build`'s flags: `--browser`, and `--toolchains <list>` (or
/// `--toolchains=<list>`), a comma-separated list such as `go,rust`. Each
/// at most once, any order.
fn image_flags(flags: &[&str]) -> Result<crate::image::Variant, String> {
    const USAGE: &str = "image: expected `build`, optionally with `--browser` and `--toolchains <list>` (e.g. `--toolchains go,rust`)";
    let mut image = crate::image::Variant::BASE;
    let mut toolchains: Option<&str> = None;
    let mut rest = flags;
    while let Some((flag, tail)) = rest.split_first() {
        rest = tail;
        match *flag {
            "--browser" if !image.browser => image.browser = true,
            "--toolchains" if toolchains.is_none() => match rest.split_first() {
                Some((list, tail)) if !list.starts_with('-') => {
                    toolchains = Some(list);
                    rest = tail;
                }
                _ => return Err(format!("{USAGE}; `--toolchains` needs its list")),
            },
            f if f.starts_with("--toolchains=") && toolchains.is_none() => {
                toolchains = f.strip_prefix("--toolchains=");
            }
            _ => return Err(format!("{USAGE}, got `build {}`", flags.join(" "))),
        }
    }
    if let Some(list) = toolchains {
        let names: Vec<&str> = list.split(',').map(str::trim).collect();
        if names.iter().any(|n| n.is_empty()) {
            return Err(format!(
                "image build: `--toolchains {list}`: an empty name in the list"
            ));
        }
        image.toolchains =
            crate::image::Toolchains::of(&names).map_err(|e| format!("image build: {e}"))?;
    }
    Ok(image)
}

/// `auth aws [--region <r>] [--profile <name>] <aws args…>`, the flags in
/// either order before the aws arguments.
fn auth_aws(words: &[&str], mut args: Vec<OsString>) -> Result<Command, String> {
    const USAGE: &str = "auth aws: expected `[--region <r>] [--profile <name>] <aws args…>`";
    let (mut region, mut profile) = (None, None);
    let mut i = 0;
    loop {
        match words.get(i..) {
            Some(["--region", r, ..]) if region.is_none() && is_region(r) => {
                region = Some((*r).to_owned());
            }
            Some(["--profile", p, ..]) if profile.is_none() && is_profile(p) => {
                profile = Some((*p).to_owned());
            }
            Some([first, ..]) if !first.starts_with("--") => break,
            _ => return Err(USAGE.to_owned()),
        }
        i += 2;
    }
    Ok(Command::AuthAws {
        region: region.unwrap_or_else(|| "us-east-1".to_owned()),
        profile,
        args: args.split_off(i),
    })
}

/// `auth check-github <repo> [--as <login>] [-- <command> …]`; `rest` is
/// what follows the repo.
fn check_github(repo: &str, rest: &[&str], args: &[OsString]) -> Result<Command, String> {
    let (login, rest, skip) = match rest {
        ["--as", login, rest @ ..] if valid_login(login) => (Some((*login).to_owned()), rest, 6),
        ["--as", ..] => return Err("auth check-github: `--as` needs a GitHub login".to_owned()),
        _ => (None, rest, 4),
    };
    match rest {
        [] | ["--", _, ..] => Ok(Command::AuthCheckGithub(CheckGithub {
            repo: repo.to_owned(),
            login,
            command: args
                .get(skip..)
                .map(<[OsString]>::to_vec)
                .unwrap_or_default(),
        })),
        _ => Err("auth check-github: put the command after `--`".to_owned()),
    }
}

/// `auth set-github-user <login> [--default] | --remove <login> | --clear`.
fn set_github_user(rest: &[&str]) -> Result<UserChange, String> {
    match rest {
        ["--clear"] => Ok(UserChange::Clear),
        ["--remove", login] if valid_login(login) => Ok(UserChange::Remove((*login).to_owned())),
        [login, flags @ ..] if valid_login(login) && matches!(flags, [] | ["--default"]) => {
            Ok(UserChange::Add {
                login: (*login).to_owned(),
                default: !flags.is_empty(),
            })
        }
        _ => Err(format!(
            "auth set-github-user: expected `<login> [--default]`, `--remove <login>` or `--clear`, got `{}`",
            rest.join(" ")
        )),
    }
}
