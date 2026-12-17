//! The commands' I/O: config, Tailscale, TLS, then the listener.

use std::ffi::OsString;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::process::ExitCode;
use std::sync::Arc;

use crate::api::server_mode::Hooks;
use crate::auth::Token;
use crate::cli::{self, Command, PairOptions, PushCommand, SecretsCommand, ServeOptions};
use crate::config;
use crate::conn::{Connections, Limits};
use crate::error::{Error, Result};
use crate::features::{Features, Switcher};
use crate::push::devices::{self, DeviceStore};
use crate::router::Ctx;
use crate::service::Restart;
use crate::stores::Stores;
use crate::{pair, push, server, service, tailscale, tls};

/// Entry point behind [`crate::run`].
pub(crate) fn main(args: Vec<OsString>, server_mode: Option<Hooks>) -> ExitCode {
    let command = match cli::parse(args) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("beagle serve: {message}\nrun `beagle serve --help` for usage");
            return ExitCode::from(2);
        }
    };
    let result = match command {
        Command::Help => {
            print!("{}", cli::USAGE);
            Ok(())
        }
        Command::Serve(opts) => serve(&opts, server_mode),
        Command::Pair(opts) => pair_command(&opts),
        Command::Install => {
            approve_keychain();
            service::install().map(|done| println!("{done}"))
        }
        Command::Uninstall => service::uninstall().map(|done| println!("{done}")),
        Command::Status => status(),
        Command::Push(PushCommand::Setup {
            key,
            key_id,
            team_id,
        }) => push::cmd::setup(&key, &key_id, &team_id),
        Command::Push(PushCommand::Test { device }) => push::cmd::test(device.as_deref()),
        Command::Secrets(SecretsCommand::Sync { from }) => {
            crate::secrets::sync_command(from.as_deref())
        }
        Command::Secrets(SecretsCommand::Status) => crate::secrets::status_command(),
        Command::Secrets(SecretsCommand::Clear) => crate::secrets::clear_command(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beagle serve: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The config file's settings, warning when its permissions are loose.
fn load_config() -> Result<(std::path::PathBuf, config::Config)> {
    let path = config::path()?;
    if let Some(warning) = config::permission_warning(&path) {
        eprintln!("beagle serve: warning: {warning}");
    }
    let config = config::load(&path)?;
    Ok((path, config))
}

/// `beagle serve pair`: makes (or rotates) the token, saves what it
/// learned, and prints the QR code and the plain values.
fn pair_command(opts: &PairOptions) -> Result<()> {
    let (path, mut config) = load_config()?;
    let (token, new) = pair::token_for(&config, opts.rotate)?;
    let host = match opts.host.clone().or_else(|| config.host.clone()) {
        Some(host) => host,
        None => tailscale::dns_name()?,
    };
    let port = opts.port.unwrap_or_else(|| config.port());
    // A new port only takes effect once serve restarts, like a new token.
    let port_changed = port != config.port();
    let updated = config::Config {
        token: Some(token.as_str().to_owned()),
        // Rotation records when, so `beagle doctor` can flag an old token.
        token_created: if new {
            time::OffsetDateTime::now_utc().replace_nanosecond(0).ok()
        } else {
            config.token_created
        },
        host: Some(host.clone()),
        port: opts.port.or(config.port),
        ..config.clone()
    };
    if updated != config {
        config::save(&path, &updated)?;
        config = updated;
    }
    let url = pair::server_url(&host, port);
    println!("{}", pair::qr(&pair::pair_link(&url, &token))?);
    println!("Scan this with the beagle app, or enter:");
    println!("  server: {url}");
    println!("  token:  {}", token.as_str());
    if new {
        println!("\nNew token saved to {} (mode 0600).", path.display());
        // A new token logs every phone out, so none should get pushes.
        devices::clear(&push::devices_path()?)?;
    }
    if port_changed {
        println!("\nPort {port} saved to {}.", path.display());
    }
    match (new, port_changed) {
        (true, true) => restart_after_change(&path, "the new token and port"),
        (true, false) => restart_after_change(&path, "the new token"),
        (false, true) => restart_after_change(&path, "the new port"),
        (false, false) => {}
    }
    let (cert, key) = config.cert_paths(&config::cert_dir()?, &host);
    if !cert.is_file() || !key.is_file() {
        println!(
            "\nNo TLS certificate yet. Create it with:\n  tailscale cert --cert-file {} --key-file {} {host}",
            cert.display(),
            key.display()
        );
    }
    Ok(())
}

/// A running server read the old token and port at startup; restart the
/// background service so `what` ("the new token", …) takes effect — but
/// only when it reads the config that was just changed.
fn restart_after_change(changed: &std::path::Path, what: &str) {
    let manual = format!("Restart `beagle serve` if it is running, so it uses {what}.");
    if !cfg!(target_os = "macos") {
        println!("{manual}");
        return;
    }
    match service::restart_if_serves(changed) {
        Ok(Restart::Restarted) => {
            println!("Restarted the background service: it now uses {what}.");
        }
        Ok(Restart::NotLoaded) => println!("{manual}"),
        Ok(Restart::OtherConfig(reads)) => {
            println!("{}", other_config_note(changed, reads.as_deref(), what));
        }
        Err(e) => eprintln!("beagle serve: warning: could not restart the service: {e}"),
    }
}

/// Why the background service was left alone after rotating `changed`,
/// and what to restart instead.
fn other_config_note(
    changed: &std::path::Path,
    reads: Option<&std::path::Path>,
    what: &str,
) -> String {
    let reads = reads.map_or_else(|| "another config".to_owned(), |p| p.display().to_string());
    format!(
        "Left the background service ({label}) alone: it reads {reads}, not {changed}.\n\
         Restart the `beagle serve` that uses {changed} so it picks up {what}.",
        label = service::LABEL,
        changed = changed.display(),
    )
}

/// Before `beagle serve install` restarts the server: when a person runs it
/// at a terminal, lets the Keychain ask once for the push key, so the
/// server (which never asks) can read it ([`crate::secrets::approve`]).
fn approve_keychain() {
    use std::io::IsTerminal as _;
    if !cfg!(target_os = "macos") || !std::io::stdin().is_terminal() {
        return;
    }
    let quiet = crate::secrets::Keychain::non_interactive();
    if let Some(done) = crate::secrets::approve(&quiet, &crate::secrets::Keychain::default()) {
        println!("{done}");
    }
}

/// `beagle serve status`.
fn status() -> Result<()> {
    println!("{}", service::status()?.describe());
    let (_, config) = load_config()?;
    if let Some(host) = &config.host {
        println!("  url:   {}", pair::server_url(host, config.port()));
    } else {
        println!("  port:  {}", config.port());
    }
    println!(
        "  token: {}",
        if config.token.is_some() {
            "set"
        } else {
            "none — run `beagle serve pair`"
        }
    );
    let phones = DeviceStore::new(push::devices_path()?).load().map_or_else(
        |e| format!("unreadable ({e})"),
        |d| d.devices.len().to_string(),
    );
    println!("  phones registered for push: {phones}");
    println!("  push:  {}", push::status().unwrap_or_else(|why| why));
    Ok(())
}

/// `beagle serve [options]`: runs until killed.
fn serve(opts: &ServeOptions, server_mode: Option<Hooks>) -> Result<()> {
    let (path, config) = load_config()?;
    let token = config.token.as_deref().ok_or(Error::NoToken)?;
    let token = Token::parse(token).ok_or_else(|| Error::BadToken(path.clone()))?;
    let ip = match opts.addr.or(config.addr) {
        Some(ip) => ip,
        None => IpAddr::V4(tailscale::ipv4()?),
    };
    check_bind(ip, opts.any_addr, opts.no_tls)?;
    let port = opts.port.unwrap_or_else(|| config.port());
    let addr = SocketAddr::new(ip, port);
    let (tls, url) = if opts.no_tls {
        (None, format!("http://{addr}"))
    } else {
        let host = match &config.host {
            Some(host) => host.clone(),
            None => tailscale::dns_name()?,
        };
        let dir = config::cert_dir()?;
        let (default_cert, default_key) = config.cert_paths(&dir, &host);
        let cert = opts.cert.clone().unwrap_or(default_cert);
        let key = opts.key.clone().unwrap_or(default_key);
        if !cert.is_file() || !key.is_file() {
            return Err(Error::MissingCert {
                cert,
                key,
                dir,
                host,
            });
        }
        (
            Some(tls::server_config(&cert, &key)?),
            format!("https://{host}:{port}"),
        )
    };
    let listener = TcpListener::bind(addr).map_err(|source| Error::Bind { addr, source })?;
    let stores = Stores::resolve();
    eprintln!("beagle serve: listening on {url} (bound to {addr})");
    for line in stores.describe() {
        eprintln!("beagle serve:   {line}");
    }
    let devices = Arc::new(DeviceStore::new(push::devices_path()?));
    // Which Mac this is, for /v1/version and every push; none on failure.
    let machine = crate::machine::startup();
    // Push starts held. Its key loads in the background once serving has
    // started, read without a Keychain dialog: a prompt nobody can see must
    // never hang the phone. A missing or unapproved key leaves push off
    // with a log line saying what to do; it never stops serving.
    let sender: push::SharedSender = Arc::new(std::sync::Mutex::new(Box::new(push::HeldSender)));
    let alert = server_mode.map(|hooks| push::server_mode::Alert::system(hooks.read));
    // features.toml, read per request and per push tick (re-parsed only
    // when it changes), so a switch on the Mac needs no restart.
    let features = Arc::new(Features::system());
    push::spawn(
        Arc::clone(&devices),
        Arc::clone(&sender),
        alert.transpose()?,
        Arc::clone(&features),
    )?;
    let limits = Limits::default();
    let conns = Connections::new(limits.max);
    let mut ctx = Ctx::new(token, stores)
        .with_devices(Arc::clone(&devices))
        .with_push(Arc::clone(&sender))
        .with_connections(conns.clone())
        .with_features(features);
    if let Some(machine) = &machine {
        ctx = ctx.with_machine(Arc::clone(machine));
    }
    match Switcher::system() {
        Ok(switcher) => ctx = ctx.with_switcher(switcher),
        Err(e) => eprintln!("beagle serve:   features: can't switch from the phone ({e})"),
    }
    if let Some(hooks) = server_mode {
        ctx = ctx
            .with_server_mode(hooks.read)
            .with_server_mode_extend(hooks.extend);
    }
    load_push("push", &config, &devices, &sender, machine.as_ref());
    // The saved secrets command runs in the background too, and push
    // reloads once the sync lands. A failed sync keeps the Keychain's
    // values; it never stops serving.
    if let Some(secrets) = &config.secrets {
        let (config, devices, sender) = (config.clone(), Arc::clone(&devices), Arc::clone(&sender));
        let machine = machine.clone();
        let spawned = crate::secrets::spawn_startup_sync(
            secrets.command.clone(),
            crate::secrets::Keychain::default(),
            move |result| {
                if result.is_ok() {
                    load_push("push reload", &config, &devices, &sender, machine.as_ref());
                }
            },
        );
        if let Err(e) = spawned {
            eprintln!("beagle serve:   secrets: could not start the sync: {e}");
        }
    }
    // After a `brew upgrade` the old binary stops getting connections
    // (see `upgrade`): exit then, and launchd starts the new one.
    crate::upgrade::spawn_watch();
    server::serve(&listener, &Arc::new(ctx), tls.as_ref(), &conns, limits);
    Ok(())
}

/// Loads the push key on its own thread, without a Keychain dialog
/// ([`push::startup::spawn`]), naming `machine` in every payload; returns
/// at once.
fn load_push(
    what: &'static str,
    config: &config::Config,
    devices: &Arc<DeviceStore>,
    sender: &push::SharedSender,
    machine: Option<&Arc<crate::machine::Machine>>,
) {
    let spawned = push::startup::spawn(
        what,
        config.clone(),
        crate::secrets::Keychain::non_interactive(),
        Arc::clone(devices),
        Arc::clone(sender),
        machine.cloned(),
    );
    if let Err(e) = spawned {
        eprintln!("beagle serve:   {what}: off: could not start loading the key: {e}");
    }
}

/// Refuses the two dangerous binds: every interface without `--any-addr`,
/// and plain HTTP anywhere but loopback.
///
/// # Errors
/// [`Error::Refused`] saying which flag would allow it, or why not.
pub(crate) fn check_bind(ip: IpAddr, any_addr: bool, no_tls: bool) -> Result<()> {
    if ip.is_unspecified() && !any_addr {
        return Err(Error::Refused(format!(
            "{ip} listens on every interface, not just Tailscale: pass --any-addr if you mean it"
        )));
    }
    if no_tls && !ip.is_loopback() {
        return Err(Error::Refused(format!(
            "--no-tls would send the token in clear text: only allowed on loopback (127.0.0.1 or ::1), not {ip}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(raw: &str) -> IpAddr {
        raw.parse()
            .unwrap_or(IpAddr::V4(std::net::Ipv4Addr::BROADCAST))
    }

    #[test]
    fn every_interface_needs_the_flag() {
        assert!(check_bind(ip("0.0.0.0"), false, false).is_err());
        assert!(check_bind(ip("::"), false, false).is_err());
        assert!(check_bind(ip("0.0.0.0"), true, false).is_ok());
        assert!(check_bind(ip("100.64.0.1"), false, false).is_ok());
    }

    #[test]
    fn plain_http_only_on_loopback() {
        assert!(check_bind(ip("127.0.0.1"), false, true).is_ok());
        assert!(check_bind(ip("::1"), false, true).is_ok());
        assert!(check_bind(ip("100.64.0.1"), false, true).is_err());
        assert!(check_bind(ip("0.0.0.0"), true, true).is_err());
    }

    #[test]
    fn a_skipped_restart_names_both_configs() {
        let note = other_config_note(
            std::path::Path::new("/tmp/other/beagle/serve.toml"),
            Some(std::path::Path::new("/home/me/.config/beagle/serve.toml")),
            "the new port",
        );
        assert!(note.contains("Left the background service (com.beagle.serve) alone"));
        assert!(note.contains("it reads /home/me/.config/beagle/serve.toml"));
        assert!(note.contains("Restart the `beagle serve` that uses /tmp/other/beagle/serve.toml"));
        assert!(note.ends_with("so it picks up the new port."));
        assert!(
            other_config_note(std::path::Path::new("/x"), None, "the new token")
                .contains("another config")
        );
    }
}
