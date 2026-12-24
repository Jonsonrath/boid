//! Command execution and privilege escalation.
//!
//! `RealRunner` runs argv lists with `env_clear()` (no shell, SECURITY.md §0); `run_privileged`
//! pipes a reviewed script to `<escalator> /bin/sh -s`, classifies the result by nonce-tagged
//! markers (never by exit code alone) and keeps an intent/result audit log (SECURITY.md §3, §5).

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group};
use rustix::termios::{QueueSelector, tcflush};

use crate::model::{
    EXIT_STEP_FAILED, Marker, Scope, ServiceId, display_safe, display_safe_text, is_valid_nonce,
    parse_marker,
};
use crate::ops::{Operation, Script};
use crate::paths::{Paths, read_bounded};

/// One process to run. Always executed with `env_clear()`; `env` is the whole environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cmd {
    pub argv: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub stdin: Option<Vec<u8>>,
    /// `None` for escalated runs (a password prompt may be up).
    pub timeout: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// `None` if killed by a signal.
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
}

/// Seam for running processes; `RealRunner` in production, `FakeRunner` (testkit) in tests.
pub trait CommandRunner: Send + Sync {
    fn run(&self, cmd: &Cmd) -> io::Result<Output>;
}

/// Per-stream capture limit; output beyond it is drained and dropped so the child never blocks.
const OUTPUT_CAP: usize = 4 * 1024 * 1024;

/// How long to keep reading after the command itself has ended.
const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// Reads until end of file, or until `DRAIN_GRACE` after `ended` is set: a background process that
/// inherited the pipe (a service's `check` can start one) must not hold the caller.
fn drain(mut r: impl Read + AsFd, ended: &OnceLock<Instant>) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = vec![0; 64 * 1024];
    let tick = Timespec {
        tv_sec: 0,
        tv_nsec: 50_000_000,
    };
    while ended.get().is_none_or(|t| t.elapsed() < DRAIN_GRACE) {
        match poll(&mut [PollFd::new(&r, PollFlags::IN)], Some(&tick)) {
            Ok(0) | Err(Errno::INTR) => continue,
            Ok(_) => {}
            Err(_) => break,
        }
        match r.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n.min(OUTPUT_CAP - buf.len())]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    buf
}

/// Production runner: `std::process::Command`, `env_clear()`, timeout with kill.
///
/// Stdin is written by its own thread and both output pipes are drained concurrently, so a script
/// larger than the pipe buffer cannot deadlock. A child that exits before reading stdin (EPIPE) is
/// not an error here: the caller sees it from the missing markers. With a timeout the child gets
/// its own process group and the whole group is killed; without one (escalated runs, a password
/// prompt may be up) it stays in the foreground group so it can use the tty.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealRunner;

impl CommandRunner for RealRunner {
    fn run(&self, cmd: &Cmd) -> io::Result<Output> {
        let (prog, args) = cmd
            .argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty argv"))?;
        let mut c = Command::new(prog);
        c.args(args)
            .env_clear()
            .envs(cmd.env.iter().map(|(k, v)| (k, v)))
            .stdin(if cmd.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if cmd.timeout.is_some() {
            c.process_group(0);
        }
        let mut child = c.spawn()?;
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let ended = OnceLock::new();
        let ended = &ended;
        std::thread::scope(|sc| {
            if let (Some(mut si), Some(data)) = (stdin, cmd.stdin.as_deref()) {
                sc.spawn(move || {
                    let _ = si.write_all(data);
                });
            }
            let out = sc.spawn(move || stdout.map(|o| drain(o, ended)).unwrap_or_default());
            let err = sc.spawn(move || stderr.map(|e| drain(e, ended)).unwrap_or_default());
            let mut timed_out = false;
            let status = match cmd.timeout {
                None => child.wait()?,
                Some(limit) => {
                    let deadline = Instant::now() + limit;
                    loop {
                        if let Some(st) = child.try_wait()? {
                            break st;
                        }
                        if Instant::now() >= deadline {
                            timed_out = true;
                            if let Some(p) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
                                let _ = kill_process_group(p, Signal::KILL);
                            }
                            let _ = child.kill();
                            break child.wait()?;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            };
            let _ = ended.set(Instant::now());
            Ok(Output {
                status: status.code(),
                stdout: out.join().unwrap_or_default(),
                stderr: err.join().unwrap_or_default(),
                timed_out,
            })
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EscKind {
    Sudo,
    Doas,
    Pkexec,
}

impl EscKind {
    /// `sudo` | `doas` | `pkexec` (exact, lowercase).
    pub fn parse(s: &str) -> Option<EscKind> {
        match s {
            "sudo" => Some(EscKind::Sudo),
            "doas" => Some(EscKind::Doas),
            "pkexec" => Some(EscKind::Pkexec),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            EscKind::Sudo => "sudo",
            EscKind::Doas => "doas",
            EscKind::Pkexec => "pkexec",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escalator {
    pub kind: EscKind,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failed { step: usize, rc: i32 },
    NotRun,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptReport {
    pub outcome: Outcome,
    pub steps_ok: Vec<usize>,
    pub warnings: Vec<(usize, String)>,
    pub skipped: Vec<usize>,
    pub exit: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// Status block appended to batches (raw marker lines after `done`).
    pub overlay: Option<String>,
    pub duration: Duration,
}

/// What a script is for, recorded in the audit log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptKind {
    Batch,
    Status,
    LogRead,
    /// A snapper action (`snapshots.rs`): one step, its output after `done`.
    Snapshots,
}

/// Audit and safety context for [`run_privileged`].
#[derive(Debug, Clone, Copy)]
pub struct RunContext<'a> {
    pub paths: &'a Paths,
    pub kind: ScriptKind,
    /// Requested operations, for the audit intent record (empty for status and log reads).
    pub ops: &'a [(ServiceId, Operation)],
}

/// Finds an escalator in `/usr/bin` and `/bin` only (never `$PATH`), honouring `preferred`
/// (when set, only that tool is considered: an explicit choice is never silently replaced).
/// Returns `None` when `paths.root != "/"`.
pub fn detect(paths: &Paths, preferred: Option<EscKind>) -> Option<Escalator> {
    if paths.root != Path::new("/") {
        return None;
    }
    let kinds = match preferred {
        Some(k) => vec![k],
        None => vec![EscKind::Sudo, EscKind::Doas, EscKind::Pkexec],
    };
    let is_exec = |p: &Path| {
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    kinds.into_iter().find_map(|kind| {
        ["/usr/bin", "/bin"]
            .iter()
            .map(|d| Path::new(d).join(kind.name()))
            .find(|p| is_exec(p))
            .map(|path| Escalator { kind, path })
    })
}

/// Environment handed to the escalator: terminal and locale, and a fixed `PATH` (SECURITY.md §2).
pub(crate) fn escalator_env() -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = ["TERM", "LANG", "LC_ALL", "LC_CTYPE"]
        .iter()
        .filter_map(|k| std::env::var_os(k).map(|v| (OsString::from(k), v)))
        .collect();
    env.push(("PATH".into(), "/usr/bin:/bin".into()));
    env
}

/// Drops keys typed before the suspend so they are not read as password characters. Best effort:
/// without a controlling tty there is nothing to flush.
fn flush_tty_input() {
    if let Ok(fd) = rustix::fs::open(
        "/dev/tty",
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        let _ = tcflush(&fd, QueueSelector::IFlush);
    }
}

fn steps_range(from: usize, to: usize) -> Vec<usize> {
    (from..=to).collect()
}

fn not_run(script: &Script, msg: &str, started: Instant) -> ScriptReport {
    ScriptReport {
        outcome: Outcome::NotRun,
        steps_ok: vec![],
        warnings: vec![],
        skipped: steps_range(1, script.steps.len()),
        exit: None,
        stdout: String::new(),
        stderr: display_safe_text(msg).into_owned(),
        overlay: None,
        duration: started.elapsed(),
    }
}

/// Classifies one escalator run from its markers (SECURITY.md §3.3). Exit codes alone never decide
/// `NotRun`: sudo and doas use 1 and pkexec 127 for every pre-script failure.
fn classify(script: &Script, kind: ScriptKind, out: &Output, started: Instant) -> ScriptReport {
    let n = script.steps.len();
    let text = String::from_utf8_lossy(&out.stdout);
    let (mut max_step, mut done) = (0usize, false);
    let mut fail: Option<(usize, String)> = None;
    let mut warnings: Vec<(usize, String)> = vec![];
    let (mut plain, mut overlay): (Vec<&str>, Vec<&str>) = (vec![], vec![]);
    for raw in text.lines() {
        // sudo on a pty turns `\n` into `\r\r\n`; the real pipe setup gives plain `\n`.
        let line = raw.trim_end_matches('\r');
        if kind == ScriptKind::LogRead {
            plain.push(line);
        } else if done {
            overlay.push(line);
        } else {
            match parse_marker(line, &script.nonce) {
                Some(Marker::Step { k, .. }) => max_step = max_step.max(k),
                Some(Marker::Warn { k, word }) => warnings.push((k, word)),
                Some(Marker::Fail { k, word }) => fail = fail.or(Some((k, word))),
                Some(Marker::Done) => done = true,
                Some(Marker::Svc { .. }) => {}
                None => plain.push(line),
            }
        }
    }
    let exit = out.status;
    let (outcome, steps_ok, skipped) = if kind == ScriptKind::LogRead {
        match exit {
            Some(0) => (Outcome::Success, vec![1], vec![]),
            Some(rc) => (Outcome::Failed { step: 1, rc }, vec![], vec![]),
            None => (Outcome::Unknown, vec![], vec![]),
        }
    } else if out.timed_out {
        (Outcome::Unknown, vec![], vec![])
    } else if exit == Some(0) && done && fail.is_none() {
        (Outcome::Success, steps_range(1, n), vec![])
    } else if let (Some(EXIT_STEP_FAILED), Some((k, word))) = (exit, &fail) {
        let k = (*k).clamp(1, n.max(1));
        warnings.push((k, format!("failed: {word}")));
        let rc = word.parse().unwrap_or(-1);
        (
            Outcome::Failed { step: k, rc },
            steps_range(1, k - 1),
            steps_range(k + 1, n),
        )
    } else if max_step == 0 && !done && fail.is_none() {
        (Outcome::NotRun, vec![], steps_range(1, n))
    } else {
        let last = max_step.min(n);
        (
            Outcome::Unknown,
            steps_range(1, last.saturating_sub(1)),
            steps_range(last + 1, n),
        )
    };
    let overlay = (done && overlay.iter().any(|l| !l.is_empty())).then(|| {
        overlay
            .iter()
            .map(|l| display_safe(l).into_owned())
            .collect::<Vec<_>>()
            .join("\n")
    });
    ScriptReport {
        outcome,
        steps_ok,
        warnings,
        skipped,
        exit,
        stdout: display_safe_text(&plain.join("\n")).into_owned(),
        stderr: display_safe_text(&String::from_utf8_lossy(&out.stderr)).into_owned(),
        overlay,
        duration: started.elapsed(),
    }
}

/// Runs `script` as `<escalator> /bin/sh -s` with the script on stdin (SECURITY.md §3.1): audit
/// intent, tcflush, then the runner (which writes stdin and drains both pipes on scoped threads,
/// see [`RealRunner`]), outcome classification, audit result. Runs on the frontend thread; the
/// frontend must ignore SIGINT around this call (Ctrl-C at the prompt also signals runkit).
pub fn run_privileged(
    script: &Script,
    esc: &Escalator,
    runner: &dyn CommandRunner,
    ctx: &RunContext<'_>,
) -> ScriptReport {
    let started = Instant::now();
    if ctx.paths.root != Path::new("/") {
        return not_run(
            script,
            "escalation is disabled when --root is not /",
            started,
        );
    }
    if !is_valid_nonce(&script.nonce) || !script.text.contains(&script.nonce) {
        return not_run(
            script,
            "refusing a script that does not carry its nonce",
            started,
        );
    }
    let opened = audit_open(ctx.paths)
        .and_then(|mut f| audit_write(&mut f, &intent_record(script, esc, ctx)).map(|()| f));
    let mut audit = match opened {
        Ok(f) => f,
        Err(e) => {
            let msg = format!("audit log unavailable, refusing to run: {e}");
            return not_run(script, &msg, started);
        }
    };
    flush_tty_input();
    let cmd = Cmd {
        argv: vec![
            esc.path.clone().into_os_string(),
            "/bin/sh".into(),
            "-s".into(),
        ],
        env: escalator_env(),
        stdin: Some(script.text.clone().into_bytes()),
        timeout: None,
    };
    let mut report = match runner.run(&cmd) {
        Ok(out) => classify(script, ctx.kind, &out, started),
        Err(e) => {
            let msg = format!("could not start {}: {e}", esc.kind.name());
            not_run(script, &msg, started)
        }
    };
    if let Err(e) = audit_write(&mut audit, &result_record(script, &report)) {
        report
            .warnings
            .push((0, format!("audit result not written: {e}")));
    }
    report
}

// ---- Audit log (SECURITY.md §5) --------------------------------------------------------------

const AUDIT_ROTATE_BYTES: u64 = 1 << 20;
const AUDIT_READ_MAX: usize = 8 << 20;
const AUDIT_STDERR_MAX: usize = 8 << 10;

pub(crate) fn unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Opens the audit log for appending: directory 0700, file 0600, `O_NOFOLLOW`, rotated to
/// `audit.log.1` first when over 1 MiB.
pub(crate) fn audit_open(paths: &Paths) -> io::Result<fs::File> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&paths.state_dir)?;
    let log = paths.audit_log();
    if fs::symlink_metadata(&log).is_ok_and(|m| m.len() > AUDIT_ROTATE_BYTES) {
        let mut old = log.clone().into_os_string();
        old.push(".1");
        fs::rename(&log, old)?;
    }
    OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(OFlags::NOFOLLOW.bits() as i32)
        .open(&log)
}

/// One JSON line, written with a single `write_all` on an `O_APPEND` handle.
pub(crate) fn audit_write(f: &mut fs::File, rec: &serde_json::Value) -> io::Result<()> {
    let mut line = serde_json::to_vec(rec).map_err(io::Error::other)?;
    line.push(b'\n');
    f.write_all(&line)?;
    f.flush()
}

fn kind_label(k: ScriptKind) -> &'static str {
    match k {
        ScriptKind::Batch => "batch",
        ScriptKind::Status => "status",
        ScriptKind::LogRead => "log-read",
        ScriptKind::Snapshots => "snapshots",
    }
}

fn intent_record(script: &Script, esc: &Escalator, ctx: &RunContext<'_>) -> serde_json::Value {
    let ops: Vec<_> = ctx
        .ops
        .iter()
        .map(|(id, op)| {
            let scope = match &id.scope {
                Scope::System => "system",
                Scope::User { .. } => "user",
            };
            serde_json::json!({ "scope": scope, "name": id.name, "op": format!("{op:?}") })
        })
        .collect();
    let tty = fs::read_link("/proc/self/fd/0")
        .ok()
        .filter(|p| p.starts_with("/dev/"))
        .map(|p| p.display().to_string());
    serde_json::json!({
        "type": "intent",
        "ts": unix_secs(),
        "rw_version": env!("CARGO_PKG_VERSION"),
        "uid": rustix::process::getuid().as_raw(),
        "tty": tty,
        "ssh": std::env::var_os("SSH_CONNECTION").is_some(),
        "escalator": esc.path.display().to_string(),
        "kind": kind_label(ctx.kind),
        "nonce": script.nonce,
        "ops": ops,
        "script": script.text,
    })
}

fn result_record(script: &Script, r: &ScriptReport) -> serde_json::Value {
    let (outcome, failed_step) = match r.outcome {
        Outcome::Success => ("success", None),
        Outcome::Failed { step, .. } => ("failed", Some(step)),
        Outcome::NotRun => ("not-run", None),
        Outcome::Unknown => ("unknown", None),
    };
    let mut end = r.stderr.len().min(AUDIT_STDERR_MAX);
    while !r.stderr.is_char_boundary(end) {
        end -= 1;
    }
    serde_json::json!({
        "type": "result",
        "ts": unix_secs(),
        "nonce": script.nonce,
        "outcome": outcome,
        "exit": r.exit,
        "failed_step": failed_step,
        "steps_ok": r.steps_ok,
        "warnings": r.warnings,
        "duration_ms": u64::try_from(r.duration.as_millis()).unwrap_or(u64::MAX),
        "stderr": &r.stderr[..end],
    })
}

/// Startup check: a warning if the audit log holds an intent record without a result.
pub fn audit_orphan_warning(paths: &Paths) -> Option<String> {
    let bytes = read_bounded(&paths.audit_log(), AUDIT_READ_MAX).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut intents: Vec<(String, String)> = vec![];
    let mut results: HashSet<String> = HashSet::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let nonce = v.get("nonce").and_then(|n| n.as_str()).unwrap_or_default();
        match v.get("type").and_then(|t| t.as_str()) {
            Some("intent") => {
                let kind = v.get("kind").and_then(|k| k.as_str()).unwrap_or("?");
                intents.push((nonce.to_owned(), kind.to_owned()));
            }
            Some("result") => {
                results.insert(nonce.to_owned());
            }
            _ => {}
        }
    }
    let orphans: Vec<_> = intents
        .iter()
        .filter(|(n, _)| !results.contains(n))
        .collect();
    let (nonce, kind) = orphans.last()?;
    Some(format!(
        "audit log {} holds {} intent record(s) without a result (last: {kind} run {}); a privileged run may have been interrupted, state may be partly applied",
        paths.audit_log().display(),
        orphans.len(),
        display_safe_text(nonce),
    ))
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use super::*;
    use crate::model::{Scope, ServiceId};
    use crate::ops::Target;
    use crate::testkit::FakeRunner;
    use std::os::unix::fs::MetadataExt;

    const NONCE: &str = "3f9c0a1e5b7d2c4a8e6f1b0d9c3a7e52";

    /// Root `/` (so escalation is allowed) with every state path inside `dir`; the runner is fake
    /// or a harmless binary, so nothing here touches the host.
    fn root_paths(dir: &Path) -> Paths {
        Paths {
            root: "/".into(),
            home: dir.to_path_buf(),
            trusted_uid: 0,
            config_dir: dir.join("config"),
            state_dir: dir.join("state"),
        }
    }

    fn sudo() -> Escalator {
        Escalator {
            kind: EscKind::Sudo,
            path: "/usr/bin/sudo".into(),
        }
    }

    fn script(steps: usize) -> Script {
        let mut text = format!("#!/bin/sh\nN={NONCE}\n");
        text.push_str("echo hi\n");
        Script {
            text,
            nonce: NONCE.into(),
            steps: (1..=steps).map(|k| format!("step {k}")).collect(),
            actions: vec![],
        }
    }

    fn m(kind: &str) -> String {
        format!("@@runkit {NONCE} {kind}\n")
    }

    fn go(runner: &FakeRunner, paths: &Paths, kind: ScriptKind, sc: &Script) -> ScriptReport {
        let ops = [(
            ServiceId {
                scope: Scope::System,
                name: "foo".into(),
            },
            Operation::Enable(Target::Default),
        )];
        let ctx = RunContext {
            paths,
            kind,
            ops: &ops,
        };
        run_privileged(sc, &sudo(), runner, &ctx)
    }

    fn batch(runner: &FakeRunner, dir: &Path, sc: &Script) -> ScriptReport {
        go(runner, &root_paths(dir), ScriptKind::Batch, sc)
    }

    // ---- RealRunner ------------------------------------------------------------------------

    fn cmd(argv: &[&str]) -> Cmd {
        Cmd {
            argv: argv.iter().map(OsString::from).collect(),
            env: vec![],
            stdin: None,
            timeout: Some(Duration::from_secs(20)),
        }
    }

    #[test]
    fn real_runner_clears_the_environment() {
        let mut c = cmd(&["/usr/bin/env"]);
        c.env = vec![("ONLY".into(), "this".into())];
        let out = RealRunner.run(&c).unwrap();
        assert_eq!(out.status, Some(0));
        assert_eq!(String::from_utf8_lossy(&out.stdout), "ONLY=this\n");
        assert!(RealRunner.run(&cmd(&[])).is_err());
        assert!(RealRunner.run(&cmd(&["/nonexistent/binary"])).is_err());
    }

    /// A background process that inherits the output (a service's `check` can start one) must
    /// not hold the caller after the command itself has ended.
    #[test]
    fn background_process_does_not_hold_the_output() {
        let start = Instant::now();
        let mut c = cmd(&["/bin/sh", "-c", "echo out; sleep 20 & exit 3"]);
        c.timeout = Some(Duration::from_secs(10));
        let out = RealRunner.run(&c).unwrap();
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
        assert_eq!((out.status, out.timed_out), (Some(3), false));
        assert_eq!(out.stdout, b"out\n");
    }

    #[test]
    fn real_runner_captures_streams_and_status() {
        let out = RealRunner
            .run(&cmd(&["/bin/sh", "-c", "echo out; echo err >&2; exit 3"]))
            .unwrap();
        assert_eq!(out.status, Some(3));
        assert_eq!(out.stdout, b"out\n");
        assert_eq!(out.stderr, b"err\n");
        assert!(!out.timed_out);
        let out = RealRunner
            .run(&cmd(&["/bin/sh", "-c", "kill -9 $$"]))
            .unwrap();
        assert_eq!(out.status, None);
    }

    #[test]
    fn real_runner_pipes_a_large_stdin_without_deadlock() {
        // far beyond both pipe buffers: stdin is written while stdout is drained
        let data: Vec<u8> = (0..2_000_000u32).map(|i| b'a' + (i % 26) as u8).collect();
        let mut c = cmd(&["/bin/cat"]);
        c.stdin = Some(data.clone());
        let out = RealRunner.run(&c).unwrap();
        assert_eq!(out.status, Some(0));
        assert_eq!(out.stdout, data);
    }

    #[test]
    fn real_runner_tolerates_a_child_that_never_reads_stdin() {
        // EPIPE on the writer thread is not an error
        let mut c = cmd(&["/bin/true"]);
        c.stdin = Some(vec![b'x'; 1 << 20]);
        let out = RealRunner.run(&c).unwrap();
        assert_eq!(out.status, Some(0));
    }

    #[test]
    fn real_runner_kills_on_timeout_including_grandchildren() {
        let mut c = cmd(&["/bin/sh", "-c", "sleep 30 & sleep 30"]);
        c.timeout = Some(Duration::from_millis(200));
        let t = Instant::now();
        let out = RealRunner.run(&c).unwrap();
        assert!(out.timed_out);
        assert_eq!(out.status, None);
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "pipes held open by a grandchild"
        );
    }

    #[test]
    fn real_runner_without_timeout_waits() {
        let mut c = cmd(&["/bin/sh", "-c", "sleep 0.2; echo done"]);
        c.timeout = None;
        let out = RealRunner.run(&c).unwrap();
        assert_eq!(out.stdout, b"done\n");
    }

    #[test]
    fn real_runner_caps_captured_output() {
        let out = RealRunner
            .run(&cmd(&["/bin/sh", "-c", "head -c 6000000 /dev/zero"]))
            .unwrap();
        assert_eq!(out.status, Some(0));
        assert_eq!(out.stdout.len(), OUTPUT_CAP);
    }

    // ---- detect ----------------------------------------------------------------------------

    #[test]
    fn detect_is_off_under_a_test_root() {
        let fx = crate::testkit::FixtureRoot::new();
        assert_eq!(detect(&fx.paths(), None), None);
        assert_eq!(detect(&fx.paths(), Some(EscKind::Sudo)), None);
    }

    #[test]
    fn detect_only_looks_in_fixed_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        for kind in [
            None,
            Some(EscKind::Sudo),
            Some(EscKind::Doas),
            Some(EscKind::Pkexec),
        ] {
            if let Some(e) = detect(&paths, kind) {
                assert!(
                    e.path.starts_with("/usr/bin") || e.path.starts_with("/bin"),
                    "{e:?}"
                );
                assert_eq!(e.path.file_name().unwrap(), e.kind.name());
                assert!(
                    kind.is_none_or(|k| k == e.kind),
                    "preferred is honoured exclusively"
                );
            }
        }
        // a planted executable outside the two fixed dirs is never found
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("pkexec"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(bin.join("pkexec"), fs::Permissions::from_mode(0o755)).unwrap();
        let found = detect(&paths, Some(EscKind::Pkexec)).map(|e| e.path);
        assert!(found.is_none_or(|p| !p.starts_with(&bin)));
    }

    #[test]
    fn esckind_roundtrip() {
        for k in [EscKind::Sudo, EscKind::Doas, EscKind::Pkexec] {
            assert_eq!(EscKind::parse(k.name()), Some(k));
        }
        for bad in ["", "SUDO", "su", "sudo ", "/usr/bin/sudo"] {
            assert_eq!(EscKind::parse(bad), None);
        }
    }

    // ---- run_privileged --------------------------------------------------------------------

    #[test]
    fn success_report_and_command_shape() {
        let dir = tempfile::tempdir().unwrap();
        let sc = script(2);
        let runner = FakeRunner::new();
        let out = format!(
            "{}{}plain line\n{}{}{}{}svc-status-line\n{}\n",
            m("step 1 first"),
            m("warn 1 timeout"),
            m("step 2 second"),
            m("done"),
            m("svc foo"),
            "",
            "400000006b05469a01e461f43929000000750001"
        );
        runner.push_exit(0, &out, "");
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::Success);
        assert_eq!(r.steps_ok, vec![1, 2]);
        assert!(r.skipped.is_empty());
        assert_eq!(r.warnings, vec![(1, "timeout".to_string())]);
        assert_eq!(r.exit, Some(0));
        assert_eq!(r.stdout, "plain line");
        let overlay = r.overlay.unwrap();
        assert_eq!(overlay.lines().count(), 3);
        assert!(overlay.contains("svc foo") && overlay.ends_with("750001"));
        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        let c = &calls[0];
        assert_eq!(
            c.argv,
            ["/usr/bin/sudo", "/bin/sh", "-s"].map(OsString::from)
        );
        assert_eq!(c.stdin.as_deref(), Some(sc.text.as_bytes()));
        assert_eq!(c.timeout, None);
        assert!(c.env.contains(&("PATH".into(), "/usr/bin:/bin".into())));
        runner.assert_env_allowlisted();
        runner.assert_sh_only_behind_escalator();
    }

    #[test]
    fn failed_step_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let sc = script(3);
        let runner = FakeRunner::new();
        let out = format!(
            "{}{}{}{}",
            m("step 1 a"),
            m("step 2 b"),
            "rc output\n",
            m("fail 2 changed")
        );
        runner.push_exit(10, &out, "");
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::Failed { step: 2, rc: -1 });
        assert_eq!((r.steps_ok.clone(), r.skipped.clone()), (vec![1], vec![3]));
        assert!(r.warnings.contains(&(2, "failed: changed".to_string())));
        assert_eq!(r.overlay, None);
        runner.push_exit(10, &format!("{}{}", m("step 1 a"), m("fail 1 7")), "");
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::Failed { step: 1, rc: 7 });
        assert_eq!((r.steps_ok, r.skipped), (vec![], vec![2, 3]));
    }

    #[test]
    fn not_run_when_no_step_marker_whatever_the_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let sc = script(1);
        for (code, err) in [
            (1, "sudo: a password is required"),
            (127, "Not authorized"),
            (1, "doas: Authentication failed"),
            (0, ""),
        ] {
            let runner = FakeRunner::new();
            runner.push_exit(code, "", err);
            let r = batch(&runner, dir.path(), &sc);
            assert_eq!(r.outcome, Outcome::NotRun, "exit {code}");
            assert_eq!(r.stderr, err);
            assert_eq!(r.skipped, vec![1]);
        }
        // a runner that cannot even spawn the escalator
        let runner = FakeRunner::new();
        runner.push(Err(io::Error::from(io::ErrorKind::NotFound)));
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::NotRun);
        assert!(r.stderr.contains("could not start sudo"));
    }

    #[test]
    fn spoofed_markers_without_the_nonce_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let sc = script(1);
        let other = "00000000000000000000000000000000";
        let forged = format!(
            "@@runkit done\n@@runkit {other} done\n@@runkit {other} step 1 x\n@@runkit {other} fail 1 0\n@@runkit {NONCE}done\n"
        );
        // nothing real ran: still NotRun, and the forged lines are plain output
        let runner = FakeRunner::new();
        runner.push_exit(0, &forged, "");
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::NotRun);
        assert!(r.stdout.contains("@@runkit done"));
        // a real step followed by forged `done`: not Success
        let runner = FakeRunner::new();
        runner.push_exit(0, &format!("{}{forged}", m("step 1 real")), "");
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::Unknown);
        assert_eq!(r.overlay, None);
        // forged fail cannot turn a clean run into a failure
        let runner = FakeRunner::new();
        runner.push_exit(0, &format!("{}{forged}{}", m("step 1 real"), m("done")), "");
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::Success);
    }

    #[test]
    fn unknown_when_the_run_is_cut_short() {
        let dir = tempfile::tempdir().unwrap();
        let sc = script(3);
        let runner = FakeRunner::new();
        runner.push(Ok(Output {
            status: None,
            stdout: format!("{}{}", m("step 1 a"), m("step 2 b")).into_bytes(),
            stderr: vec![],
            timed_out: false,
        }));
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::Unknown);
        assert_eq!((r.steps_ok, r.skipped), (vec![1], vec![3]));
        // exit 0 but no `done`
        runner.push_exit(0, &m("step 1 a"), "");
        assert_eq!(batch(&runner, dir.path(), &sc).outcome, Outcome::Unknown);
        // exit 10 without a fail marker
        runner.push_exit(10, &m("step 1 a"), "");
        assert_eq!(batch(&runner, dir.path(), &sc).outcome, Outcome::Unknown);
        // exit 1 after a step started
        runner.push_exit(1, &m("step 1 a"), "");
        assert_eq!(batch(&runner, dir.path(), &sc).outcome, Outcome::Unknown);
    }

    #[test]
    fn carriage_returns_from_a_pty_are_trimmed() {
        let dir = tempfile::tempdir().unwrap();
        let sc = script(1);
        let runner = FakeRunner::new();
        let out = format!("@@runkit {NONCE} step 1 a\r\r\nhello\r\r\n@@runkit {NONCE} done\r\r\n");
        runner.push_exit(0, &out, "");
        let r = batch(&runner, dir.path(), &sc);
        assert_eq!(r.outcome, Outcome::Success);
        assert_eq!(r.stdout, "hello");
    }

    #[test]
    fn output_is_made_display_safe() {
        let dir = tempfile::tempdir().unwrap();
        let sc = script(1);
        let runner = FakeRunner::new();
        runner.push_exit(
            0,
            &format!("{}\u{1b}[31mred\n{}", m("step 1 a"), m("done")),
            "bad\u{7}err\n",
        );
        let r = batch(&runner, dir.path(), &sc);
        assert!(!r.stdout.contains('\u{1b}') && r.stdout.contains("\\x1b"));
        assert!(!r.stderr.contains('\u{7}'));
    }

    #[test]
    fn status_and_log_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        let sc = script(1);
        let runner = FakeRunner::new();
        runner.push_exit(
            0,
            &format!(
                "{}{}{}\n{}\n",
                m("step 1 status"),
                m("done"),
                m("svc a"),
                "hex"
            ),
            "",
        );
        let r = go(&runner, &paths, ScriptKind::Status, &sc);
        assert_eq!(r.outcome, Outcome::Success);
        assert!(r.overlay.unwrap().contains("svc a"));
        // log reads: no markers, output never marker-parsed, exit status decides
        let forged = format!("{}{}line\n\u{1b}[2J\n", m("done"), m("fail 1 0"));
        runner.push_exit(0, &forged, "");
        let r = go(&runner, &paths, ScriptKind::LogRead, &sc);
        assert_eq!(r.outcome, Outcome::Success);
        assert_eq!(r.overlay, None);
        assert!(r.stdout.contains("@@runkit") && !r.stdout.contains('\u{1b}'));
        runner.push_exit(11, "", "");
        assert_eq!(
            go(&runner, &paths, ScriptKind::LogRead, &sc).outcome,
            Outcome::Failed { step: 1, rc: 11 }
        );
    }

    #[test]
    fn root_other_than_slash_refuses_escalation() {
        let fx = crate::testkit::FixtureRoot::new();
        let runner = FakeRunner::new();
        let r = go(&runner, &fx.paths(), ScriptKind::Batch, &script(1));
        assert_eq!(r.outcome, Outcome::NotRun);
        assert!(r.stderr.contains("--root"));
        assert!(runner.calls().is_empty());
        assert!(
            !fx.paths().audit_log().exists(),
            "no audit record for a refused run"
        );
    }

    #[test]
    fn a_script_without_its_nonce_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner::new();
        for bad in [
            Script {
                text: "echo hi\n".into(),
                nonce: NONCE.into(),
                steps: vec!["a".into()],
                actions: vec![],
            },
            Script {
                text: format!("N={NONCE}"),
                nonce: "short".into(),
                steps: vec!["a".into()],
                actions: vec![],
            },
            Script {
                text: String::new(),
                nonce: NONCE.into(),
                steps: vec![],
                actions: vec![],
            },
        ] {
            assert_eq!(batch(&runner, dir.path(), &bad).outcome, Outcome::NotRun);
        }
        assert!(runner.calls().is_empty());
    }

    // ---- audit -----------------------------------------------------------------------------

    fn audit_lines(paths: &Paths) -> Vec<serde_json::Value> {
        fs::read_to_string(paths.audit_log())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    #[test]
    fn audit_records_intent_then_result() {
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        let sc = script(1);
        let runner = FakeRunner::new();
        runner.push_exit(1, &m("step 1 a"), &"e".repeat(20_000));
        let r = go(&runner, &paths, ScriptKind::Batch, &sc);
        assert_eq!(r.outcome, Outcome::Unknown);
        let recs = audit_lines(&paths);
        assert_eq!(recs.len(), 2);
        let (i, res) = (&recs[0], &recs[1]);
        assert_eq!(i["type"], "intent");
        assert_eq!(i["nonce"], NONCE);
        assert_eq!(i["kind"], "batch");
        assert_eq!(i["script"], sc.text);
        assert_eq!(i["escalator"], "/usr/bin/sudo");
        assert_eq!(i["uid"], rustix::process::getuid().as_raw());
        assert_eq!(i["ops"][0]["name"], "foo");
        assert_eq!(i["ops"][0]["op"], "Enable(Default)");
        assert!(
            i["ssh"].is_boolean() && i["ts"].as_u64().unwrap() > 0 && i["rw_version"].is_string()
        );
        assert_eq!(res["type"], "result");
        assert_eq!(res["nonce"], NONCE);
        assert_eq!(res["outcome"], "unknown");
        assert_eq!(res["exit"], 1);
        assert_eq!(res["stderr"].as_str().unwrap().len(), AUDIT_STDERR_MAX);
        assert!(res["duration_ms"].is_u64());
        let md = fs::metadata(paths.audit_log()).unwrap();
        assert_eq!(md.mode() & 0o777, 0o600);
        assert_eq!(
            fs::metadata(&paths.state_dir).unwrap().mode() & 0o777,
            0o700
        );
        // a second run appends
        runner.push_exit(0, "", "");
        batch(&runner, dir.path(), &sc);
        assert_eq!(audit_lines(&paths).len(), 4);
    }

    #[test]
    fn audit_intent_failure_blocks_execution() {
        let dir = tempfile::tempdir().unwrap();
        // the state dir path runs through a regular file: it can never be created
        fs::write(dir.path().join("state"), "not a dir").unwrap();
        let runner = FakeRunner::new();
        let r = batch(&runner, dir.path(), &script(2));
        assert_eq!(r.outcome, Outcome::NotRun);
        assert!(r.stderr.contains("audit log unavailable"));
        assert!(
            runner.calls().is_empty(),
            "the script must not run without an intent record"
        );
        assert_eq!(r.skipped, vec![1, 2]);
    }

    #[test]
    fn audit_log_is_never_followed_through_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        fs::create_dir_all(&paths.state_dir).unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, "keep\n").unwrap();
        std::os::unix::fs::symlink(&victim, paths.audit_log()).unwrap();
        let runner = FakeRunner::new();
        let r = batch(&runner, dir.path(), &script(1));
        assert_eq!(r.outcome, Outcome::NotRun);
        assert!(runner.calls().is_empty());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep\n");
    }

    #[test]
    fn audit_rotates_over_one_mebibyte() {
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        fs::create_dir_all(&paths.state_dir).unwrap();
        fs::write(
            paths.audit_log(),
            vec![b'x'; (AUDIT_ROTATE_BYTES + 1) as usize],
        )
        .unwrap();
        let runner = FakeRunner::new();
        batch(&runner, dir.path(), &script(1));
        let old = paths.state_dir.join("audit.log.1");
        assert_eq!(fs::metadata(old).unwrap().len(), AUDIT_ROTATE_BYTES + 1);
        assert_eq!(
            audit_lines(&paths).len(),
            2,
            "fresh log holds only the new records"
        );
        // under the limit: no rotation
        batch(&runner, dir.path(), &script(1));
        assert_eq!(audit_lines(&paths).len(), 4);
    }

    #[test]
    fn orphan_intent_is_reported_at_startup() {
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        assert_eq!(audit_orphan_warning(&paths), None, "no log, no warning");
        let runner = FakeRunner::new();
        runner.push_exit(0, &format!("{}{}", m("step 1 a"), m("done")), "");
        batch(&runner, dir.path(), &script(1));
        assert_eq!(
            audit_orphan_warning(&paths),
            None,
            "completed runs are fine"
        );
        // an intent whose result never arrived (the TUI was killed mid-run)
        let mut f = OpenOptions::new()
            .append(true)
            .open(paths.audit_log())
            .unwrap();
        writeln!(
            f,
            "{}",
            serde_json::json!({"type": "intent", "kind": "batch", "nonce": "ab".repeat(16)})
        )
        .unwrap();
        writeln!(f, "garbage that is not json").unwrap();
        let w = audit_orphan_warning(&paths).unwrap();
        assert!(
            w.contains("1 intent record") && w.contains(&"ab".repeat(16)) && w.contains("batch"),
            "{w}"
        );
        // a late result clears it
        writeln!(
            f,
            "{}",
            serde_json::json!({"type": "result", "nonce": "ab".repeat(16)})
        )
        .unwrap();
        assert_eq!(audit_orphan_warning(&paths), None);
    }

    #[test]
    fn epipe_from_an_escalator_that_exits_early_is_not_run() {
        // `/usr/bin/true` ignores its arguments and never reads the 1 MiB script: EPIPE on stdin
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        let mut sc = script(2);
        sc.text.push_str(&"# padding\n".repeat(100_000));
        let esc = Escalator {
            kind: EscKind::Sudo,
            path: "/usr/bin/true".into(),
        };
        let ctx = RunContext {
            paths: &paths,
            kind: ScriptKind::Batch,
            ops: &[],
        };
        let r = run_privileged(&sc, &esc, &RealRunner, &ctx);
        assert_eq!(r.outcome, Outcome::NotRun);
        assert_eq!(r.skipped, vec![1, 2]);
        assert_eq!(audit_lines(&paths)[1]["outcome"], "not-run");
    }

    #[test]
    fn a_real_script_through_a_stand_in_escalator() {
        // A tiny "escalator" that just execs its arguments (`sh -s`): proves the whole pipe, the
        // marker round trip and the overlay with a real process, as the current user.
        let dir = tempfile::tempdir().unwrap();
        let paths = root_paths(dir.path());
        let esc_path = dir.path().join("fakesudo");
        fs::write(&esc_path, "#!/bin/sh\nexec \"$@\"\n").unwrap();
        fs::set_permissions(&esc_path, fs::Permissions::from_mode(0o755)).unwrap();
        let text = format!(
            "#!/bin/sh\nN={NONCE}\necho \"@@runkit $N step 1 hi\"\necho body\necho \"@@runkit $N done\"\necho \"@@runkit $N svc a\"\necho line\necho 00\n"
        );
        let sc = Script {
            text,
            nonce: NONCE.into(),
            steps: vec!["hi".into()],
            actions: vec![],
        };
        let esc = Escalator {
            kind: EscKind::Sudo,
            path: esc_path,
        };
        let ctx = RunContext {
            paths: &paths,
            kind: ScriptKind::Batch,
            ops: &[],
        };
        let r = run_privileged(&sc, &esc, &RealRunner, &ctx);
        assert_eq!(r.outcome, Outcome::Success, "{r:?}");
        assert_eq!(r.stdout, "body");
        assert_eq!(r.overlay.as_deref().map(|o| o.lines().count()), Some(3));
    }
}
