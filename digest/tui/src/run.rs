//! The entry point behind [`crate::run`]: `beagle digest` opens the TUI; the
//! subcommands give jobs a typed way to write and read digests.

use std::ffi::OsString;
use std::io::Read as _;
use std::process::ExitCode;

use crate::cli::{self, Command, USAGE};
use crate::model::{Day, Name, SectionHeader};
use crate::store::{self, Store};
use crate::{config, today, ui, Error};

pub(crate) fn main(args: Vec<OsString>) -> ExitCode {
    let args = match cli::parse_os(args) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("beagle digest: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beagle digest: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `date` parsed, or today when `None`.
fn date_or_today(date: Option<&str>) -> Result<Day, Error> {
    date.map_or_else(|| Ok(today::today()), Day::parse)
}

/// The body from `--body`: a file, or stdin for `-`.
fn read_body(source: Option<&str>) -> Result<Option<String>, Error> {
    match source {
        None => Ok(None),
        Some("-") => {
            let mut body = String::new();
            std::io::stdin()
                .read_to_string(&mut body)
                .map_err(|e| Error::io("<stdin>", e))?;
            Ok(Some(body))
        }
        Some(path) => std::fs::read_to_string(path)
            .map(Some)
            .map_err(|e| Error::io(path, e)),
    }
}

fn run(args: cli::Args) -> Result<(), Error> {
    let command = args.command;
    match command {
        Command::Help => {
            print!("{USAGE}");
            return Ok(());
        }
        Command::Guide => {
            print!("{}", crate::AGENT_GUIDE);
            return Ok(());
        }
        Command::Version => {
            println!("beagle digest {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }

    let store = Store::new(config::root_for(args.root.as_deref())?);
    match command {
        Command::Tui => {
            let app = ui::App::new(store);
            let mut terminal = ratatui::init();
            let result = app.run(&mut terminal);
            ratatui::restore();
            result
        }
        Command::New {
            collection,
            date,
            title,
            body,
        } => {
            let collection = Name::collection(&collection)?;
            let date = date_or_today(date.as_deref())?;
            let body = read_body(body.as_deref())?;
            let dir = store.upsert_doc(
                &collection,
                date,
                Some(title.as_str()),
                body.as_deref(),
                &today::now_rfc3339(),
            )?;
            println!("{}", dir.display());
            Ok(())
        }
        Command::Section {
            collection,
            id,
            title,
            tag,
            link,
            date,
            body,
        } => {
            let collection = Name::collection(&collection)?;
            let id = Name::section(&id)?;
            let date = date_or_today(date.as_deref())?;
            let title = title.ok_or(Error::Tool {
                tool: "section",
                message: "--title is required".to_owned(),
            })?;
            let body = read_body(body.as_deref())?;
            let header = SectionHeader { title, tag, link };
            let path = store.upsert_section(
                &collection,
                date,
                &id,
                &header,
                body.as_deref(),
                &today::now_rfc3339(),
            )?;
            println!("{}", path.display());
            Ok(())
        }
        Command::Show { collection, date } => {
            let collection = Name::collection(&collection)?;
            let date = match date {
                Some(d) => Day::parse(&d)?,
                None => store.latest(&collection)?,
            };
            print!(
                "{}",
                store::export_markdown(&store.load(&collection, date)?)
            );
            Ok(())
        }
        Command::List { collection, json } => list(&store, collection.as_deref(), json),
        Command::Path { collection, date } => {
            let path = match (collection, date) {
                (None, _) => store.root().to_path_buf(),
                (Some(c), None) => store.collection_dir(&Name::collection(&c)?),
                (Some(c), Some(d)) => store.doc_dir(&Name::collection(&c)?, Day::parse(&d)?),
            };
            println!("{}", path.display());
            Ok(())
        }
        Command::Help | Command::Guide | Command::Version => Ok(()),
    }
}

fn list(store: &Store, collection: Option<&str>, json: bool) -> Result<(), Error> {
    let Some(collection) = collection else {
        let rows = store.list_collections();
        if json {
            println!("{}", serde_json::to_string_pretty(&rows)?);
        } else if rows.is_empty() {
            println!("no collections in {}", store.root().display());
        } else {
            for r in rows {
                let latest = r.latest.unwrap_or_default();
                println!("{:<24} {:>3} digests  latest {latest}", r.name, r.digests);
            }
        }
        return Ok(());
    };
    let rows = store.list_docs(&Name::collection(collection)?)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else if rows.is_empty() {
        println!("no digests in {collection}");
    } else {
        for r in rows {
            let title = r.title.unwrap_or_default();
            println!("{}  {:>2} sections  {title}", r.date, r.sections);
        }
    }
    Ok(())
}
