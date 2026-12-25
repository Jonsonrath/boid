//! The commands: one-shot output for scripts, bars and people. Only `new` writes anything.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Result, bail};
use runkit_core::boot::{Boot, boot};
use runkit_core::new_service;
use runkit_core::outdated::{Outdated, outdated};
use runkit_core::{
    Config, Event, Filter, Paths, Problem, RealRunner, RunState, Scope, Service, Snapshot, Unknown,
    display_safe, spawn,
};
use serde_json::json;

use crate::ui::{fmt_uptime, problem_label};

/// How long to wait for the first snapshot.
const WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    List {
        json: bool,
    },
    Doctor {
        json: bool,
    },
    Boot,
    New {
        name: String,
        command: Vec<String>,
        log: bool,
    },
}

/// Prints the result and returns the exit status: 1 when `doctor` found something.
pub fn run(cmd: Command, cfg: Config, paths: &Paths) -> Result<i32> {
    if cmd == Command::Boot {
        let columns = rustix::termios::tcgetwinsize(std::io::stdout())
            .map_or(80, |w| usize::from(w.ws_col).max(60));
        let text = timeline(&boot(paths), columns);
        let _ = std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes());
        return Ok(0);
    }
    let engine = spawn(cfg, paths.clone(), Arc::new(RealRunner));
    let end = Instant::now() + WAIT;
    let snap = loop {
        match engine
            .rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            Ok(Event::Snapshot(s)) => break s,
            Ok(Event::Error(e)) => bail!("{e}"),
            Ok(_) => {}
            Err(_) => bail!("no answer from the service scan"),
        }
    };
    engine.shutdown(Duration::from_secs(1));
    if let Command::New { name, command, log } = &cmd {
        print!("{}", new(&snap, paths, name, command, *log)?);
        return Ok(0);
    }
    let old = outdated(paths);
    let now = SystemTime::now();
    let (text, status) = match cmd {
        Command::List { json: false } => (list(&snap, now), 0),
        Command::Doctor { json: false } => doctor(&snap, &old),
        Command::Boot | Command::New { .. } => unreachable!("handled above"),
        Command::List { json: true } => (to_json(&snap, &old, now, |_| true), 0),
        Command::Doctor { json: true } => {
            let bad = |s: &Service| needs_attention(s, &old);
            let status = i32::from(snap.services.iter().any(bad));
            (to_json(&snap, &old, now, bad), status)
        }
    };
    // A closed pipe (`runkit list | head`) is not an error.
    let _ = std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes());
    Ok(status)
}

/// Creates the service in the first user service directory, or in `~/.config/service`.
fn new(
    snap: &Snapshot,
    paths: &Paths,
    name: &str,
    command: &[String],
    log: bool,
) -> Result<String> {
    let (svdir, live) = match snap.user_svdirs.first() {
        Some((d, live)) => (d.clone(), *live),
        None => {
            let d = paths.home.join(".config/service");
            std::fs::create_dir_all(&d)?;
            (d, false)
        }
    };
    let search = std::env::var("PATH").unwrap_or_default();
    let at =
        new_service::create(&svdir, name, command, &search, log).map_err(anyhow::Error::msg)?;
    let next = if live {
        "It starts within 5 seconds.".into()
    } else {
        format!(
            "Nothing seems to supervise this directory. To start its services now and in every session, run at login:\n  runsvdir {} &",
            display_safe(&svdir.display().to_string())
        )
    };
    Ok(format!(
        "created {}\n{next}\n",
        display_safe(&at.display().to_string())
    ))
}

/// State as one word, stable for scripts; pid and start time when running.
fn state(r: &RunState) -> (&'static str, Option<u32>, Option<SystemTime>) {
    let word = match *r {
        RunState::Running { paused: true, .. } => "paused",
        RunState::Running { .. } => "running",
        RunState::Finishing { .. } => "finishing",
        RunState::Down { .. } => "stopped",
        RunState::Unsupervised => "unsupervised",
        RunState::Unknown(Unknown::NoPermission) => "no-access",
        RunState::Unknown(_) => "unknown",
    };
    (word, r.pid(), r.since())
}

fn scope(s: &Service) -> &'static str {
    match s.id.scope {
        Scope::System => "system",
        Scope::User { .. } => "user",
    }
}

fn enabled(s: &Service) -> bool {
    Filter::SystemEnabled.matches(s) || Filter::UserEnabled.matches(s)
}

/// `/proc` does not say which tree a runsv belongs to, so equal names in both scopes both match.
fn restart_needed<'a>(s: &Service, old: &'a [Outdated]) -> Option<&'a Outdated> {
    old.iter().find(|o| o.service == s.id.name && enabled(s))
}

fn needs_attention(s: &Service, old: &[Outdated]) -> bool {
    Filter::Problems.matches(s) || restart_needed(s, old).is_some()
}

fn problem_word(p: Problem) -> &'static str {
    match p {
        Problem::CrashLoop => "crash-loop",
        Problem::FinishStuck => "finish-stuck",
        Problem::TermIgnored => "term-ignored",
        Problem::RunMissing => "run-missing",
        Problem::LogDown => "log-down",
        Problem::NoSupervisor => "no-supervisor",
        Problem::Orphaned => "orphaned",
        Problem::DanglingLink => "dangling-link",
        Problem::InvalidName => "invalid-name",
        Problem::Untrusted => "untrusted",
    }
}

fn secs(since: Option<SystemTime>, now: SystemTime) -> Option<Duration> {
    since.map(|t| now.duration_since(t).unwrap_or_default())
}

fn list(snap: &Snapshot, now: SystemTime) -> String {
    let rows: Vec<&Service> = snap.services.iter().filter(|s| !s.infra).collect();
    let w = rows
        .iter()
        .map(|s| display_safe(&s.id.name).chars().count())
        .max()
        .unwrap_or(4)
        .max(4);
    let mut out = format!(
        "{:<w$}  {:<6}  {:<8}  {:<12}  {:>7}  TIME\n",
        "NAME", "SCOPE", "ENABLED", "STATE", "PID"
    );
    for s in rows {
        let (st, pid, since) = state(&s.run);
        let line = format!(
            "{:<w$}  {:<6}  {:<8}  {:<12}  {:>7}  {}",
            display_safe(&s.id.name),
            scope(s),
            if enabled(s) { "yes" } else { "no" },
            st,
            pid.map(|p| p.to_string()).unwrap_or_default(),
            secs(since, now).map(fmt_uptime).unwrap_or_default(),
        );
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn doctor(snap: &Snapshot, old: &[Outdated]) -> (String, i32) {
    let mut out = String::new();
    let mut n = 0;
    for s in snap.services.iter().filter(|s| needs_attention(s, old)) {
        n += 1;
        out += &format!("{} ({})\n", display_safe(&s.id.name), scope(s));
        for p in &s.problems {
            out += &format!("  problem: {}\n", problem_label(*p));
        }
        if let RunState::Unknown(Unknown::BadStatus | Unknown::Io(_)) = s.run {
            out += "  problem: its supervise state cannot be read\n";
        }
        if let Some(o) = restart_needed(s, old) {
            out += &format!(
                "  restart: {} was replaced after process {} started\n",
                display_safe(&o.program),
                o.pid
            );
        }
    }
    let hidden = Filter::Running.hidden_unknown(&snap.services);
    if hidden > 0 {
        out += &format!(
            "note: services with a state only root can read: {hidden} (press U in runkit to read it)\n"
        );
    }
    if snap.procs_hidden {
        out += "note: /proc hides other users' processes (hidepid): whether their services need a restart, or run although not enabled, is not known\n";
    }
    if n == 0 {
        out += if snap.procs_hidden {
            "no problems found in what can be seen\n"
        } else {
            "no problems found\n"
        };
    }
    (out, i32::from(n > 0))
}

/// One line per service, a mark on a common time axis; what started long after boot is listed
/// below, because it was restarted or started by hand.
fn timeline(b: &Boot, columns: usize) -> String {
    if b.hidden {
        return "cannot tell when services started: /proc hides other users' processes (hidepid)\n"
            .into();
    }
    let Some(from) = b.supervision else {
        return "runit is not running here\n".into();
    };
    // Twice the time runit itself needed, but at least a minute: services settle well within that.
    let limit = from + 60.0_f64.max(from);
    let (early, late): (Vec<_>, Vec<_>) = b.services.iter().partition(|s| s.1 <= limit);
    let end = early.last().map_or(from, |s| s.1).max(from + 1.0);
    let w = early
        .iter()
        .map(|s| display_safe(&s.0).chars().count())
        .max()
        .unwrap_or(0);
    let axis = columns.saturating_sub(w + 12).max(10);
    let mut out = format!(
        "kernel and early boot {from:.1} s, last service {:.1} s after that\n\n",
        early.last().map_or(0.0, |s| s.1 - from)
    );
    for (name, at) in &early {
        // `at` is never before `from` by more than rounding
        let col = ((at - from).max(0.0) / (end - from) * (axis - 1) as f64) as usize;
        out += &format!(
            "{:<w$}  {:>6.2} s  {}#\n",
            display_safe(name),
            at - from,
            ".".repeat(col)
        );
    }
    if !late.is_empty() {
        out += "\nstarted or restarted later:\n";
        for (name, at) in late {
            let d = fmt_uptime(Duration::from_secs_f64(at - from));
            out += &format!("  {} after {d}\n", display_safe(name));
        }
    }
    out
}

fn to_json(
    snap: &Snapshot,
    old: &[Outdated],
    now: SystemTime,
    keep: impl Fn(&Service) -> bool,
) -> String {
    let services: Vec<_> = snap
        .services
        .iter()
        .filter(|s| !s.infra && keep(s))
        .map(|s| {
            let (st, pid, since) = state(&s.run);
            json!({
                "name": s.id.name,
                "scope": scope(s),
                "enabled": enabled(s),
                "state": st,
                "pid": pid,
                "seconds": secs(since, now).map(|d| d.as_secs()),
                "problems": s.problems.iter().map(|p| problem_word(*p)).collect::<Vec<_>>(),
                "restart_needed": restart_needed(s, old).is_some(),
            })
        })
        .collect();
    let mut text = escape_controls(format!(
        "{:#}",
        json!({"version": 1, "processes_hidden": snap.procs_hidden, "services": services})
    ));
    text.push('\n');
    text
}

/// JSON escapes only the controls below space: DEL and the C1 range of a file name would reach
/// the terminal. Written as `\u00XX` they keep their value; the line breaks are the layout's own.
fn escape_controls(json: String) -> String {
    if !json.chars().any(|c| c.is_control() && c != '\n') {
        return json;
    }
    json.chars()
        .map(|c| match c {
            '\n' => c.to_string(),
            c if c.is_control() => format!("\\u{:04x}", u32::from(c)),
            c => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testutil::snapshot;

    fn old() -> Vec<Outdated> {
        let name = snapshot()
            .services
            .iter()
            .find(|s| enabled(s))
            .unwrap()
            .id
            .name
            .clone();
        vec![Outdated {
            service: name,
            pid: 42,
            program: "/usr/bin/x".into(),
        }]
    }

    #[test]
    fn text_output() {
        let snap = snapshot();
        insta::assert_snapshot!("doctor", doctor(&snap, &old()).0);
        let l = list(&snap, snap.taken_at);
        let shown = snap.services.iter().filter(|s| !s.infra).count();
        assert_eq!(l.lines().count(), shown + 1);
        assert!(!l.contains('\x1b'));
    }

    #[test]
    fn json_output_parses_and_doctor_keeps_only_findings() {
        let snap = snapshot();
        let old = old();
        let get = |t: String| serde_json::from_str::<serde_json::Value>(&t).unwrap();
        let all = get(to_json(&snap, &old, snap.taken_at, |_| true));
        assert_eq!(all["version"], 1);
        let bad = get(to_json(&snap, &old, snap.taken_at, |s| {
            needs_attention(s, &old)
        }));
        let (all, bad) = (
            all["services"].as_array().unwrap().clone(),
            bad["services"].as_array().unwrap().clone(),
        );
        assert!(!bad.is_empty() && bad.len() < all.len());
        for s in bad {
            assert!(s["restart_needed"] == true || !s["problems"].as_array().unwrap().is_empty());
        }
    }

    #[test]
    fn json_output_has_no_raw_control_characters() {
        let mut snap = snapshot();
        let name = "a\u{1b}b\u{7f}c\u{9b}d\ne";
        snap.services[0].id.name = name.into();
        snap.services[0].infra = false;
        let text = to_json(&snap, &[], snap.taken_at, |_| true);
        assert!(
            !text.chars().any(|c| c.is_control() && c != '\n'),
            "{text:?}"
        );
        let back: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back["services"][0]["name"], name);
    }

    #[test]
    fn boot_timeline() {
        let b = Boot {
            supervision: Some(4.0),
            services: [
                ("udevd", 4.0),
                ("dbus", 4.02),
                ("sshd", 6.5),
                ("late", 9000.0),
            ]
            .map(|(n, t)| (n.to_owned(), t))
            .to_vec(),
            hidden: false,
        };
        insta::assert_snapshot!("boot", timeline(&b, 60));
        assert!(timeline(&Boot::default(), 60).contains("not running"));
    }

    #[test]
    fn a_clean_system_exits_with_zero() {
        let mut snap = snapshot();
        snap.services.retain(|s| !needs_attention(s, &[]));
        let (text, status) = doctor(&snap, &[]);
        assert_eq!(status, 0);
        assert!(text.ends_with("no problems found\n"));
    }
}
