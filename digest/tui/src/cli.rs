//! Argument parsing — pure: no filesystem, no environment.

/// Usage text for `beagle digest --help` and parse errors.
pub const USAGE: &str = "\
beagle digest — daily digests any agent job writes into

A collection (one per job, e.g. acme) holds one digest per day: a titled
overview, then sections (title, optional tag and link, markdown body).

USAGE
  beagle digest                        open the TUI (collections → days → digest)
  beagle digest new <COLLECTION> --title TEXT [--date D] [--body FILE|-]
                                       create the day's digest (default: today),
                                       or retitle it / replace its overview
  beagle digest section <COLLECTION> <ID> --title TEXT [--tag TAG] [--link URL]
                 [--date D] [--body FILE|-]
                                       write a section's header (and its body when
                                       given; else the body is kept)
  beagle digest show <COLLECTION> [DATE]
                                       print a whole digest as markdown (default: newest)
  beagle digest list [COLLECTION] [--json]
                                       list collections, or one collection's digests
  beagle digest path [COLLECTION] [DATE]
                                       print the store root, a collection's or a digest's dir
  beagle digest guide                  print the agent guide (how everything works)
  beagle digest version

COLLECTION and ID are lowercase names (a-z 0-9 - _ .), e.g. acme, 01-globex.
D and DATE are YYYY-MM-DD. --body - reads the body from stdin.

GLOBAL
  --root DIR    store root (else $BEAGLE_DIGEST_ROOT, config `root` in
                ~/.config/beagle/digest.toml, or ~/.local/share/beagle/digest)
";

/// A parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// `--root`, if given.
    pub root: Option<String>,
    /// What to do.
    pub command: Command,
}

/// The subcommands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Open the TUI.
    Tui,
    /// Create or update a day's digest.
    New {
        /// The collection.
        collection: String,
        /// The day (default today).
        date: Option<String>,
        /// The day's headline (required).
        title: String,
        /// Where to read the overview body (`-` = stdin).
        body: Option<String>,
    },
    /// Write a section.
    Section {
        /// The collection.
        collection: String,
        /// The section id.
        id: String,
        /// The section title.
        title: Option<String>,
        /// A stage or status label.
        tag: Option<String>,
        /// A URL for `o`.
        link: Option<String>,
        /// The day (default today).
        date: Option<String>,
        /// Where to read the body (`-` = stdin).
        body: Option<String>,
    },
    /// Print a digest as markdown.
    Show {
        /// The collection.
        collection: String,
        /// The day (default newest).
        date: Option<String>,
    },
    /// List collections, or one collection's digests.
    List {
        /// The collection, if any.
        collection: Option<String>,
        /// Emit JSON.
        json: bool,
    },
    /// Print a directory.
    Path {
        /// The collection, if any.
        collection: Option<String>,
        /// The day, if any.
        date: Option<String>,
    },
    /// Print the agent guide.
    Guide,
    /// Print help.
    Help,
    /// Print the version.
    Version,
}

/// Parses OS arguments (without the program or tool name).
///
/// # Errors
/// A message for a non-UTF-8 argument, else as [`parse`].
pub fn parse_os(args: Vec<std::ffi::OsString>) -> Result<Args, String> {
    let args = args
        .into_iter()
        .map(|a| {
            a.into_string()
                .map_err(|a| format!("argument `{}` is not valid UTF-8", a.to_string_lossy()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    parse(args)
}

/// Parses `args` (without the program name).
///
/// # Errors
/// A human-readable message for unknown flags, missing values, or
/// unexpected positionals.
pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut root = None;
    let mut json = false;
    let mut flags: Vec<(String, String)> = Vec::new();
    let mut positional: Vec<String> = Vec::new();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => positional.insert(0, "help".to_owned()),
            "-V" | "--version" => positional.insert(0, "version".to_owned()),
            "--json" => json = true,
            "--root" => root = Some(it.next().ok_or("--root needs a value")?),
            flag if flag.starts_with("--root=") => {
                root = Some(flag["--root=".len()..].to_owned());
            }
            flag if flag.starts_with("--") => {
                let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
                flags.push((arg, value));
            }
            _ => positional.push(arg),
        }
    }

    let mut pos = positional.into_iter();
    let sub = pos.next();
    let mut take = |name: &str| -> Option<String> {
        let i = flags.iter().position(|(f, _)| f == name)?;
        Some(flags.remove(i).1)
    };
    let mut json_used = false;
    let command = match sub.as_deref() {
        None => Command::Tui,
        Some("help") => Command::Help,
        Some("guide") => Command::Guide,
        Some("version") => Command::Version,
        Some("new") => Command::New {
            collection: pos
                .next()
                .ok_or("new needs a collection, e.g. `beagle digest new acme --title ...`")?,
            title: take("--title").ok_or(
                "new needs --title: every digest has a clear title, e.g. `--title \"Pipeline review\"`",
            )?,
            date: take("--date"),
            body: take("--body"),
        },
        Some("section") => {
            let collection = pos.next().ok_or(
                "section needs a collection and an id, e.g. `beagle digest section acme globex --title ...`",
            )?;
            let id = pos
                .next()
                .ok_or("section needs an id, e.g. `beagle digest section acme globex --title ...`")?;
            Command::Section {
                collection,
                id,
                title: take("--title"),
                tag: take("--tag"),
                link: take("--link"),
                date: take("--date"),
                body: take("--body"),
            }
        }
        Some("show") => Command::Show {
            collection: pos
                .next()
                .ok_or("show needs a collection, e.g. `beagle digest show acme`")?,
            date: pos.next(),
        },
        Some("list") => {
            json_used = true;
            Command::List {
                collection: pos.next(),
                json,
            }
        }
        Some("path") => Command::Path {
            collection: pos.next(),
            date: pos.next(),
        },
        Some(other) => return Err(format!("unknown command `{other}`")),
    };
    if let Some(extra) = pos.next() {
        return Err(format!("unexpected argument `{extra}`"));
    }
    if let Some((flag, _)) = flags.first() {
        return Err(format!("unknown or misplaced flag `{flag}`"));
    }
    if json && !json_used {
        return Err("unknown or misplaced flag `--json`".to_owned());
    }
    Ok(Args { root, command })
}

#[cfg(test)]
#[path = "tests/cli.rs"]
mod tests;
