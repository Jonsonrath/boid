//! Running the engine's privileged script from the TUI (SECURITY.md §3).
//!
//! The escalator prompts on the terminal, so the UI leaves the alternate screen and raw mode for
//! the duration, SIGINT, SIGTSTP and SIGQUIT are caught (Ctrl-C at a password prompt signals the
//! whole foreground process group, runkit included), the suspend character (Ctrl-Z) is switched off
//! on the terminal so the escalator cannot be stopped behind the prompt, and everything is
//! restored afterwards.

use std::cell::Cell;
use std::io::{self, BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use std::os::fd::OwnedFd;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event;
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use runkit_core::exec::{RunContext, ScriptKind};
use runkit_core::ops::status_script;
use runkit_core::{CommandRunner, Escalator, Outcome, Paths, Plan, ScriptReport, run_privileged};
use rustix::fs::{Mode, OFlags};
use rustix::termios::{OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcsetattr};
use signal_hook::SigId;
use signal_hook::consts::{SIGINT, SIGQUIT, SIGTSTP};
use signal_hook::flag;
use signal_hook::low_level::unregister;

use crate::app::{App, Confirm, Level};

/// Catches SIGINT, SIGTSTP and SIGQUIT while alive, so none kills or stops runkit. The default
/// dispositions come back on drop.
pub struct SignalGuard {
    hit: Arc<AtomicBool>,
    ids: Vec<SigId>,
}

impl SignalGuard {
    pub fn new() -> io::Result<SignalGuard> {
        let hit = Arc::new(AtomicBool::new(false));
        let mut ids = Vec::new();
        for sig in [SIGINT, SIGTSTP, SIGQUIT] {
            ids.push(flag::register(sig, Arc::clone(&hit))?);
        }
        Ok(SignalGuard { hit, ids })
    }

    /// Whether a signal arrived while the guard was alive.
    pub fn hit(&self) -> bool {
        self.hit.load(Ordering::Relaxed)
    }
}

impl Drop for SignalGuard {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            unregister(id);
        }
    }
}

/// Switches the suspend character off on the controlling terminal while alive. Catching SIGTSTP
/// in runkit is not enough: the escalator is a child with default dispositions, so Ctrl-Z at its
/// password prompt would stop it and leave the user stuck. With no suspend character the key
/// sends no signal at all. The saved settings come back on drop.
pub struct TtyGuard {
    fd: OwnedFd,
    saved: Termios,
}

impl TtyGuard {
    pub fn new() -> io::Result<TtyGuard> {
        let fd = rustix::fs::open(
            "/dev/tty",
            OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        TtyGuard::on(fd)
    }

    fn on(fd: OwnedFd) -> io::Result<TtyGuard> {
        let saved = tcgetattr(&fd)?;
        let mut t = saved.clone();
        // 0 is _POSIX_VDISABLE on Linux.
        t.special_codes[SpecialCodeIndex::VSUSP] = 0;
        tcsetattr(&fd, OptionalActions::Now, &t)?;
        Ok(TtyGuard { fd, saved })
    }
}

impl Drop for TtyGuard {
    fn drop(&mut self) {
        if let Err(e) = tcsetattr(&self.fd, OptionalActions::Now, &self.saved) {
            tracing::error!("cannot restore the terminal settings: {e}");
        }
    }
}

/// The terminal handed back to the shell. Dropping it takes the terminal again, except while
/// panicking: the panic hook (`ratatui::init`) already restored it and the message must stay
/// readable.
struct Suspended;

impl Suspended {
    fn new() -> io::Result<Suspended> {
        disable_raw_mode()?;
        execute!(io::stdout(), LeaveAlternateScreen)?;
        Ok(Suspended)
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        if let Err(e) =
            enable_raw_mode().and_then(|()| execute!(io::stdout(), EnterAlternateScreen))
        {
            tracing::error!("cannot restore the terminal: {e}");
        }
    }
}

/// The `U` key: opens the confirmation dialog for the read-only status
/// script, which fills in rows whose `supervise/` the user cannot read. One escalation, only when
/// asked for, never at startup. The plan has no operations, so confirming it queues just the
/// script; the dialog shows the script verbatim like any privileged step. Without an escalator
/// (including `--root`, where the core refuses to escalate anyway) nothing opens.
pub fn request_status(app: &mut App) {
    if app.escalator().is_none() {
        app.set_status(
            Level::Warn,
            "no privilege escalator available (off with --root): cannot read status as root",
        );
        return;
    }
    let Some(snap) = app.snapshot() else {
        app.set_status(Level::Warn, "services are not loaded yet");
        return;
    };
    let generation = snap.generation;
    // An empty nonce makes the core draw a fresh random one.
    let script = status_script(snap, &app.paths, "");
    if script.text.is_empty() {
        // The core returns no text when the `sv` path cannot be written into a script.
        app.set_status(
            Level::Warn,
            "status snapshot unavailable: the sv path is not usable",
        );
        return;
    }
    let plan = Plan {
        request: vec![],
        direct: vec![],
        script: Some(script),
        warnings: vec![
            "Read-only: reads the state of enabled system services as root and changes nothing. \
             Rows you cannot read show it for 30 seconds."
                .into(),
        ],
        needs_typed_confirm: None,
        generation,
        created_at: Instant::now(),
    };
    app.confirm = Some(Confirm {
        plan,
        typed: String::new(),
        scroll: 0,
        opened: Instant::now(),
        max_scroll: Cell::new(0),
    });
}

/// Runs the plan's script through `esc` with the terminal suspended, then restores the terminal
/// and clears queued input. The script text was shown and confirmed before this is called.
pub fn run_script(
    terminal: &mut DefaultTerminal,
    plan: &Plan,
    esc: &Escalator,
    paths: &Paths,
    runner: &dyn CommandRunner,
    kind: ScriptKind,
) -> io::Result<ScriptReport> {
    let Some(script) = &plan.script else {
        return Err(io::Error::other("the plan has no script"));
    };
    let report = {
        // Catch the signals before leaving the UI, and keep catching them until the last read.
        let signals = SignalGuard::new()?;
        let _suspended = Suspended::new()?;
        // After `Suspended`: leaving raw mode would otherwise undo the terminal settings.
        let tty = TtyGuard::new();
        if let Err(e) = &tty {
            println!("runkit: cannot switch Ctrl-Z off on the terminal ({e}): do not press it.");
        }
        let _tty = tty.ok();
        println!(
            "\nrunkit: running {} privileged step(s) through {}. Authenticate below if asked.\n\
             Ctrl-C, Ctrl-Z and Ctrl-\\ are ignored while this runs.\n",
            script.steps.len(),
            esc.kind.name()
        );
        let ctx = RunContext {
            paths,
            kind,
            ops: &plan.request,
        };
        let report = run_privileged(script, esc, runner, &ctx);
        if signals.hit() {
            println!("runkit: a Ctrl-C or Ctrl-\\ during the prompt was ignored.");
        }
        println!("{}", describe(&report));
        print!("\nPress Enter to return to runkit. ");
        io::stdout().flush()?;
        let _ = io::stdin().lock().read_line(&mut String::new());
        report
    };
    // Keystrokes typed during the prompt must not reach the UI as commands.
    while event::poll(std::time::Duration::ZERO)? {
        event::read()?;
    }
    terminal.clear()?;
    Ok(report)
}

/// Opens `path` in `editor` (a command line split on whitespace, no shell) with the terminal
/// suspended. `Ok(false)`: the editor exited with an error.
pub fn run_editor(
    terminal: &mut DefaultTerminal,
    editor: &str,
    path: &std::path::Path,
) -> io::Result<bool> {
    let mut words = editor.split_whitespace();
    let Some(prog) = words.next() else {
        return Err(io::Error::other("$EDITOR is empty"));
    };
    let status = {
        let _suspended = Suspended::new()?;
        let _tty = TtyGuard::new().ok();
        std::process::Command::new(prog)
            .args(words)
            .arg(path)
            .status()
    };
    while event::poll(std::time::Duration::ZERO)? {
        event::read()?;
    }
    terminal.clear()?;
    Ok(status?.success())
}

/// One-line outcome for the status line, and whether it counts as success.
pub fn summarize(r: &ScriptReport) -> (String, bool) {
    let warn = if r.warnings.is_empty() {
        String::new()
    } else {
        format!(", {} warning(s)", r.warnings.len())
    };
    match r.outcome {
        Outcome::Success => (
            format!("privileged steps finished: {} ok{warn}", r.steps_ok.len()),
            true,
        ),
        Outcome::Failed { step, rc } => (
            format!(
                "privileged step {step} failed (exit {rc}); {} ok{warn}",
                r.steps_ok.len()
            ),
            false,
        ),
        Outcome::NotRun => {
            // sudo warns about an unknown host name before it says why it failed
            let why = r
                .stderr
                .lines()
                .find(|l| !l.starts_with("sudo: unable to resolve host"))
                .unwrap_or("authentication failed or cancelled");
            (format!("nothing was run: {why}"), false)
        }
        Outcome::Unknown => ("outcome unknown: check the service states".into(), false),
    }
}

/// Multi-line report printed on the plain terminal. Text is already display-safe (core).
fn describe(r: &ScriptReport) -> String {
    let mut out = summarize(r).0;
    for (step, w) in &r.warnings {
        out.push_str(&format!("\n  warning, step {step}: {w}"));
    }
    if !r.skipped.is_empty() {
        out.push_str(&format!("\n  skipped steps: {:?}", r.skipped));
    }
    for (label, text) in [("stderr", &r.stderr), ("output", &r.stdout)] {
        if !text.trim().is_empty() {
            out.push_str(&format!("\n--- {label} ---\n{}", text.trim_end()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use runkit_core::{EscKind, Event, is_valid_nonce};
    use signal_hook::low_level::raise;

    use super::*;
    use crate::app::testutil::{app, snapshot};

    fn report(outcome: Outcome) -> ScriptReport {
        ScriptReport {
            outcome,
            steps_ok: vec![1],
            warnings: vec![],
            skipped: vec![],
            exit: None,
            stdout: String::new(),
            stderr: "sudo: a password is required\nmore".into(),
            overlay: None,
            duration: Duration::ZERO,
        }
    }

    #[test]
    fn summaries_name_the_outcome() {
        assert!(summarize(&report(Outcome::Success)).1);
        let (s, ok) = summarize(&report(Outcome::Failed { step: 2, rc: 1 }));
        assert!(!ok && s.contains("step 2"));
        let (s, ok) = summarize(&report(Outcome::NotRun));
        assert!(!ok && s.contains("a password is required") && !s.contains("more"));
        let mut warned = report(Outcome::NotRun);
        warned.stderr =
            "sudo: unable to resolve host box: Name or service not known\nsudo: a password is required"
                .into();
        assert!(summarize(&warned).0.ends_with("a password is required"));
        assert!(describe(&report(Outcome::NotRun)).contains("--- stderr ---"));
    }

    #[test]
    fn u_without_an_escalator_opens_nothing() {
        // The test snapshot has no escalator, as under `--root`.
        let (mut app, rx) = app();
        app.handle_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::NONE));
        assert!(app.confirm.is_none());
        assert_eq!(app.status.as_ref().unwrap().level, Level::Warn);
        assert!(app.take_script_job().is_none());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn u_with_an_unusable_sv_path_opens_nothing() {
        let (mut app, rx) = app();
        let mut snap = snapshot();
        snap.escalator = Some(Escalator {
            kind: EscKind::Sudo,
            path: "/usr/bin/sudo".into(),
        });
        app.on_event(Event::Snapshot(Arc::new(snap)));
        // A root with a space cannot be written bare into a script: the core returns no text.
        app.paths = Paths::with_env(
            std::path::Path::new("/tmp/a b"),
            Some("/home/user"),
            None,
            None,
        );
        let _ = rx.try_iter().count();
        app.handle_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::NONE));
        assert!(app.confirm.is_none());
        let status = app.status.as_ref().unwrap();
        assert_eq!(status.level, Level::Warn);
        assert!(status.text.contains("sv path"));
        assert!(app.take_script_job().is_none() && rx.try_recv().is_err());
    }

    #[test]
    fn u_asks_first_and_queues_only_the_status_script() {
        let (mut app, rx) = app();
        let mut snap = snapshot();
        snap.escalator = Some(Escalator {
            kind: EscKind::Sudo,
            path: "/usr/bin/sudo".into(),
        });
        app.on_event(Event::Snapshot(Arc::new(snap)));
        let _ = rx.try_iter().count();
        app.handle_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::NONE));
        let c = app.confirm.as_ref().expect("the confirmation dialog opens");
        assert!(c.plan.request.is_empty() && c.plan.direct.is_empty());
        let script = c.plan.script.as_ref().expect("a status script");
        assert!(is_valid_nonce(&script.nonce) && script.text.contains(&script.nonce));
        assert!(
            app.take_script_job().is_none() && rx.try_recv().is_err(),
            "nothing runs or is sent before the user confirms"
        );
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        let job = app.take_script_job().expect("queued after Enter");
        assert!(job.request.is_empty());
    }

    #[test]
    fn sigint_sigtstp_and_sigquit_are_caught_while_the_guard_lives() {
        let g = SignalGuard::new().unwrap();
        raise(SIGINT).unwrap();
        raise(SIGTSTP).unwrap();
        raise(SIGQUIT).unwrap();
        assert!(g.hit(), "the process survived all three signals");
    }

    #[test]
    fn ctrl_z_is_switched_off_and_restored() {
        use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let name = ptsname(&master, Vec::new()).unwrap();
        let slave = rustix::fs::open(
            name.as_c_str(),
            OFlags::RDWR | OFlags::NOCTTY,
            Mode::empty(),
        )
        .unwrap();
        let vsusp = |fd: &OwnedFd| tcgetattr(fd).unwrap().special_codes[SpecialCodeIndex::VSUSP];
        let before = vsusp(&slave);
        assert_eq!(
            before, 0x1a,
            "a fresh pty has Ctrl-Z as its suspend character"
        );
        let guard = TtyGuard::on(slave.try_clone().unwrap()).unwrap();
        assert_eq!(vsusp(&slave), 0);
        drop(guard);
        assert_eq!(vsusp(&slave), before);
    }
}
