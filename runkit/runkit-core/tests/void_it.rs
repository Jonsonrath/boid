//! Void container integration tests.
//!
//! Opt-in: every test is `#[ignore]` and also needs `RUNKIT_VOID_IT=1`, so a plain `cargo test`
//! never touches a runit tree. `tests/void/run.sh` runs them inside throwaway `--rm` Void
//! containers (glibc and musl); the scenario scripts live in `tests/void/`.
//!
//! * `user_scope` runs as an unprivileged user against a hand-started `runsvdir -P $RK_TMP/svdir`.
//! * `system_scope` runs as the same user against the container's real `/` with `sudo` (the
//!   escalator); it needs the system `runsvdir` that `tests/void/container.sh` starts.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use runkit_core::exec::{EscKind, RunContext, ScriptKind};
use runkit_core::{
    Config, Engine, Event, Link, LogSource, Operation, Outcome, Paths, Plan, Problem, RealRunner,
    Request, RunState, Scope, ScriptReport, Service, ServiceId, Snapshot, Target, run_privileged,
    spawn,
};

fn enabled() -> bool {
    std::env::var_os("RUNKIT_VOID_IT").is_some_and(|v| v == "1")
}

fn var(k: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| panic!("{k} is not set (run through tests/void/run.sh)"))
}

/// Engine handle that remembers the newest snapshot while it waits for events.
struct Harness {
    eng: Engine,
    snap: Option<Arc<Snapshot>>,
}

impl Harness {
    fn new(cfg: Config, paths: Paths) -> Harness {
        Harness {
            eng: spawn(cfg, paths, Arc::new(RealRunner)),
            snap: None,
        }
    }

    /// Waits up to `d` for an event `f` accepts; snapshots update `self.snap` on the way.
    fn event<T>(
        &mut self,
        d: Duration,
        mut f: impl FnMut(&Event) -> Option<T>,
    ) -> Result<T, String> {
        let end = Instant::now() + d;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let ev = self
                .eng
                .rx
                .recv_timeout(left)
                .map_err(|_| "timed out waiting for an engine event".to_owned())?;
            if let Event::Snapshot(s) = &ev {
                self.snap = Some(Arc::clone(s));
            }
            if let Some(v) = f(&ev) {
                return Ok(v);
            }
        }
    }

    /// Waits for a snapshot satisfying `f`. The newest snapshot is checked first.
    fn until(
        &mut self,
        d: Duration,
        f: impl Fn(&Snapshot) -> bool,
    ) -> Result<Arc<Snapshot>, String> {
        if let Some(s) = self.snap.clone().filter(|s| f(s)) {
            return Ok(s);
        }
        self.event(d, |e| match e {
            Event::Snapshot(s) if f(s) => Some(Arc::clone(s)),
            _ => None,
        })
    }

    fn plan(&mut self, req: Vec<(ServiceId, Operation)>) -> Result<Plan, String> {
        self.eng
            .tx
            .send(Request::Plan(req))
            .map_err(|e| e.to_string())?;
        self.event(Duration::from_secs(10), |e| match e {
            Event::Planned(r) => Some(r.clone().map_err(|e| format!("plan refused: {e}"))),
            _ => None,
        })?
    }

    /// Plans and runs a user-scope request directly; returns the per-step results.
    fn direct(&mut self, req: Vec<(ServiceId, Operation)>) -> Result<(), String> {
        let plan = self.plan(req)?;
        assert!(plan.script.is_none(), "user scope must never need a script");
        self.eng
            .tx
            .send(Request::RunDirect(plan))
            .map_err(|e| e.to_string())?;
        let results = self.event(Duration::from_secs(40), |e| match e {
            Event::DirectDone(r) => Some(r.clone()),
            _ => None,
        })?;
        match results.into_iter().find_map(|(_, r)| r.err()) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Plans and runs a system request through the escalator (sudo), then reports `Executed`.
    fn privileged(
        &mut self,
        req: Vec<(ServiceId, Operation)>,
        paths: &Paths,
    ) -> Result<ScriptReport, String> {
        let ids: Vec<ServiceId> = req.iter().map(|(i, _)| i.clone()).collect();
        let plan = self.plan(req.clone())?;
        let script = plan.script.clone().ok_or("expected a privileged script")?;
        let esc = self
            .snap
            .as_ref()
            .and_then(|s| s.escalator.clone())
            .ok_or("no escalator in the snapshot")?;
        let ctx = RunContext {
            paths,
            kind: ScriptKind::Batch,
            ops: &req,
        };
        let report = run_privileged(&script, &esc, &RealRunner, &ctx);
        self.eng
            .tx
            .send(Request::Executed(ids, report.overlay.clone()))
            .map_err(|e| e.to_string())?;
        Ok(report)
    }

    /// Like [`Harness::privileged`], but the script must report success.
    fn privileged_ok(
        &mut self,
        req: Vec<(ServiceId, Operation)>,
        paths: &Paths,
    ) -> Result<(), String> {
        let r = self.privileged(req, paths)?;
        match r.outcome {
            Outcome::Success => Ok(()),
            _ => Err(format!("script outcome {:?}: {r:?}", r.outcome)),
        }
    }
}

fn row<'a>(s: &'a Snapshot, scope: &Scope, name: &str) -> Option<&'a Service> {
    s.services
        .iter()
        .find(|x| x.id.name == name && x.id.scope == *scope)
}

fn running(r: &RunState) -> Option<u32> {
    match r {
        RunState::Running { pid, .. } => Some(*pid),
        _ => None,
    }
}

fn has(s: &Snapshot, scope: &Scope, name: &str, p: Problem) -> bool {
    row(s, scope, name).is_some_and(|r| r.problems.contains(&p))
}

fn rid(scope: &Scope, name: &str) -> ServiceId {
    ServiceId {
        scope: scope.clone(),
        name: name.to_owned(),
    }
}

/// Runs `sv status <path>`; `sudo` runs it as root. Returns (stdout+stderr, exit code).
fn sv_status(path: &Path, sudo: bool) -> (String, Option<i32>) {
    let mut c = if sudo {
        let mut c = Command::new("/usr/bin/sudo");
        c.args(["-n", "/usr/bin/sv", "status"]);
        c
    } else {
        let mut c = Command::new("/usr/bin/sv");
        c.arg("status");
        c
    };
    let out = c
        .arg(path)
        .env("PATH", "/usr/bin:/bin")
        .output()
        .expect("run sv");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (text.trim().to_owned(), out.status.code())
}

/// The parser agrees with `sv status` on state kind, pid and the paused and TERM flags.
fn assert_agrees(label: &str, state: &RunState, sv: &str) {
    let (kind, pid, paused, term) = match state {
        RunState::Running {
            pid,
            paused,
            got_term,
            ..
        } => ("run:", Some(*pid), *paused, *got_term),
        RunState::Finishing { pid, .. } => ("finish:", Some(*pid), false, false),
        RunState::Down { .. } => ("down:", None, false, false),
        other => panic!("{label}: state {other:?} has no sv status counterpart ({sv})"),
    };
    assert!(
        sv.starts_with(kind),
        "{label}: sv says {sv:?}, parser says {state:?}"
    );
    if let Some(p) = pid {
        assert!(
            sv.contains(&format!("(pid {p})")),
            "{label}: pid {p} not in {sv:?}"
        );
    }
    assert_eq!(
        sv.contains("; paused"),
        paused,
        "{label}: paused flag vs {sv:?}"
    );
    assert_eq!(
        sv.contains("got TERM"),
        term,
        "{label}: TERM flag vs {sv:?}"
    );
}

const SHORT: Duration = Duration::from_secs(20);
const LONG: Duration = Duration::from_secs(40);

fn user_cfg(paths: &Paths) -> Config {
    let mut cfg = Config::defaults(&paths.home);
    cfg.poll_ms = 300;
    cfg
}

#[test]
#[ignore = "needs a Void container: tests/void/run.sh"]
fn user_scope() {
    if !enabled() {
        return;
    }
    let tmp = PathBuf::from(var("RK_TMP"));
    let svdir = tmp.join("svdir");
    let units = tmp.join("sv");
    let scope = Scope::User {
        svdir: svdir.clone(),
    };
    let paths = Paths::new(Path::new("/"));
    let mut h = Harness::new(user_cfg(&paths), paths);
    h.until(SHORT, |_| true).expect("first snapshot");

    // Link every unit; runsvdir rescans every ~5 s.
    let linked = Instant::now();
    let names = [
        "ok",
        "crash",
        "finishhang",
        "termignore",
        "withlog",
        "downfile",
    ];
    for n in names {
        symlink(units.join(n), svdir.join(n)).unwrap();
    }
    h.until(LONG, |s| {
        row(s, &scope, "ok").is_some_and(|r| running(&r.run).is_some())
    })
    .expect("ok runs");
    eprintln!(
        "rescan latency: {:?} from ln -s to Running in a snapshot",
        linked.elapsed()
    );

    // Heuristics, per the sampled history (labelled "heuristic", never gating).
    h.until(LONG, |s| has(s, &scope, "crash", Problem::CrashLoop))
        .expect("crash -> CrashLoop");
    h.until(LONG, |s| has(s, &scope, "finishhang", Problem::FinishStuck))
        .expect("finishhang -> FinishStuck");

    // Parser vs `sv status` on settled services.
    let snap = h.until(SHORT, |_| true).unwrap();
    for n in ["ok", "withlog", "finishhang", "downfile"] {
        let r = row(&snap, &scope, n).unwrap_or_else(|| panic!("no row {n}"));
        let (text, code) = sv_status(&svdir.join(n), false);
        assert_eq!(code, Some(0), "sv status {n}: {text}");
        assert_agrees(n, &r.run, &text);
    }
    let down = row(&snap, &scope, "downfile").unwrap();
    assert!(down.admin_down, "downfile ships a `down` file");
    assert!(
        matches!(down.run, RunState::Down { want_up: false, .. }),
        "{:?}",
        down.run
    );

    // Direct start/stop/pause/cont through `sv -w 7` with SVDIR set.
    let id = rid(&scope, "downfile");
    h.direct(vec![(id.clone(), Operation::Start)])
        .expect("start downfile");
    let s = h
        .until(SHORT, |s| {
            row(s, &scope, "downfile").is_some_and(|r| running(&r.run).is_some())
        })
        .expect("downfile runs after Start");
    assert_agrees(
        "downfile after start",
        &row(&s, &scope, "downfile").unwrap().run,
        &sv_status(&svdir.join("downfile"), false).0,
    );
    h.direct(vec![(id.clone(), Operation::Pause)])
        .expect("pause");
    h.until(SHORT, |s| {
        row(s, &scope, "downfile")
            .is_some_and(|r| matches!(r.run, RunState::Running { paused: true, .. }))
    })
    .expect("paused");
    h.direct(vec![(id.clone(), Operation::Cont)]).expect("cont");
    h.until(SHORT, |s| {
        row(s, &scope, "downfile")
            .is_some_and(|r| matches!(r.run, RunState::Running { paused: false, .. }))
    })
    .expect("resumed");
    h.direct(vec![(id.clone(), Operation::Stop)]).expect("stop");
    h.until(SHORT, |s| {
        row(s, &scope, "downfile")
            .is_some_and(|r| matches!(r.run, RunState::Down { want_up: false, .. }))
    })
    .expect("stopped");

    // TERM-ignoring service: Stop leaves it running with the TERM flag, then Kill ends it for good.
    let tid = rid(&scope, "termignore");
    h.direct(vec![(tid.clone(), Operation::Stop)])
        .expect("stop termignore");
    h.until(LONG, |s| has(s, &scope, "termignore", Problem::TermIgnored))
        .expect("termignore -> TermIgnored");
    let (text, _) = sv_status(&svdir.join("termignore"), false);
    assert!(text.contains("got TERM"), "{text}");
    h.direct(vec![(tid.clone(), Operation::Kill)])
        .expect("kill termignore");
    h.until(SHORT, |s| {
        row(s, &scope, "termignore")
            .is_some_and(|r| matches!(r.run, RunState::Down { want_up: false, .. }))
    })
    .expect("termignore is down after Kill");
    std::thread::sleep(Duration::from_secs(3));
    let (text, _) = sv_status(&svdir.join("termignore"), false);
    assert!(
        text.starts_with("down:"),
        "Kill must leave it down, got {text:?}"
    );

    // Logs: located from log/run and tailed, then followed.
    let logdir = tmp.join("log/withlog");
    h.eng
        .tx
        .send(Request::Inspect(rid(&scope, "withlog")))
        .unwrap();
    let insp = h
        .event(SHORT, |e| match e {
            Event::Inspected(i) => Some(i.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(insp.log, LogSource::Dirs(vec![logdir.clone()]));
    assert!(
        insp.run_text
            .as_deref()
            .is_some_and(|t| t.contains("rk-line"))
    );
    h.eng
        .tx
        .send(Request::Logs {
            id: rid(&scope, "withlog"),
            follow: true,
        })
        .unwrap();
    // svlogd flushes `current` on its own schedule: wait for a line, then for a later one.
    let mut seen: Vec<String> = vec![];
    h.event(LONG, |e| {
        if let Event::LogLines { lines, .. } = e {
            seen.extend(lines.iter().filter(|l| l.contains("rk-line-")).cloned());
        }
        (seen.len() >= 2).then_some(())
    })
    .expect("tailed and followed log lines");
    h.eng.tx.send(Request::StopLogs).unwrap();

    // Unlinking stops the service within 15 s (runsvdir TERMs the runsv).
    let ok_pid =
        running(&row(&h.snap.clone().unwrap(), &scope, "ok").unwrap().run).expect("ok pid");
    let unit_dir = units.join("ok");
    h.direct(vec![(
        rid(&scope, "ok"),
        Operation::Disable(Target::Default),
    )])
    .expect("disable ok");
    let t = Instant::now();
    while Path::new(&format!("/proc/{ok_pid}")).exists() {
        assert!(
            t.elapsed() < Duration::from_secs(15),
            "ok still alive 15 s after unlink"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("unlink-to-exit: {:?}", t.elapsed());
    h.until(SHORT, |s| row(s, &scope, "ok").is_none())
        .expect("row gone after unlink");
    // `sv status` of a dead runsv exits 1.
    let mut dead = (String::new(), None);
    for _ in 0..50 {
        dead = sv_status(&unit_dir, false);
        if dead.1 == Some(1) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(dead.1, Some(1), "sv status of a missing runsv: {dead:?}");
    assert!(dead.0.starts_with("fail:"), "{dead:?}");

    h.eng.shutdown(Duration::from_secs(5));
}

#[test]
#[ignore = "needs a Void container: tests/void/run.sh"]
fn system_scope() {
    if !enabled() {
        return;
    }
    let paths = Paths::new(Path::new("/"));
    let mut cfg = Config::defaults(&paths.home);
    cfg.poll_ms = 300;
    cfg.escalate = Some(EscKind::Sudo);
    let sys = Scope::System;
    let mut h = Harness::new(cfg, paths.clone());
    let snap = h.until(SHORT, |_| true).expect("first snapshot");
    assert!(snap.escalator.is_some(), "sudo not detected");
    let (term, dl) = (rid(&sys, "termignore"), rid(&sys, "downfile"));
    assert!(matches!(
        row(&snap, &sys, "ok").unwrap().enabled.active,
        Link::Symlink { .. }
    ));
    assert!(
        row(&snap, &sys, "ok").unwrap().needs_root,
        "supervise/ is root-only"
    );

    // `U`: privileged status snapshot, merged as an overlay; agrees with `sudo sv status`.
    let nonce = format!(
        "{:032x}",
        std::process::id() as u128 * 0x9e37_79b9_7f4a_7c15
    );
    let script = runkit_core::ops::status_script(&snap, &paths, &nonce);
    let esc = snap.escalator.clone().unwrap();
    let ctx = RunContext {
        paths: &paths,
        kind: ScriptKind::Status,
        ops: &[],
    };
    let report = run_privileged(&script, &esc, &RealRunner, &ctx);
    let overlay = report
        .overlay
        .clone()
        .unwrap_or_else(|| panic!("no overlay: {report:?}"));
    h.eng
        .tx
        .send(Request::Overlay(overlay, script.nonce.clone()))
        .unwrap();
    let s = h
        .until(SHORT, |s| {
            row(s, &sys, "ok")
                .is_some_and(|r| r.status_as_of.is_some() && running(&r.run).is_some())
        })
        .expect("overlay shows ok running");
    let (text, code) = sv_status(Path::new("/etc/sv/ok"), true);
    assert_eq!(code, Some(0), "{text}");
    assert_agrees("system ok", &row(&s, &sys, "ok").unwrap().run, &text);

    // Enable a service `runsvdir` has not seen: the script's status block runs before `runsv` is
    // there, and that answer must not hide the live reading for the next 30 s.
    let late = rid(&sys, "late");
    // two at once: the last block of a script loses its empty hex line and is skipped anyway
    let report = h
        .privileged(
            [&late, &rid(&sys, "late2")]
                .map(|i| (i.clone(), Operation::Enable(Target::Default)))
                .to_vec(),
            &paths,
        )
        .expect("enable late");
    let early = report.overlay.clone().unwrap_or_default();
    assert!(early.contains("supervise/ok"), "not too early: {early}");
    let s = h
        .until(Duration::from_secs(8), |s| {
            row(s, &sys, "late").is_some_and(|r| running(&r.run).is_some() && !r.settling)
        })
        .expect("late runs within a few seconds of Enable");
    let (text, _) = sv_status(Path::new("/etc/sv/late"), true);
    let r = row(&s, &sys, "late").unwrap();
    assert_agrees("system late", &r.run, &text);
    assert!(r.problems.is_empty(), "{:?}", r.problems);

    // Enable + Start on a unit with a `down` file: one script, ends up running.
    h.privileged_ok(
        vec![
            (dl.clone(), Operation::Enable(Target::Default)),
            (dl.clone(), Operation::Start),
        ],
        &paths,
    )
    .expect("enable+start downfile");
    let t = Instant::now();
    let mut text = String::new();
    while t.elapsed() < LONG {
        text = sv_status(Path::new("/etc/sv/downfile"), true).0;
        if text.starts_with("run:") {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        text.starts_with("run:"),
        "downfile after Enable+Start: {text:?}"
    );
    h.until(SHORT, |s| {
        row(s, &sys, "downfile").is_some_and(|r| matches!(r.enabled.active, Link::Symlink { .. }))
    })
    .expect("downfile enabled in the active runlevel");

    // Disable a TERM-ignoring service: the runsv stays behind as an orphan.
    h.privileged_ok(
        vec![(term.clone(), Operation::Disable(Target::Active))],
        &paths,
    )
    .expect("disable termignore");
    h.until(LONG, |s| has(s, &sys, "termignore", Problem::Orphaned))
        .expect("termignore -> Orphaned");

    // Kill: `sv down` then `sv kill`. The orphan runsv exits together with its service, so sv
    // reports "runsv not running" for the second call and the script reports step 1 failed (rc 1).
    // That is runit's behaviour for an orphan; the check that matters is that everything is gone.
    let (before, _) = sv_status(Path::new("/etc/sv/termignore"), true);
    let pid: u32 = before
        .split("(pid ")
        .nth(1)
        .and_then(|t| t.split(')').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no pid in {before:?}"));
    let report = h
        .privileged(vec![(term.clone(), Operation::Kill)], &paths)
        .expect("kill termignore");
    eprintln!(
        "kill report: {:?} stdout={:?}",
        report.outcome, report.stdout
    );
    let t = Instant::now();
    while Path::new(&format!("/proc/{pid}")).exists() {
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "pid {pid} survived Kill"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(3));
    let (text, _) = sv_status(Path::new("/etc/sv/termignore"), true);
    assert!(
        text.starts_with("down:") || text.contains("runsv not running"),
        "stays down: {text:?}"
    );

    h.eng.shutdown(Duration::from_secs(5));
}

/// Root's answer for one of `run:`, `finish:`, `down:` or `fail:` (`runsv` not running).
struct Sv {
    kind: String,
    pid: Option<u32>,
    secs: u64,
    paused: bool,
}

fn parse_sv(part: &str) -> Sv {
    let part = part.trim();
    let after_pid = part
        .split_once("(pid ")
        .and_then(|(_, t)| t.split_once(") "));
    let age = match after_pid {
        Some((_, t)) => t,
        None => part.rsplit(": ").next().unwrap_or_default(),
    };
    Sv {
        kind: part.split(':').next().unwrap_or_default().to_owned(),
        pid: part
            .split_once("(pid ")
            .and_then(|(_, t)| t.split(')').next()?.parse().ok()),
        secs: age
            .split('s')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0),
        paused: part.contains(", paused"),
    }
}

fn shown(r: &RunState) -> String {
    let word = match r {
        RunState::Running { paused: true, .. } => "paused",
        RunState::Running { .. } => "running",
        RunState::Finishing { .. } => "finishing",
        RunState::Down { .. } => "down",
        RunState::Unsupervised => "unsupervised",
        RunState::Unknown(_) => "no access",
    };
    let pid = r.pid().map_or("-".to_owned(), |p| p.to_string());
    let up = r
        .since()
        .filter(|_| !matches!(r, RunState::Down { .. }))
        .and_then(|t| t.elapsed().ok())
        .map_or("-".to_owned(), |d| format!("{}s", d.as_secs()));
    format!("{word} pid {pid} up {up}")
}

/// `exec_finish`: a `finish` that exec'd another program cannot be told from `run`.
fn matches_sv(r: &RunState, sv: &Sv, exec_finish: bool) -> bool {
    let age_ok = r
        .since()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|d| d.as_secs().abs_diff(sv.secs) <= 2);
    match (sv.kind.as_str(), r) {
        ("run", RunState::Running { paused, .. }) => {
            r.pid() == sv.pid && *paused == sv.paused && age_ok
        }
        // `sv` counts from the state change; the finish process is that old
        ("finish", RunState::Finishing { .. }) => r.pid() == sv.pid && age_ok,
        ("finish", RunState::Running { .. }) => exec_finish && r.pid() == sv.pid,
        ("down", RunState::Down { .. }) => true,
        ("fail", RunState::Unsupervised) => true,
        _ => false,
    }
}

fn sudo(script: &str) {
    let ok = Command::new("/usr/bin/sudo")
        .args(["-n", "/bin/sh", "-c", script])
        .status()
        .expect("sudo");
    assert!(ok.success(), "{script}");
}

/// Scans as this user until service `name` (and its logger) agree with `sudo sv status` five
/// times in a row (once for the crash loop, which never holds still).
fn compare(case: &str, name: &str) -> Service {
    let paths = Paths::new(Path::new("/"));
    let cfg = Config::defaults(&paths.home);
    let end = Instant::now() + SHORT;
    let needed = if name == "st-crash" { 1 } else { 5 };
    let mut agreed = 0;
    loop {
        let snap = runkit_core::discovery::scan(&paths, &cfg, None, 0);
        let link = Path::new("/var/service").join(name);
        let path = if link.exists() {
            link
        } else {
            Path::new("/etc/sv").join(name)
        };
        let (text, _) = sv_status(&path, true);
        let r = row(&snap, &Scope::System, name).unwrap_or_else(|| panic!("no row {name}"));
        let mut parts = text.split("; ");
        let main = parse_sv(parts.next().unwrap_or_default());
        let log = parts.next().map(parse_sv);
        let mut ok = matches_sv(&r.run, &main, name == "st-finexec");
        if let (Some(l), Some(sv)) = (&r.log, &log) {
            // two children nobody can tell apart: both run, no pid
            ok &= matches_sv(l, sv, false) || (name == "st-blind" && l.pid().is_none());
        }
        if name == "st-blind" {
            let unnamed = |r: &RunState| matches!(r, RunState::Running { pid: 0, .. });
            ok = main.kind == "run" && unnamed(&r.run) && r.log.as_ref().is_some_and(unnamed);
        }
        agreed = if ok { agreed + 1 } else { 0 };
        if agreed == needed || Instant::now() > end {
            let ok = agreed == needed;
            let logger = r.log.as_ref().map(shown).unwrap_or_default();
            eprintln!(
                "| {case} | {text} | {} | {logger} | {} |",
                shown(&r.run),
                if ok { "ok" } else { "MISMATCH" }
            );
            assert!(ok, "{case}: {name}: runkit {r:?}, sv {text:?}");
            return r.clone();
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
#[ignore = "needs a Void container: tests/void/run.sh"]
fn unprivileged_status() {
    if !enabled() {
        return;
    }
    assert!(!rustix_is_root(), "must run as a normal user");
    assert!(
        std::fs::read("/etc/sv/st-ok/supervise/status").is_err(),
        "supervise/ must be unreadable here"
    );
    eprintln!("| case | sudo sv status | runkit, no root | logger | |");
    for (case, name) in [
        ("running", "st-ok"),
        ("shell service, exec'd logger", "st-log"),
        ("both exec", "st-pipe"),
        ("nothing to tell apart", "st-blind"),
        ("down file, logger up", "st-down"),
        ("crash loop", "st-crash"),
        ("finish script", "st-finish"),
        ("finish that execs", "st-finexec"),
        ("run script forks", "st-fork"),
        ("link name differs", "st-alias"),
        ("disabled, leftover supervise, user's fake runsv", "st-off"),
        ("Void's sshd", "sshd"),
        ("Void's dbus", "dbus"),
        ("Void's cronie", "cronie"),
    ] {
        compare(case, name);
    }
    // real `xbps-query` output, all services at once
    let paths = Paths::new(Path::new("/"));
    let mut h = Harness::new(Config::defaults(&paths.home), paths);
    h.until(Duration::from_secs(20), |s| {
        row(s, &Scope::System, "sshd").is_some_and(|r| r.description.is_some())
    })
    .expect("sshd has a description");
    let before = compare("before restart", "st-log");
    sudo("sv restart /var/service/st-log");
    let after = compare("service restarted", "st-log");
    assert_ne!(before.run.pid(), after.run.pid());
    sudo("kill $(sv status /var/service/st-log | sed 's/.*log: (pid \\([0-9]*\\).*/\\1/')");
    std::thread::sleep(Duration::from_secs(2));
    let again = compare("logger alone restarted", "st-log");
    assert_eq!(again.run.pid(), after.run.pid());
    sudo("sv down /var/service/st-log");
    compare("service stopped, logger up", "st-log");
    sudo("sv once /var/service/st-log");
    compare("once", "st-log");
    sudo("sv pause /var/service/st-ok");
    compare("sv pause", "st-ok");
    sudo("sv cont /var/service/st-ok");
    let ok = compare("sv cont", "st-ok");
    // runit does not notice a SIGSTOP it did not send; the process is stopped all the same
    let pid = ok.run.pid().expect("pid");
    sudo(&format!("kill -STOP {pid}"));
    let paths = Paths::new(Path::new("/"));
    let snap = runkit_core::discovery::scan(&paths, &Config::defaults(&paths.home), None, 0);
    let r = &row(&snap, &Scope::System, "st-ok").unwrap().run;
    let (text, _) = sv_status(Path::new("/var/service/st-ok"), true);
    eprintln!(
        "| SIGSTOP from outside | {text} | {} | | differs |",
        shown(r)
    );
    assert!(matches!(r, RunState::Running { paused: true, .. }), "{r:?}");
    sudo(&format!("kill -CONT {pid}"));
    // runsv dies; runsvdir starts a new one, the old service process is left behind
    sudo(&format!("kill $(cut -d' ' -f4 /proc/{pid}/stat); sleep 7"));
    let new = compare("runsv restarted", "st-ok");
    assert_ne!(new.run.pid(), Some(pid));
    sudo(&format!("kill {pid} || true"));
}

fn rustix_is_root() -> bool {
    std::fs::metadata("/proc/self").is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == 0)
}

/// The system log as an unprivileged user sees it. `RK_SYSLOG` says what `container.sh` set up:
/// `absent` (no socklog-void), `denied` (not in group `socklog`) or `readable`.
#[test]
#[ignore = "needs a Void container: tests/void/run.sh"]
fn system_log() {
    if !enabled() {
        return;
    }
    let case = var("RK_SYSLOG");
    let paths = Paths::new(Path::new("/"));
    let mut cfg = Config::defaults(&paths.home);
    cfg.poll_ms = 300;
    let sys = Scope::System;
    let mut h = Harness::new(cfg, paths);
    h.until(SHORT, |s| {
        ["sshd", "rk-svc"]
            .iter()
            .all(|n| row(s, &sys, n).is_some_and(|r| running(&r.run).is_some()))
    })
    .expect("sshd and rk-svc run");

    // Opens the log and returns (heading, text for no lines, lines).
    let open = |h: &mut Harness, name: &str| {
        h.eng
            .tx
            .send(Request::Logs {
                id: rid(&sys, name),
                follow: true,
            })
            .unwrap();
        let origin = h
            .event(SHORT, |e| match e {
                Event::LogOrigin { origin, .. } => Some(origin.clone()),
                _ => None,
            })
            .expect("origin");
        let lines = h
            .event(SHORT, |e| match e {
                Event::LogLines { lines, .. } => Some(lines.clone()),
                _ => None,
            })
            .expect("lines");
        eprintln!("{name}: {origin:?}\n{}", lines.join("\n"));
        (origin.heading, origin.empty, lines)
    };

    // a service without a log/, and whose name is not its program's
    let (heading, empty, lines) = open(&mut h, "rk-svc");
    if case != "readable" {
        let want = if case == "absent" {
            "socklog-void"
        } else {
            "group socklog"
        };
        assert!(empty.contains(want), "{empty}");
        assert!(heading.is_none() && lines.is_empty());
        return;
    }
    assert!(heading.unwrap().contains("filtered by rk-plain or"));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].ends_with(" notice rk-plain: rk-before"));

    // followed
    let ok = Command::new("/usr/bin/logger")
        .args(["-p", "daemon.notice", "-t", "rk-plain", "rk-after"])
        .status()
        .unwrap();
    assert!(ok.success());
    h.event(SHORT, |e| match e {
        Event::LogLines { lines, .. } => {
            lines.iter().any(|l| l.ends_with("rk-after")).then_some(())
        }
        _ => None,
    })
    .expect("followed line");

    // sshd: its logger is vlogger, its own lines are auth (only in `secure`)
    let (heading, _, lines) = open(&mut h, "sshd");
    assert!(heading.unwrap().contains("sshd-session"));
    let has = |m: &str| lines.iter().any(|l| l.contains(m));
    assert!(has("Server listening"), "{lines:?}");
    assert!(has("rk-session"), "{lines:?}");
    assert!(!has("rk-before") && !has("rk-other"), "{lines:?}");

    h.eng.shutdown(Duration::from_secs(5));
}
