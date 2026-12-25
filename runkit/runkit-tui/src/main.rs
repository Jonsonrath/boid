//! `runkit`: terminal UI for runit services on Void Linux.

mod app;
mod cli;
mod hangup;
mod privileged;
mod ui;
mod xbps;

use std::fs::OpenOptions;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, KeyEventKind};
use runkit_core::exec::ScriptKind;
use runkit_core::{CommandRunner, Config, EscKind, Event, Paths, RealRunner, read_bounded, spawn};
use signal_hook::consts::{SIGHUP, SIGTERM};
use signal_hook::flag;

use crate::app::{App, Level};
use crate::cli::Command;

const HELP: &str = "\
runkit: manage runit services from the terminal

Usage: runkit [OPTIONS] [COMMAND]

Commands (without one the terminal UI starts):
  list [--json]       print every service and its state
  doctor [--json]     print services with problems, or running a program that an upgrade
                      replaced; exit status 1 if there are any
  boot                draw when each service started after boot
  new NAME [--no-log] COMMAND [ARG...]
                      create a user service that runs COMMAND, in your service directory

Options:
  --root PATH         use PATH as the filesystem root (testing); disables privileged actions
  --config PATH       read this config file instead of ~/.config/runkit/config.toml
  --escalate TOOL     privilege escalator: sudo, doas or pkexec
  --void-packages P   void-packages checkout for the xbps-src screen (or RUNKIT_VOID_PACKAGES)
  -h, --help          show this help
  -V, --version       show the version

runkit refuses to run as root: it asks for privileges only for the steps you confirm.
Press ? inside the program for the key map.
";

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    root: Option<PathBuf>,
    config: Option<PathBuf>,
    escalate: Option<EscKind>,
    void_packages: Option<PathBuf>,
    command: Option<Command>,
}

#[derive(Debug, PartialEq, Eq)]
enum Cli {
    Run(Args),
    Help,
    Version,
}

/// Hand-parsed flags: `--flag VALUE` or `--flag=VALUE`.
fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut out = Args::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg, None),
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(Cli::Help),
            "-V" | "--version" => return Ok(Cli::Version),
            "--root" | "--config" | "--escalate" | "--void-packages" => {
                let v = inline
                    .or_else(|| it.next())
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--root" if v.starts_with('/') => out.root = Some(v.into()),
                    "--root" => return Err("--root must be an absolute path".into()),
                    "--config" => out.config = Some(v.into()),
                    "--void-packages" if v.starts_with('/') => out.void_packages = Some(v.into()),
                    "--void-packages" => {
                        return Err("--void-packages must be an absolute path".into());
                    }
                    _ => {
                        out.escalate = Some(EscKind::parse(&v).ok_or_else(|| {
                            format!("unknown escalator {v:?} (sudo, doas, pkexec)")
                        })?);
                    }
                }
            }
            "list" if out.command.is_none() => out.command = Some(Command::List { json: false }),
            "doctor" if out.command.is_none() => {
                out.command = Some(Command::Doctor { json: false });
            }
            "boot" if out.command.is_none() => out.command = Some(Command::Boot),
            "new" if out.command.is_none() => {
                let name = it.next().ok_or("new needs a name and a command")?;
                let mut command: Vec<String> = it.by_ref().collect();
                let log = command.first().is_none_or(|a| a != "--no-log");
                if !log {
                    command.remove(0);
                }
                if command.first().is_some_and(|a| a == "--") {
                    command.remove(0);
                }
                if command.is_empty() {
                    return Err("new needs a command to run".into());
                }
                out.command = Some(Command::New { name, command, log });
            }
            "--json" => match &mut out.command {
                Some(Command::List { json } | Command::Doctor { json }) => *json = true,
                _ => return Err("--json goes after list or doctor".into()),
            },
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(Cli::Run(out))
}

fn main() -> Result<()> {
    match parse_args(std::env::args().skip(1)) {
        Ok(Cli::Help) => print!("{HELP}"),
        Ok(Cli::Version) => println!("runkit {}", env!("CARGO_PKG_VERSION")),
        Ok(Cli::Run(args)) => return run(args),
        Err(e) => {
            eprintln!("runkit: {e}\nTry 'runkit --help'.");
            std::process::exit(2);
        }
    }
    Ok(())
}

/// The process owner of `/proc/self` is the effective uid on Linux.
fn is_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

fn load_config(args: &Args, paths: &Paths) -> Result<Config> {
    let mut cfg = match &args.config {
        Some(p) => {
            let bytes = read_bounded(p, runkit_core::paths::CONFIG_MAX)
                .with_context(|| format!("cannot read {}", p.display()))?;
            Config::parse(
                &String::from_utf8(bytes).context("config is not UTF-8")?,
                &paths.home,
            )?
        }
        None => Config::load(paths)?,
    };
    cfg.apply_env(std::env::var("RUNKIT_ESCALATE").ok().as_deref())?;
    if args.escalate.is_some() {
        cfg.escalate = args.escalate;
    }
    Ok(cfg)
}

/// Logs to `<state>/runkit.log`; without a log file nothing is logged (the screen is the UI).
fn init_logging(paths: &Paths) {
    let file = std::fs::create_dir_all(&paths.state_dir).and_then(|()| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(paths.tracing_log())
    });
    if let Ok(file) = file {
        let filter = tracing_subscriber::EnvFilter::try_from_env("RUNKIT_LOG")
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
        let _ = tracing_subscriber::fmt()
            .with_writer(Mutex::new(file))
            .with_ansi(false)
            .with_env_filter(filter)
            .try_init();
    }
}

fn run(args: Args) -> Result<()> {
    if is_root() && args.root.is_none() {
        bail!(
            "refusing to run as root: start runkit as your user; it escalates only for confirmed steps"
        );
    }
    let paths = Paths::new(args.root.as_deref().unwrap_or(std::path::Path::new("/")));
    let cfg = load_config(&args, &paths)?;
    if let Some(cmd) = args.command {
        std::process::exit(cli::run(cmd, cfg, &paths)?);
    }
    init_logging(&paths);
    tracing::info!(root = %paths.root.display(), "starting");

    let runner: Arc<dyn CommandRunner> = Arc::new(RealRunner);
    let engine = spawn(cfg.clone(), paths.clone(), Arc::clone(&runner));
    let mut app = App::new(engine.tx.clone(), paths, cfg);
    app.esc_override = args.escalate.or_else(|| {
        std::env::var("RUNKIT_ESCALATE")
            .ok()
            .and_then(|v| EscKind::parse(&v))
    });
    app.config_override = args.config.is_some();
    app.xbps.editor = std::env::var("EDITOR")
        .ok()
        .filter(|e| !e.trim().is_empty());
    let vp = std::env::var_os("RUNKIT_VOID_PACKAGES").filter(|v| !v.is_empty());
    if let Some(p) = args.void_packages.or_else(|| vp.map(PathBuf::from)) {
        app.xbps.path = std::path::absolute(&p).unwrap_or(p);
    }
    app.no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    // SIGTERM and SIGHUP end the loop like `q`, so the terminal is restored and the worker stopped.
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [SIGTERM, SIGHUP] {
        flag::register(sig, Arc::clone(&stop)).context("cannot install signal handlers")?;
    }
    hangup::watch(Arc::clone(&stop)).context("cannot watch the terminal")?;

    // `init` installs a panic hook that restores the terminal before the message is printed.
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, &mut app, &engine.rx, runner.as_ref(), &stop);
    // Before anything writes to it again: the loop can end before the watcher has seen it.
    hangup::detach_if_hung_up();
    ratatui::restore();
    App::shutdown(engine);
    result
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    rx: &Receiver<Event>,
    runner: &dyn CommandRunner,
    stop: &AtomicBool,
) -> Result<()> {
    while !app.quit {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        app.tick();
        terminal.draw(|f| ui::draw(f, app))?;
        if event::poll(Duration::from_millis(100))?
            && let event::Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            app.handle_key(key);
        }
        while let Ok(ev) = rx.try_recv() {
            app.on_event(ev);
        }
        if let Some(plan) = app.take_script_job() {
            run_job(terminal, app, &plan, runner)?;
        }
        if let Some(job) = app.xbps.take_edit() {
            let editor = app.xbps.editor.clone().unwrap_or_default();
            let r = privileged::run_editor(terminal, &editor, job.path());
            app.xbps.edit_done(job, r);
            app.drain_xbps_notice();
        }
    }
    Ok(())
}

fn run_job(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    plan: &runkit_core::Plan,
    runner: &dyn CommandRunner,
) -> Result<()> {
    let Some(esc) = app.escalator().cloned() else {
        app.snapshots.action = None;
        app.set_status(Level::Error, "no privilege escalator is available");
        return Ok(());
    };
    let snapshot_action = app.snapshots.action.take();
    let kind = match (&snapshot_action, plan.request.is_empty()) {
        (Some(_), _) => ScriptKind::Snapshots,
        // A plan without operations is the status snapshot (see `privileged::request_status`).
        (None, true) => ScriptKind::Status,
        (None, false) => ScriptKind::Batch,
    };
    let report = privileged::run_script(terminal, plan, &esc, &app.paths, runner, kind)?;
    if let Some(action) = snapshot_action {
        ui::snapshots::done(app, action, &report);
        return Ok(());
    }
    let (summary, ok) = privileged::summarize(&report);
    app.script_done(plan, &summary, ok, report.overlay);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(a: &[&str]) -> Result<Cli, String> {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn flags() {
        assert_eq!(parse(&["--help"]), Ok(Cli::Help));
        assert_eq!(parse(&["-V"]), Ok(Cli::Version));
        assert_eq!(parse(&[]), Ok(Cli::Run(Args::default())));
        let Ok(Cli::Run(a)) =
            parse(&["--root", "/tmp/x", "--escalate=doas", "--config", "/c.toml"])
        else {
            panic!("should parse")
        };
        assert_eq!(a.root, Some("/tmp/x".into()));
        assert_eq!(a.escalate, Some(EscKind::Doas));
        assert_eq!(a.config, Some("/c.toml".into()));
        let Ok(Cli::Run(a)) = parse(&["doctor", "--json"]) else {
            panic!("should parse")
        };
        assert_eq!(a.command, Some(Command::Doctor { json: true }));
        let Ok(Cli::Run(a)) = parse(&["new", "x", "--no-log", "--", "cmd", "--root=y", "--"])
        else {
            panic!("should parse")
        };
        let command = ["cmd", "--root=y", "--"].map(String::from).to_vec();
        let name = "x".into();
        assert_eq!(
            a.command,
            Some(Command::New {
                name,
                command,
                log: false
            })
        );
    }

    #[test]
    fn bad_flags_are_errors() {
        assert!(parse(&["--root"]).is_err());
        assert!(parse(&["--root", "rel"]).is_err());
        assert!(parse(&["--escalate", "su"]).is_err());
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--json"]).is_err());
        assert!(parse(&["list", "doctor"]).is_err());
        assert!(parse(&["new", "x", "--"]).is_err());
    }
}
