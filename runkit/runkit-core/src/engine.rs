//! Worker thread, requests and events.
//!
//! One thread owns all non-interactive I/O: refresh, overlay merge, settling, direct steps, inspect
//! and log follow.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use crate::describe;
use crate::discovery;
use crate::exec::{self, Cmd, CommandRunner, Escalator};
use crate::files::{self, FileEntry, FileView};
use crate::logs::{self, Cursor, LogOrigin, LogPage, LogPos, LogSource};
use crate::model::{
    Link, RunState, Scope, Service, ServiceId, Snapshot, Unknown, display_safe, display_safe_text,
};
use crate::ops::{self, DirectStep, Operation, Plan, PlanError};
use crate::paths::{Config, POLL_MS_RANGE, Paths, read_bounded};
use crate::procstate::exec_target;
use crate::status::{self, History};
use crate::syslog::{self, Trouble};

/// The privileged overlay is shown for this long.
const OVERLAY_TTL: Duration = Duration::from_secs(30);
/// A plan older than this is refused by `RunDirect`.
pub const PLAN_TTL: Duration = Duration::from_secs(30);
/// Settling poll interval and cap.
const SETTLE_EVERY: Duration = Duration::from_millis(250);
const SETTLE_MAX: Duration = Duration::from_secs(15);
const DESC_RETRY: Duration = Duration::from_secs(60);
/// Backstop for one direct `sv -w 7` call.
const SV_TIMEOUT: Duration = Duration::from_secs(20);
const INSPECT_MAX: usize = 64 * 1024;
const TAIL_BYTES: u64 = 64 * 1024;

/// Payload of `Event::Inspected`. All text is already display-safe (`display_safe_text`).
#[derive(Debug, Clone, PartialEq)]
pub struct Inspect {
    pub service: Service,
    pub run_text: Option<String>,
    pub conf_text: Option<String>,
    pub log_run_text: Option<String>,
    pub raw_status: Option<[u8; 20]>,
    pub log: LogSource,
}

#[derive(Debug)]
pub enum Request {
    Refresh,
    Plan(Vec<(ServiceId, Operation)>),
    RunDirect(Plan),
    /// After a script ran: settle, and merge the appended status block.
    Executed(Vec<ServiceId>, Option<String>),
    /// Stdout and nonce of a `U` snapshot run.
    Overlay(String, String),
    Inspect(ServiceId),
    /// Answered with `Event::Files`.
    ListFiles(ServiceId),
    /// Answered with `Event::FileRead`; `rel` must pass [`files::is_allowed_rel`].
    ReadFile {
        id: ServiceId,
        rel: String,
    },
    /// Applies new settings (poll interval, escalator preference, user svdirs) and rescans.
    /// `poll_ms` is clamped; relative paths are refused with `Event::Error`. Not persisted:
    /// use [`Config::save`].
    Reconfigure(Config),
    Logs {
        id: ServiceId,
        follow: bool,
    },
    StopLogs,
    /// Stops following and answers with `Event::LogPage`; `before` comes from a
    /// [`logs::LogPager`].
    LogPage {
        id: ServiceId,
        before: Option<LogPos>,
    },
    Shutdown,
}

// `Inspect` stays unboxed so frontends match it directly (one event per user action).
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Event {
    Snapshot(Arc<Snapshot>),
    Planned(Result<Plan, PlanError>),
    DirectDone(Vec<(ServiceId, Result<(), String>)>),
    Inspected(Inspect),
    Files {
        id: ServiceId,
        entries: Vec<FileEntry>,
    },
    FileRead {
        id: ServiceId,
        rel: String,
        result: Result<FileView, String>,
    },
    LogLines {
        id: ServiceId,
        lines: Vec<String>,
        reset: bool,
    },
    LogPage {
        id: ServiceId,
        page: LogPage,
    },
    /// Sent before the `LogLines` of a service without a log of its own.
    LogOrigin {
        id: ServiceId,
        origin: LogOrigin,
    },
    /// e.g. the audit log has an intent without a result.
    Warning(String),
    Error(String),
    Stopped,
}

/// Handle to the worker thread.
#[derive(Debug)]
pub struct Engine {
    pub tx: Sender<Request>,
    pub rx: Receiver<Event>,
    #[allow(dead_code)]
    handle: Option<JoinHandle<()>>,
}

/// Timing knobs; production uses [`Tuning::default`], tests shrink them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tuning {
    pub overlay_ttl: Duration,
    pub plan_ttl: Duration,
    pub settle_every: Duration,
    pub settle_max: Duration,
    /// Wait before a failed description lookup is tried again.
    pub desc_retry: Duration,
}

impl Default for Tuning {
    fn default() -> Tuning {
        Tuning {
            overlay_ttl: OVERLAY_TTL,
            plan_ttl: PLAN_TTL,
            settle_every: SETTLE_EVERY,
            settle_max: SETTLE_MAX,
            desc_retry: DESC_RETRY,
        }
    }
}

/// Starts the worker. The first snapshot is sent without waiting for a request.
pub fn spawn(cfg: Config, paths: Paths, runner: Arc<dyn CommandRunner>) -> Engine {
    spawn_with(cfg, paths, runner, Tuning::default())
}

pub(crate) fn spawn_with(
    cfg: Config,
    paths: Paths,
    runner: Arc<dyn CommandRunner>,
    tune: Tuning,
) -> Engine {
    let (tx, req_rx) = mpsc::channel();
    let (ev_tx, rx) = mpsc::channel();
    let fail_tx = ev_tx.clone();
    let spawned = std::thread::Builder::new()
        .name("runkit-engine".into())
        .spawn(move || Worker::new(cfg, paths, runner, tune, ev_tx).run(&req_rx));
    let handle = match spawned {
        Ok(h) => Some(h),
        Err(e) => {
            let _ = fail_tx.send(Event::Error(format!("cannot start worker thread: {e}")));
            let _ = fail_tx.send(Event::Stopped);
            None
        }
    };
    Engine { tx, rx, handle }
}

impl Engine {
    /// Sends `Shutdown`, waits for `Event::Stopped` up to `wait`, then detaches. An operation in
    /// progress finishes first, so a short `wait` may return before the worker is done.
    pub fn shutdown(self, wait: Duration) {
        let _ = self.tx.send(Request::Shutdown);
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(Event::Stopped) | Err(_) => break,
                Ok(_) => {}
            }
        }
        // The join handle is dropped: a worker stuck in a process is detached, never waited for.
    }
}

/// What a settling service is expected to reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    Up,
    Down,
    /// A supervisor appeared (enable).
    Supervised,
    /// A supervisor is gone (disable).
    Unsupervised,
    /// Running and not paused.
    Resumed,
    /// Nothing observable to wait for.
    Any,
}

fn want_of(op: &Operation) -> Want {
    match op {
        Operation::Start | Operation::Restart | Operation::Once => Want::Up,
        Operation::Stop | Operation::Kill => Want::Down,
        Operation::Enable(_) => Want::Supervised,
        Operation::Disable(_) => Want::Unsupervised,
        Operation::Cont => Want::Resumed,
        Operation::Reload | Operation::Pause | Operation::SetAdminDown(_) => Want::Any,
    }
}

/// Unreadable rows never hold settling open.
fn satisfied(w: Want, run: &RunState) -> bool {
    if matches!(run, RunState::Unknown(_)) {
        return true;
    }
    match w {
        Want::Any => true,
        Want::Up => matches!(run, RunState::Running { .. } | RunState::Finishing { .. }),
        Want::Down => matches!(run, RunState::Down { .. } | RunState::Unsupervised),
        Want::Supervised => !matches!(run, RunState::Unsupervised),
        Want::Unsupervised => matches!(run, RunState::Unsupervised),
        Want::Resumed => matches!(run, RunState::Running { paused: false, .. }),
    }
}

struct Settle {
    want: HashMap<ServiceId, Want>,
    deadline: Instant,
}

/// What the engine remembers of the last plan: `Executed` carries only ids, so the operations and
/// the script nonce (to read the appended status block) come from here.
struct LastPlan {
    request: Vec<(ServiceId, Operation)>,
    nonce: Option<String>,
}

struct Tail {
    id: ServiceId,
    from: From,
}

enum From {
    File(PathBuf, Cursor),
    System(syslog::Filter, [Cursor; 2]),
}

struct Worker {
    cfg: Config,
    paths: Paths,
    runner: Arc<dyn CommandRunner>,
    esc: Option<Escalator>,
    tune: Tuning,
    tx: Sender<Event>,
    history: History,
    base: Option<Snapshot>,
    snap: Option<Arc<Snapshot>>,
    gen_no: u64,
    overlay: HashMap<String, (RunState, Instant, SystemTime)>,
    settle: Option<Settle>,
    last_plan: Option<LastPlan>,
    tail: Option<Tail>,
    /// Package descriptions by service name; `None` = asked, no package.
    desc: HashMap<String, Option<String>>,
    /// No description lookup before this: the last one failed.
    desc_wait: Option<Instant>,
    alive: bool,
}

impl Worker {
    fn new(
        cfg: Config,
        paths: Paths,
        runner: Arc<dyn CommandRunner>,
        tune: Tuning,
        tx: Sender<Event>,
    ) -> Worker {
        let esc = exec::detect(&paths, cfg.escalate);
        Worker {
            cfg,
            paths,
            runner,
            esc,
            tune,
            tx,
            history: History::default(),
            base: None,
            snap: None,
            gen_no: 0,
            overlay: HashMap::new(),
            settle: None,
            last_plan: None,
            tail: None,
            desc: HashMap::new(),
            desc_wait: None,
            alive: true,
        }
    }

    fn emit(&mut self, e: Event) {
        if self.tx.send(e).is_err() {
            self.alive = false;
        }
    }

    fn run(mut self, rx: &Receiver<Request>) {
        if let Some(w) = exec::audit_orphan_warning(&self.paths) {
            self.emit(Event::Warning(w));
        }
        self.refresh();
        let mut next = Instant::now() + self.interval();
        while self.alive {
            if Instant::now() >= next {
                self.tick();
                next = Instant::now() + self.interval();
                continue;
            }
            // after the first snapshot is out: the list does not wait for the descriptions
            self.describe();
            let wait = next.saturating_duration_since(Instant::now());
            match rx.recv_timeout(wait) {
                Ok(Request::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(req) => {
                    let before = self.settle.is_some();
                    let poll = self.cfg.poll_ms;
                    self.handle(req);
                    if self.cfg.poll_ms != poll {
                        next = Instant::now() + self.interval();
                    }
                    // A new settle session polls fast from now on.
                    if self.settle.is_some() && !before {
                        next = Instant::now() + self.interval();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        let _ = self.tx.send(Event::Stopped);
    }

    fn interval(&self) -> Duration {
        let poll = Duration::from_millis(self.cfg.poll_ms);
        if self.settle.is_some() {
            self.tune.settle_every.min(poll)
        } else {
            poll
        }
    }

    fn tick(&mut self) {
        self.refresh();
        self.follow_log();
    }

    fn handle(&mut self, req: Request) {
        match req {
            Request::Refresh => self.refresh(),
            Request::Plan(r) => self.plan(r),
            Request::RunDirect(p) => self.run_direct(p),
            Request::Executed(ids, overlay) => self.executed(ids, overlay),
            Request::Overlay(out, nonce) => {
                self.merge_overlay(&out, &nonce);
                self.publish(false);
            }
            Request::Inspect(id) => self.inspect(&id),
            Request::ListFiles(id) => {
                let entries = self.service_dir(&id).map(|d| files::list(&self.paths, &d));
                if let Some(entries) = entries {
                    self.emit(Event::Files { id, entries });
                }
            }
            Request::ReadFile { id, rel } => {
                let result = match self.service_dir(&id) {
                    Some(d) => files::read(&self.paths, &d, &rel),
                    None => Err("service has no directory".to_owned()),
                };
                self.emit(Event::FileRead { id, rel, result });
            }
            Request::Reconfigure(cfg) => self.reconfigure(cfg),
            Request::Logs { id, follow } => self.start_logs(&id, follow),
            Request::StopLogs => self.tail = None,
            Request::LogPage { id, before } => self.log_page(&id, before),
            Request::Shutdown => {}
        }
    }

    // ---- snapshots ---------------------------------------------------------------------------

    fn reconfigure(&mut self, mut cfg: Config) {
        let abs = cfg
            .user_svdirs
            .iter()
            .chain(&cfg.user_available)
            .all(|p| p.is_absolute());
        if !abs {
            return self.emit(Event::Error(
                "settings not applied: paths must be absolute".into(),
            ));
        }
        cfg.poll_ms = cfg.poll_ms.clamp(POLL_MS_RANGE.0, POLL_MS_RANGE.1);
        self.esc = exec::detect(&self.paths, cfg.escalate);
        self.cfg = cfg;
        self.refresh();
    }

    /// Looks up the package descriptions, all at once, when a system service has none yet.
    fn describe(&mut self) {
        let Some(bin) = describe::xbps_query(&self.paths) else {
            return;
        };
        let new: Vec<String> = self
            .base
            .iter()
            .flat_map(|b| &b.services)
            .filter(|s| s.id.scope == Scope::System && s.dir.is_some())
            .filter(|s| !self.desc.contains_key(&s.id.name))
            .map(|s| s.id.name.clone())
            .collect();
        if new.is_empty() || self.desc_wait.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let Some(mut found) = describe::all(self.runner.as_ref(), &bin, &self.paths.etc_sv())
        else {
            // nothing is remembered, so a later turn asks again, after a while
            self.desc_wait = Some(Instant::now() + self.tune.desc_retry);
            return;
        };
        for name in new {
            let text = found.remove(&name);
            self.desc.insert(name, text);
        }
        self.publish(false);
    }

    fn refresh(&mut self) {
        let esc = self.esc.clone();
        self.base = Some(discovery::scan(&self.paths, &self.cfg, esc, self.gen_no));
        self.publish(true);
    }

    /// Builds the snapshot from the last scan: overlay, history, problems, settling flags.
    fn publish(&mut self, record: bool) {
        let Some(base) = &self.base else { return };
        let mut snap = base.clone();
        let now = Instant::now();
        let ttl = self.tune.overlay_ttl;
        self.overlay
            .retain(|_, (_, at, _)| now.duration_since(*at) < ttl);
        for s in &mut snap.services {
            if s.id.scope == Scope::System {
                s.description = self.desc.get(&s.id.name).cloned().flatten();
            }
        }
        for s in &mut snap.services {
            let denied = s.run == RunState::Unknown(Unknown::NoPermission);
            if s.id.scope != Scope::System || !(denied || s.from_proc) {
                continue; // direct reads win
            }
            // out of date: `runsv` has gone since the root snapshot was taken, or it was taken
            // before `runsv` started
            let stale = s.from_proc
                && self.overlay.get(&s.id.name).is_some_and(|(o, ..)| {
                    if s.run == RunState::Unsupervised {
                        *o != RunState::Unsupervised
                    } else {
                        status::supervised(&s.run) && !status::supervised(o)
                    }
                });
            if stale {
                self.overlay.remove(&s.id.name);
            }
            if let Some((state, _, wall)) = self.overlay.get(&s.id.name) {
                s.run = state.clone();
                s.status_as_of = Some(*wall);
                s.from_proc = false;
            }
        }
        if record {
            self.history.record(&snap, now);
        }
        for s in &mut snap.services {
            s.problems = status::problems(s, &self.history, now);
        }
        if let Some(st) = &self.settle {
            let done = now >= st.deadline
                || st.want.iter().all(|(id, w)| {
                    snap.services
                        .iter()
                        .find(|s| s.id == *id)
                        .is_none_or(|s| satisfied(*w, &s.run))
                });
            if done {
                self.settle = None;
            }
        }
        if let Some(st) = &self.settle {
            for s in &mut snap.services {
                s.settling = st.want.contains_key(&s.id);
            }
        }
        self.gen_no += 1;
        snap.generation = self.gen_no;
        let snap = Arc::new(snap);
        self.snap = Some(Arc::clone(&snap));
        self.emit(Event::Snapshot(snap));
    }

    fn merge_overlay(&mut self, stdout: &str, nonce: &str) {
        let (now, wall) = (Instant::now(), SystemTime::now());
        for (name, state) in status::parse_privileged(stdout, nonce) {
            if state != RunState::Unknown(Unknown::NoPermission) {
                self.overlay.insert(name, (state, now, wall));
            }
        }
    }

    fn begin_settle(&mut self, ids: &[ServiceId]) {
        let ops = self.last_plan.as_ref().map(|p| p.request.as_slice());
        let mut want = self.settle.take().map(|s| s.want).unwrap_or_default();
        for id in ids {
            let w = ops
                .and_then(|r| r.iter().find(|(i, _)| i == id))
                .map_or(Want::Any, |(_, op)| want_of(op));
            want.insert(id.clone(), w);
        }
        self.settle = Some(Settle {
            want,
            deadline: Instant::now() + self.tune.settle_max,
        });
    }

    // ---- operations --------------------------------------------------------------------------

    fn plan(&mut self, req: Vec<(ServiceId, Operation)>) {
        let result = match &self.snap {
            Some(snap) => ops::plan(&req, snap, &self.paths),
            None => Err(PlanError::NotAvailable("no snapshot yet".into())),
        };
        if let Ok(p) = &result {
            self.last_plan = Some(LastPlan {
                request: p.request.clone(),
                nonce: p.script.as_ref().map(|s| s.nonce.clone()),
            });
        }
        self.emit(Event::Planned(result));
    }

    fn run_direct(&mut self, plan: Plan) {
        if plan.created_at.elapsed() > self.tune.plan_ttl {
            self.emit(Event::Error(
                "plan is stale (older than 30 s): ask for a new plan".into(),
            ));
            return;
        }
        let mut results: Vec<(ServiceId, Result<(), String>)> = vec![];
        let mut failed: Vec<ServiceId> = vec![];
        for (id, step) in &plan.direct {
            let r = if failed.contains(id) {
                Err("skipped: an earlier step for this service failed".to_owned())
            } else {
                match run_step(&self.paths, self.runner.as_ref(), step) {
                    Ok(None) => Ok(()),
                    Ok(Some(w)) => {
                        self.emit(Event::Warning(format!("{}: {w}", display_safe(&id.name))));
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            };
            if r.is_err() {
                failed.push(id.clone());
            }
            results.push((id.clone(), r));
        }
        let ids: Vec<ServiceId> = plan.request.iter().map(|(i, _)| i.clone()).collect();
        self.last_plan = Some(LastPlan {
            request: plan.request,
            nonce: plan.script.map(|s| s.nonce),
        });
        self.emit(Event::DirectDone(results));
        self.begin_settle(&ids);
        self.refresh();
    }

    fn executed(&mut self, ids: Vec<ServiceId>, overlay: Option<String>) {
        let nonce = self.last_plan.as_ref().and_then(|p| p.nonce.clone());
        if let (Some(text), Some(nonce)) = (overlay, nonce) {
            self.merge_overlay(&text, &nonce);
        }
        self.begin_settle(&ids);
        self.refresh();
    }

    // ---- inspect and logs --------------------------------------------------------------------

    fn find(&mut self, id: &ServiceId) -> Option<Service> {
        let found = self
            .snap
            .as_ref()
            .and_then(|s| s.services.iter().find(|s| s.id == *id))
            .cloned();
        if found.is_none() {
            self.emit(Event::Error(format!(
                "unknown service {}",
                display_safe(&id.name)
            )));
        }
        found
    }

    fn service_dir(&mut self, id: &ServiceId) -> Option<PathBuf> {
        self.find(id)?.dir
    }

    fn inspect(&mut self, id: &ServiceId) {
        let Some(service) = self.find(id) else { return };
        let text = |p: PathBuf| {
            read_bounded(&p, INSPECT_MAX)
                .ok()
                .map(|b| display_safe_text(&String::from_utf8_lossy(&b)).into_owned())
        };
        let dir = service.dir.clone();
        let in_dir = |rel: &str| dir.as_ref().and_then(|d| text(d.join(rel)));
        let (run_text, conf_text, log_run_text) =
            (in_dir("run"), in_dir("conf"), in_dir("log/run"));
        let raw_status = service
            .control_path
            .as_ref()
            .and_then(|c| self.paths.resolve(&c.join("supervise")).ok())
            .and_then(|d| read_bounded(&d.join("status"), 20).ok())
            .and_then(|b| <[u8; 20]>::try_from(b).ok());
        let log = dir
            .as_ref()
            .map_or(LogSource::None, |d| logs::locate(d, &self.paths));
        self.emit(Event::Inspected(Inspect {
            service,
            run_text,
            conf_text,
            log_run_text,
            raw_status,
            log,
        }));
    }

    fn note_log(&mut self, id: &ServiceId, line: &str) {
        self.emit(Event::LogLines {
            id: id.clone(),
            lines: vec![line.to_owned()],
            reset: true,
        });
    }

    fn start_logs(&mut self, id: &ServiceId, follow: bool) {
        self.tail = None;
        let Some(service) = self.find(id) else { return };
        let source = service
            .dir
            .as_ref()
            .map_or(LogSource::None, |d| logs::locate(d, &self.paths));
        // Limitation: only the first log dir is shown; its rotated files through `log_page`.
        let dir = match &source {
            LogSource::Dirs(d) => d.first().cloned(),
            LogSource::None => return self.system_log(&service, None, follow),
            LogSource::Syslog { tag } => {
                return self.system_log(&service, tag.as_deref(), follow);
            }
            LogSource::Dynamic(_) => {
                return self.note_log(id, "log directory is computed at runtime");
            }
        };
        let Some(file) = dir.map(|d| d.join("current")) else {
            return self.note_log(id, "log source has no directory");
        };
        match logs::tail(&file, TAIL_BYTES) {
            Ok((lines, cursor)) => {
                self.emit(Event::LogLines {
                    id: id.clone(),
                    lines,
                    reset: true,
                });
                if follow {
                    self.tail = Some(Tail {
                        id: id.clone(),
                        from: From::File(file, cursor),
                    });
                }
            }
            Err(e) => self.emit(Event::Error(format!(
                "cannot read log of {}: {e}",
                display_safe(&id.name)
            ))),
        }
    }

    fn log_page(&mut self, id: &ServiceId, before: Option<LogPos>) {
        self.tail = None;
        let Some(service) = self.find(id) else { return };
        let source = service
            .dir
            .as_ref()
            .map_or(LogSource::None, |d| logs::locate(d, &self.paths));
        let name = display_safe(&id.name);
        let LogSource::Dirs(dirs) = source else {
            return self.emit(Event::Error(format!(
                "{name} has no log directory: older lines are not available"
            )));
        };
        let Some(dir) = dirs.first() else { return };
        match logs::older_page(dir, before) {
            Ok(page) => {
                if page.lines.is_empty() {
                    self.emit(Event::Warning(format!("no older lines of {name}")));
                }
                self.emit(Event::LogPage {
                    id: id.clone(),
                    page,
                });
            }
            Err(e) => self.emit(Event::Error(format!("cannot read log of {name}: {e}"))),
        }
    }

    /// The lines of the system log that belong to a service without a log of its own.
    fn system_log(&mut self, service: &Service, tag: Option<&str>, follow: bool) {
        let run = |s: &Service| {
            let bytes = read_bounded(&s.dir.as_ref()?.join("run"), INSPECT_MAX).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        };
        // names, programs and `vlogger -t` names of the other enabled services, of both scopes
        let tag_of = |s: &Service| match logs::locate(s.dir.as_ref()?, &self.paths) {
            LogSource::Syslog { tag } => tag,
            _ => None,
        };
        let others: Vec<String> = self
            .snap
            .iter()
            .flat_map(|s| &s.services)
            .filter(|s| s.dir != service.dir)
            .filter(|s| s.enabled.active != Link::Absent || s.enabled.user != Link::Absent)
            .flat_map(|s| {
                let program = run(s).and_then(|t| exec_target(&t).map(str::to_owned));
                [Some(s.id.name.clone()), program, tag_of(s)]
            })
            .flatten()
            .collect();
        let filter = syslog::Filter {
            names: syslog::names(
                &service.id.name,
                service.id.scope == Scope::System,
                tag,
                run(service),
                &others.iter().map(String::as_str).collect::<Vec<_>>(),
            ),
            pid: running_since(service),
        };
        let id = service.id.clone();
        let what = filter.describe();
        let console = if !service.files.log {
            "No log/ service: output goes to the console. "
        } else {
            ""
        };
        let found = syslog::read(&self.paths, &filter);
        let origin = match &found {
            Ok(_) => LogOrigin {
                heading: Some(format!(
                    "From the system log (/var/log/socklog), times in UTC, filtered by {what}"
                )),
                empty: format!("{console}No matching line in the system log."),
            },
            Err(Trouble::NotFound) => LogOrigin {
                heading: None,
                empty: format!(
                    "{console}No system log found: install the package socklog-void and enable \
                     the service socklog-unix."
                ),
            },
            Err(Trouble::Denied) => LogOrigin {
                heading: None,
                empty: format!(
                    "{console}Cannot read /var/log/socklog: add your user to the group socklog, \
                     then log in again."
                ),
            },
        };
        self.emit(Event::LogOrigin {
            id: id.clone(),
            origin,
        });
        let (lines, at) = match found {
            Ok((lines, at)) => (lines, Some(at)),
            Err(_) => (Vec::new(), None),
        };
        self.emit(Event::LogLines {
            id: id.clone(),
            lines,
            reset: true,
        });
        if let Some(at) = at.filter(|_| follow) {
            self.tail = Some(Tail {
                id,
                from: From::System(filter, at),
            });
        }
    }

    fn follow_log(&mut self) {
        let Some(t) = &mut self.tail else { return };
        let new = match &mut t.from {
            From::File(file, cursor) => logs::follow(file, cursor),
            From::System(filter, at) => {
                // a restart while following brings a new pid
                let now = self.snap.iter().flat_map(|s| &s.services);
                filter.pid = now
                    .into_iter()
                    .find(|s| s.id == t.id)
                    .and_then(running_since);
                syslog::follow(&self.paths, filter, at)
            }
        };
        match new {
            Ok(lines) if lines.is_empty() => {}
            Ok(lines) => {
                let id = t.id.clone();
                self.emit(Event::LogLines {
                    id,
                    lines,
                    reset: false,
                });
            }
            Err(e) => {
                self.tail = None;
                self.emit(Event::Error(format!("log follow stopped: {e}")));
            }
        }
    }
}

/// The service's process and when it started, if both are known.
fn running_since(s: &Service) -> Option<(u32, String)> {
    let pid = s.run.pid()?;
    let since = s.run.since().filter(|t| *t != SystemTime::UNIX_EPOCH)?;
    // a second of slack: a start time taken from /proc is only that precise
    Some((pid, logs::fmt_utc(since - Duration::from_secs(1))))
}

// ---- direct steps ---------------------------------------------------------------------------

/// Runs one direct step. `Ok(Some(w))` is success with a warning (an `sv -w` timeout).
fn run_step(
    paths: &Paths,
    runner: &dyn CommandRunner,
    step: &DirectStep,
) -> Result<Option<String>, String> {
    match step {
        DirectStep::Sv { args, svdir_env } => {
            let mut argv: Vec<OsString> = vec![paths.sv_bin().into_os_string()];
            argv.extend(args.iter().cloned());
            let mut env = vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))];
            if let Some(d) = svdir_env {
                env.push((OsString::from("SVDIR"), d.clone().into_os_string()));
            }
            let cmd = Cmd {
                argv,
                env,
                stdin: None,
                timeout: Some(SV_TIMEOUT),
            };
            let out = runner
                .run(&cmd)
                .map_err(|e| format!("cannot run sv: {e}"))?;
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            let text = display_safe(text.trim()).into_owned();
            if out.timed_out {
                Err("sv did not return in time".to_owned())
            } else if out.status == Some(0) {
                Ok(None)
            } else if text.starts_with("timeout:") {
                // The command was delivered; the state did not settle within `sv -w 7`.
                Ok(Some(text))
            } else {
                Err(format!("sv failed ({:?}): {text}", out.status))
            }
        }
        DirectStep::Symlink { target, link } => symlink(target, link)
            .map(|()| None)
            .map_err(|e| format!("cannot link {}: {e}", display_safe(&link.to_string_lossy()))),
        DirectStep::Unlink { link } => {
            let shown = display_safe(&link.to_string_lossy()).into_owned();
            let meta =
                fs::symlink_metadata(link).map_err(|e| format!("cannot stat {shown}: {e}"))?;
            if !meta.is_symlink() {
                return Err(format!("{shown} is not a symlink; refusing to remove it"));
            }
            fs::remove_file(link)
                .map(|()| None)
                .map_err(|e| format!("cannot remove {shown}: {e}"))
        }
        DirectStep::DownFile { dir, present } => down_file(dir, *present).map(|()| None),
    }
}

fn is_regular(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

fn down_file(dir: &Path, present: bool) -> Result<(), String> {
    let down = dir.join("down");
    let shown = display_safe(&down.to_string_lossy()).into_owned();
    if present {
        match OpenOptions::new().write(true).create_new(true).open(&down) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && is_regular(&down) => Ok(()),
            Err(e) => Err(format!("cannot create {shown}: {e}")),
        }
    } else {
        match fs::symlink_metadata(&down) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot stat {shown}: {e}")),
            Ok(m) if m.is_file() => {
                fs::remove_file(&down).map_err(|e| format!("cannot remove {shown}: {e}"))
            }
            Ok(_) => Err(format!(
                "{shown} is not a regular file; refusing to remove it"
            )),
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use super::*;
    use crate::exec::Output;
    use crate::model::Problem;
    use crate::testkit::{FakeRunner, FixtureRoot};
    use std::io;

    fn fixture(name: &str) -> Vec<u8> {
        let p = format!(
            "{}/tests/fixtures/status/{name}.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(p).unwrap()
    }

    fn sid(name: &str) -> ServiceId {
        ServiceId {
            scope: Scope::System,
            name: name.into(),
        }
    }

    fn cfg(root: &FixtureRoot, poll_ms: u64) -> Config {
        let mut c = Config::defaults(&root.root().join("home/user"));
        c.poll_ms = poll_ms;
        c
    }

    fn tune() -> Tuning {
        Tuning {
            overlay_ttl: Duration::from_millis(400),
            settle_every: Duration::from_millis(30),
            settle_max: Duration::from_secs(5),
            ..Tuning::default()
        }
    }

    /// A root with one running, supervised system service `a`.
    fn running_root() -> FixtureRoot {
        let mut fx = FixtureRoot::new();
        // The absolute fixture links resolve against the host, so supervise/ is reached through
        // the packaged `/run/runit/supervise.a` fallback.
        fx.active_runlevel("default")
            .available("a")
            .link("a", "default")
            .supervise_symlink_to_run("a")
            .supervisor_alive("a")
            .status("a", &fixture("running"));
        fx
    }

    fn next_snapshot(e: &Engine, pred: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match e
                .rx
                .recv_timeout(left)
                .expect("timed out waiting for snapshot")
            {
                Event::Snapshot(s) if pred(&s) => return s,
                _ => {}
            }
        }
    }

    fn row<'a>(s: &'a Snapshot, name: &str) -> &'a Service {
        s.services.iter().find(|x| x.id.name == name).unwrap()
    }

    fn mk_plan(direct: Vec<(ServiceId, DirectStep)>, request: Vec<(ServiceId, Operation)>) -> Plan {
        Plan {
            request,
            direct,
            script: None,
            warnings: vec![],
            needs_typed_confirm: None,
            generation: 0,
            created_at: Instant::now(),
        }
    }

    fn sv_step(cmd: &str) -> DirectStep {
        DirectStep::Sv {
            args: ["-w", "7", cmd, "/svc/a"].map(OsString::from).to_vec(),
            svdir_env: None,
        }
    }

    fn direct_done(e: &Engine) -> Vec<(ServiceId, Result<(), String>)> {
        loop {
            if let Event::DirectDone(d) = e.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                return d;
            }
        }
    }

    #[test]
    fn refresh_produces_snapshot() {
        let fx = running_root();
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(FakeRunner::new()));
        let first = next_snapshot(&e, |_| true);
        assert!(matches!(
            row(&first, "a").run,
            RunState::Running { pid: 5840, .. }
        ));
        e.tx.send(Request::Refresh).unwrap();
        let second = next_snapshot(&e, |_| true);
        assert!(second.generation > first.generation);
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn run_direct_uses_clean_env_and_sv_argv() {
        let fx = running_root();
        let runner = Arc::new(FakeRunner::new());
        let e = spawn(cfg(&fx, 60_000), fx.paths(), runner.clone());
        let step = DirectStep::Sv {
            args: ["-w", "7", "down", "/svc/a"].map(OsString::from).to_vec(),
            svdir_env: Some(PathBuf::from("/home/u/service")),
        };
        let p = mk_plan(vec![(sid("a"), step)], vec![(sid("a"), Operation::Stop)]);
        e.tx.send(Request::RunDirect(p)).unwrap();
        let done = direct_done(&e);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].1, Ok(()));
        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        let argv: Vec<_> = calls[0].argv.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(argv[0], fx.paths().sv_bin().to_str().unwrap());
        assert_eq!(&argv[1..], ["-w", "7", "down", "/svc/a"]);
        let env: Vec<_> = calls[0]
            .env
            .iter()
            .map(|(k, v)| (k.to_str().unwrap(), v.to_str().unwrap()))
            .collect();
        assert_eq!(
            env,
            [("PATH", "/usr/bin:/bin"), ("SVDIR", "/home/u/service")]
        );
        runner.assert_env_allowlisted();
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn failed_step_is_reported_and_later_steps_skipped() {
        let fx = running_root();
        let runner = Arc::new(FakeRunner::new());
        runner.push_exit(1, "", "fail: /svc/a: nope");
        let e = spawn(cfg(&fx, 60_000), fx.paths(), runner.clone());
        let p = mk_plan(
            vec![(sid("a"), sv_step("down")), (sid("a"), sv_step("kill"))],
            vec![(sid("a"), Operation::Kill)],
        );
        e.tx.send(Request::RunDirect(p)).unwrap();
        let done = direct_done(&e);
        assert!(done[0].1.as_ref().unwrap_err().contains("nope"));
        assert!(done[1].1.as_ref().unwrap_err().contains("skipped"));
        assert_eq!(runner.calls().len(), 1);
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn file_steps_refuse_wrong_file_types() {
        let t = tempfile::tempdir().unwrap();
        let (real, link, dir) = (
            t.path().join("real"),
            t.path().join("l"),
            t.path().join("d"),
        );
        std::fs::write(&real, "x").unwrap();
        std::fs::create_dir(&dir).unwrap();
        let r = FakeRunner::new();
        let paths = Paths::new(t.path());
        let sym = DirectStep::Symlink {
            target: real.clone(),
            link: link.clone(),
        };
        run_step(&paths, &r, &sym).unwrap();
        assert!(run_step(&paths, &r, &sym).is_err());
        // Unlink only removes symlinks.
        assert!(run_step(&paths, &r, &DirectStep::Unlink { link: real.clone() }).is_err());
        assert!(real.exists());
        run_step(&paths, &r, &DirectStep::Unlink { link: link.clone() }).unwrap();
        assert!(!link.exists());
        // Down file: create is idempotent, remove refuses a directory named `down`.
        let mk = DirectStep::DownFile {
            dir: dir.clone(),
            present: true,
        };
        let rm = DirectStep::DownFile {
            dir: dir.clone(),
            present: false,
        };
        run_step(&paths, &r, &mk).unwrap();
        run_step(&paths, &r, &mk).unwrap();
        run_step(&paths, &r, &rm).unwrap();
        run_step(&paths, &r, &rm).unwrap();
        std::fs::create_dir(dir.join("down")).unwrap();
        assert!(run_step(&paths, &r, &rm).is_err());
        assert!(run_step(&paths, &r, &mk).is_err());
    }

    #[test]
    fn sv_timeout_is_a_warning_not_a_failure() {
        let fx = running_root();
        let runner = Arc::new(FakeRunner::new());
        runner.push_exit(1, "timeout: run: /svc/a: (pid 1) 7s", "");
        let e = spawn(cfg(&fx, 60_000), fx.paths(), runner);
        let p = mk_plan(
            vec![(sid("a"), sv_step("up"))],
            vec![(sid("a"), Operation::Start)],
        );
        e.tx.send(Request::RunDirect(p)).unwrap();
        let (mut warned, mut ok) = (false, false);
        while !(warned && ok) {
            match e.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Warning(w) => warned = w.contains("timeout:"),
                Event::DirectDone(d) => ok = d[0].1.is_ok(),
                _ => {}
            }
        }
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn executed_settles_with_early_exit() {
        let mut fx = running_root();
        let e = spawn_with(
            cfg(&fx, 60_000),
            fx.paths(),
            Arc::new(FakeRunner::new()),
            tune(),
        );
        let first = next_snapshot(&e, |_| true);
        assert!(!row(&first, "a").settling);
        // Record that the last plan was a Stop of `a` (an empty direct plan runs nothing).
        e.tx.send(Request::RunDirect(mk_plan(
            vec![],
            vec![(sid("a"), Operation::Stop)],
        )))
        .unwrap();
        let s1 = next_snapshot(&e, |s| row(s, "a").settling);
        e.tx.send(Request::Executed(vec![sid("a")], None)).unwrap();
        // Still running: settling stays on and snapshots keep coming on the fast cadence.
        let s2 = next_snapshot(&e, |s| s.generation > s1.generation + 2);
        assert!(row(&s2, "a").settling);
        fx.status("a", &fixture("down-file"));
        let done = next_snapshot(&e, |s| !row(s, "a").settling);
        assert!(matches!(row(&done, "a").run, RunState::Down { .. }));
        assert!(done.generation > s2.generation);
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn settling_gives_up_at_the_cap() {
        let fx = running_root();
        let t = Tuning {
            settle_max: Duration::from_millis(200),
            ..tune()
        };
        let e = spawn_with(cfg(&fx, 60_000), fx.paths(), Arc::new(FakeRunner::new()), t);
        e.tx.send(Request::RunDirect(mk_plan(
            vec![],
            vec![(sid("a"), Operation::Stop)],
        )))
        .unwrap();
        next_snapshot(&e, |s| row(s, "a").settling);
        let end = next_snapshot(&e, |s| !row(s, "a").settling);
        assert!(matches!(row(&end, "a").run, RunState::Running { .. }));
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn overlay_fills_unreadable_rows_then_expires() {
        overlay_round_trip(false);
    }

    /// The root snapshot also beats what was read from `/proc`, for as long as it is valid.
    #[test]
    fn overlay_beats_the_process_list_then_expires() {
        overlay_round_trip(true);
    }

    fn overlay_round_trip(proc_visible: bool) {
        let mut fx = FixtureRoot::new();
        // The absolute fixture links resolve against the host, so supervise/ is reached through
        // the packaged `/run/runit/supervise.a` fallback.
        fx.active_runlevel("default")
            .available("a")
            .link("a", "default")
            .supervise_symlink_to_run("a")
            .supervisor_alive("a")
            .status("a", &fixture("running"))
            .no_perm("a");
        if proc_visible {
            fx.process(2, 1, 0, 'S', 1, "runsvdir -P /etc/runit/runsvdir/default")
                .process(3, 2, 0, 'S', 2, "runsv a");
        }
        // without a process list the row is unknown; with it, `runsv` without a child is down
        let direct = |r: &Service| match proc_visible {
            true => matches!(r.run, RunState::Down { .. }) && r.from_proc,
            false => r.run == RunState::Unknown(Unknown::NoPermission) && !r.from_proc,
        };
        let e = spawn_with(
            cfg(&fx, 50),
            fx.paths(),
            Arc::new(FakeRunner::new()),
            tune(),
        );
        let first = next_snapshot(&e, |_| true);
        assert!(direct(row(&first, "a")));
        let nonce = "0123456789abcdef0123456789abcdef";
        let hex: String = fixture("running")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let out = format!(
            "@@runkit {nonce} svc a\nrun: /x/a: (pid 5840) 1s\n{hex}\n@@runkit {nonce} done\n"
        );
        e.tx.send(Request::Overlay(out, nonce.into())).unwrap();
        let with = next_snapshot(&e, |s| row(s, "a").status_as_of.is_some());
        assert!(matches!(
            row(&with, "a").run,
            RunState::Running { pid: 5840, .. }
        ));
        assert!(!row(&with, "a").from_proc);
        // Polling continues; once the TTL passes the direct reading is back.
        let gone = next_snapshot(&e, |s| row(s, "a").status_as_of.is_none());
        assert!(direct(row(&gone, "a")));
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn overlay_keeps_the_logger_honest_and_dies_with_its_runsv() {
        let mut fx = FixtureRoot::new();
        fx.active_runlevel("default")
            .available("a")
            .log_run("a")
            .supervisor_alive("a")
            .no_perm("a")
            .log_supervisor_alive("a");
        fs::write(fx.root().join("etc/sv/a/log/supervise/.denied"), "").unwrap();
        // relative: the OS follows this link when `log/supervise/ok` is opened
        let rl = fx.root().join("etc/runit/runsvdir/default");
        std::os::unix::fs::symlink("../../../sv/a", rl.join("a")).unwrap();
        fx.process(2, 1, 0, 'S', 1, "runsvdir -P /etc/runit/runsvdir/default")
            .process(3, 2, 0, 'S', 2, "runsv a")
            .process(4, 3, 0, 'S', 3, "sleep 1")
            .process(5, 3, 0, 'S', 3, "svlogd /var/log/a");
        let e = spawn_with(
            cfg(&fx, 50),
            fx.paths(),
            Arc::new(FakeRunner::new()),
            Tuning {
                overlay_ttl: Duration::from_secs(20),
                ..tune()
            },
        );
        let first = next_snapshot(&e, |_| true);
        assert!(row(&first, "a").from_proc && row(&first, "a").log_from_proc);
        let nonce = "0123456789abcdef0123456789abcdef";
        let hex: String = fixture("running")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let out = format!(
            "@@runkit {nonce} svc a\nrun: /x/a: (pid 5840) 1s\n{hex}\n@@runkit {nonce} done\n"
        );
        e.tx.send(Request::Overlay(out, nonce.into())).unwrap();
        let with = next_snapshot(&e, |s| row(s, "a").status_as_of.is_some());
        let a = row(&with, "a");
        // the service is from the root snapshot, the logger still from /proc
        assert!(!a.from_proc && a.log_from_proc);
        // disabled meanwhile: runsv and its children are gone
        for pid in 3..=5 {
            fs::remove_dir_all(fx.root().join(format!("proc/{pid}"))).unwrap();
        }
        let gone = next_snapshot(&e, |s| row(s, "a").log == Some(RunState::Unsupervised));
        let a = row(&gone, "a");
        assert_eq!(a.run, RunState::Unsupervised);
        assert!(a.status_as_of.is_none() && !a.problems.contains(&Problem::LogDown));
        e.shutdown(Duration::from_secs(2));
    }

    /// The status block runs right after `ln -s`, before runsvdir has started `runsv`.
    #[test]
    fn a_root_snapshot_taken_too_early_does_not_hide_a_live_reading() {
        for early in [
            "fail: /x/a: unable to open supervise/ok: file does not exist",
            "fail: /x/a: runsv not running",
        ] {
            let mut fx = FixtureRoot::new();
            fx.active_runlevel("default")
                .available("a")
                .log_run("a")
                .supervisor_alive("a")
                .no_perm("a")
                .log_supervisor_alive("a");
            fs::write(fx.root().join("etc/sv/a/log/supervise/.denied"), "").unwrap();
            let rl = fx.root().join("etc/runit/runsvdir/default");
            std::os::unix::fs::symlink("../../../sv/a", rl.join("a")).unwrap();
            fx.process(2, 1, 0, 'S', 1, "runsvdir -P /etc/runit/runsvdir/default");
            let e = spawn_with(
                cfg(&fx, 50),
                fx.paths(),
                Arc::new(FakeRunner::new()),
                Tuning {
                    overlay_ttl: Duration::from_secs(20),
                    ..tune()
                },
            );
            next_snapshot(&e, |_| true);
            let nonce = "0123456789abcdef0123456789abcdef";
            let out = format!("@@runkit {nonce} svc a\n{early}\n\n@@runkit {nonce} done\n");
            e.tx.send(Request::Overlay(out, nonce.into())).unwrap();
            let s = next_snapshot(&e, |s| row(s, "a").status_as_of.is_some());
            assert_eq!(row(&s, "a").run, RunState::Unsupervised, "{early}");
            // runsvdir picks it up
            fx.process(3, 2, 0, 'S', 2, "runsv a")
                .process(4, 3, 0, 'S', 3, "sleep 1")
                .process(5, 3, 0, 'S', 3, "svlogd /var/log/a");
            let s = next_snapshot(&e, |s| {
                matches!(row(s, "a").run, RunState::Running { pid: 4, .. })
            });
            assert!(row(&s, "a").status_as_of.is_none(), "{early}");
            assert!(row(&s, "a").problems.is_empty(), "{early}");
            e.shutdown(Duration::from_secs(2));
        }
    }

    #[test]
    fn stale_plan_is_refused() {
        let Some(old) = Instant::now().checked_sub(Duration::from_secs(31)) else {
            return; // monotonic clock younger than 31 s: cannot build a stale plan
        };
        let fx = running_root();
        let runner = Arc::new(FakeRunner::new());
        let e = spawn(cfg(&fx, 60_000), fx.paths(), runner.clone());
        let mut p = mk_plan(
            vec![(sid("a"), sv_step("down"))],
            vec![(sid("a"), Operation::Stop)],
        );
        p.created_at = old;
        e.tx.send(Request::RunDirect(p)).unwrap();
        let err = loop {
            match e.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Error(m) => break m,
                Event::DirectDone(_) => panic!("stale plan ran"),
                _ => {}
            }
        };
        assert!(err.contains("stale"));
        assert!(runner.calls().is_empty());
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn plan_request_yields_planned_event() {
        let fx = running_root();
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(FakeRunner::new()));
        next_snapshot(&e, |_| true);
        // Impossible on this fixture: `b` does not exist.
        e.tx.send(Request::Plan(vec![(sid("b"), Operation::Stop)]))
            .unwrap();
        loop {
            if let Event::Planned(r) = e.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                assert!(r.is_err());
                break;
            }
        }
        e.shutdown(Duration::from_secs(2));
    }

    /// Sleeps like `sv -w 7` waiting on a service that never settles.
    struct SlowRunner;
    impl CommandRunner for SlowRunner {
        fn run(&self, _: &Cmd) -> io::Result<Output> {
            std::thread::sleep(Duration::from_secs(7));
            Ok(Output {
                status: Some(0),
                stdout: vec![],
                stderr: vec![],
                timed_out: false,
            })
        }
    }

    #[test]
    fn shutdown_during_sv_wait_stops_after_the_op() {
        let fx = running_root();
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(SlowRunner));
        let p = mk_plan(
            vec![(sid("a"), sv_step("down"))],
            vec![(sid("a"), Operation::Stop)],
        );
        let t0 = Instant::now();
        e.tx.send(Request::RunDirect(p)).unwrap();
        e.tx.send(Request::Shutdown).unwrap();
        let mut order = vec![];
        loop {
            match e.rx.recv_timeout(Duration::from_secs(15)).unwrap() {
                Event::DirectDone(_) => order.push("done"),
                Event::Stopped => {
                    order.push("stopped");
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(order, ["done", "stopped"]);
        assert!(t0.elapsed() >= Duration::from_secs(7));
    }

    #[test]
    fn shutdown_with_short_wait_does_not_hang() {
        let fx = running_root();
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(SlowRunner));
        let p = mk_plan(
            vec![(sid("a"), sv_step("down"))],
            vec![(sid("a"), Operation::Stop)],
        );
        e.tx.send(Request::RunDirect(p)).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let t0 = Instant::now();
        e.shutdown(Duration::from_secs(1));
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    }

    #[test]
    fn inspect_reads_unit_files_safely() {
        let mut fx = running_root();
        fx.log_run("a");
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(FakeRunner::new()));
        next_snapshot(&e, |_| true);
        e.tx.send(Request::Inspect(sid("a"))).unwrap();
        let i = loop {
            if let Event::Inspected(i) = e.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                break i;
            }
        };
        assert!(i.run_text.unwrap().contains("exec sleep"));
        assert!(i.conf_text.is_none());
        assert!(i.log_run_text.unwrap().contains("svlogd"));
        assert_eq!(i.raw_status.unwrap().to_vec(), fixture("running"));
        assert!(matches!(i.log, LogSource::Dirs(_)));
        e.tx.send(Request::Inspect(sid("nope"))).unwrap();
        loop {
            if let Event::Error(m) = e.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                assert!(m.contains("unknown service"));
                break;
            }
        }
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_service_without_a_log_shows_its_system_log_lines() {
        let fx = running_root();
        let e = spawn(cfg(&fx, 50), fx.paths(), Arc::new(FakeRunner::new()));
        next_snapshot(&e, |_| true);
        let ask = || {
            e.tx.send(Request::Logs {
                id: sid("a"),
                follow: true,
            })
            .unwrap();
        };
        let origin = || loop {
            if let Event::LogOrigin { origin, .. } =
                e.rx.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                break origin;
            }
        };
        let lines = || loop {
            if let Event::LogLines { lines, .. } =
                e.rx.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                break lines;
            }
        };
        ask();
        let o = origin();
        assert_eq!(o.heading, None);
        assert!(o.empty.contains("socklog-void"), "{o:?}");
        assert!(o.empty.contains("No system log found"), "{o:?}");
        assert!(!o.empty.contains("nanoklogd"), "{o:?}");
        assert!(lines().is_empty());

        let dir = fx.root().join("var/log/socklog/everything");
        std::fs::create_dir_all(&dir).unwrap();
        let current = dir.join("current");
        // `running_root`'s run script is `exec sleep`
        let line = |m: &str| format!("2030-01-01T00:00:00.00000 daemon.info: sleep: {m}\n");
        std::fs::write(&current, line("one")).unwrap();
        ask();
        let o = origin();
        assert!(o.heading.unwrap().contains("filtered by sleep"));
        assert_eq!(lines(), ["01-01 00:00:00 info sleep: one"]);
        let other = "2030-01-01T00:00:01.00000 daemon.info: other: no\n";
        std::fs::write(&current, line("one") + other + &line("two")).unwrap();
        assert_eq!(lines(), ["01-01 00:00:00 info sleep: two"]);
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_vlogger_without_a_name_is_not_called_console_output() {
        let mut fx = running_root();
        fx.log_run("a");
        std::fs::write(
            fx.root().join("etc/sv/a/log/run"),
            "#!/bin/sh\nexec vlogger -p cron.notice\n",
        )
        .unwrap();
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(FakeRunner::new()));
        next_snapshot(&e, |_| true);
        e.tx.send(Request::Logs {
            id: sid("a"),
            follow: false,
        })
        .unwrap();
        let origin = loop {
            if let Event::LogOrigin { origin, .. } =
                e.rx.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                break origin;
            }
        };
        assert!(!origin.empty.contains("console"), "{origin:?}");
        e.shutdown(Duration::from_secs(2));
    }

    /// Writes `dir/run` and a `log/run` with `vlogger -t shared`.
    fn shared_tag(dir: &std::path::Path) {
        std::fs::create_dir_all(dir.join("log")).unwrap();
        for (file, text) in [
            ("run", "#!/bin/sh\nexec sleep 1000\n"),
            ("log/run", "#!/bin/sh\nexec vlogger -t shared -p daemon\n"),
        ] {
            std::fs::write(dir.join(file), text).unwrap();
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
            std::fs::set_permissions(dir.join(file), mode).unwrap();
        }
    }

    /// The system log view of service `a`, whose logger is `-t shared`.
    fn shared_view(fx: &FixtureRoot, config: Config) -> (LogOrigin, Vec<String>) {
        shared_tag(&fx.root().join("etc/sv/a"));
        let dir = fx.root().join("var/log/socklog/everything");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("current"),
            "2030-01-01T00:00:00.00000 daemon.info: shared: theirs\n",
        )
        .unwrap();
        let e = spawn(config, fx.paths(), Arc::new(FakeRunner::new()));
        next_snapshot(&e, |_| true);
        e.tx.send(Request::Logs {
            id: sid("a"),
            follow: false,
        })
        .unwrap();
        let mut origin = None;
        loop {
            match e.rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::LogOrigin { origin: o, .. } => origin = Some(o),
                Event::LogLines { lines, .. } => {
                    e.shutdown(Duration::from_secs(2));
                    return (origin.unwrap(), lines);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn a_vlogger_name_two_services_use_names_neither() {
        let mut fx = running_root();
        fx.available("b").link("b", "default");
        shared_tag(&fx.root().join("etc/sv/b"));
        let (origin, lines) = shared_view(&fx, cfg(&fx, 60_000));
        assert!(lines.is_empty(), "{lines:?}");
        assert!(!origin.heading.unwrap().contains("shared"));
    }

    #[test]
    fn a_user_service_counts_as_another_user_of_a_name() {
        let mut fx = running_root();
        let svdir = fx.user_svdir();
        shared_tag(&svdir.join("u"));
        let mut config = cfg(&fx, 60_000);
        config.user_svdirs = vec![svdir];
        let (origin, lines) = shared_view(&fx, config);
        assert!(lines.is_empty(), "{lines:?}");
        assert!(!origin.heading.unwrap().contains("shared"));
    }

    #[test]
    fn logs_tail_then_follow_new_lines() {
        let mut fx = running_root();
        fx.log_run("a");
        let logdir = fx.root().join("var/log/x");
        std::fs::create_dir_all(&logdir).unwrap();
        let current = logdir.join("current");
        std::fs::write(&current, "one\ntwo\n").unwrap();
        let e = spawn(cfg(&fx, 50), fx.paths(), Arc::new(FakeRunner::new()));
        next_snapshot(&e, |_| true);
        e.tx.send(Request::Logs {
            id: sid("a"),
            follow: true,
        })
        .unwrap();
        let log_event = |e: &Engine| loop {
            if let Event::LogLines { lines, reset, .. } =
                e.rx.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                return (lines, reset);
            }
        };
        assert_eq!(log_event(&e), (vec!["one".into(), "two".into()], true));
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&current)
            .unwrap();
        std::io::Write::write_all(&mut f, b"three\n").unwrap();
        assert_eq!(log_event(&e), (vec!["three".into()], false));
        e.tx.send(Request::StopLogs).unwrap();
        e.shutdown(Duration::from_secs(2));
    }

    fn event<T>(e: &Engine, f: impl Fn(Event) -> Option<T>) -> T {
        loop {
            if let Some(t) = f(e.rx.recv_timeout(Duration::from_secs(5)).unwrap()) {
                return t;
            }
        }
    }

    #[test]
    fn read_file_and_list_files() {
        let fx = running_root();
        let dir = fx.paths().etc_sv().join("a");
        std::fs::write(dir.join("conf"), "X=1\n").unwrap();
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(FakeRunner::new()));
        next_snapshot(&e, |_| true);
        e.tx.send(Request::ListFiles(sid("a"))).unwrap();
        let entries = event(&e, |ev| match ev {
            Event::Files { id, entries } if id == sid("a") => Some(entries),
            _ => None,
        });
        let rels: Vec<_> = entries.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(rels, ["run", "conf"]);
        let read = |rel: &str| {
            e.tx.send(Request::ReadFile {
                id: sid("a"),
                rel: rel.into(),
            })
            .unwrap();
            event(&e, |ev| match ev {
                Event::FileRead { result, .. } => Some(result),
                _ => None,
            })
        };
        assert_eq!(read("conf").unwrap().text.as_deref(), Some("X=1\n"));
        assert!(read("supervise/status").is_err());
        e.tx.send(Request::ReadFile {
            id: sid("nope"),
            rel: "run".into(),
        })
        .unwrap();
        event(&e, |ev| matches!(ev, Event::Error(_)).then_some(()));
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn reconfigure_applies_settings_and_rejects_relative_paths() {
        let fx = running_root();
        let e = spawn(cfg(&fx, 60_000), fx.paths(), Arc::new(FakeRunner::new()));
        let first = next_snapshot(&e, |_| true);
        let mut c = cfg(&fx, 60_000);
        c.user_svdirs = vec![PathBuf::from("rel")];
        e.tx.send(Request::Reconfigure(c.clone())).unwrap();
        event(&e, |ev| matches!(ev, Event::Error(_)).then_some(()));
        std::fs::create_dir(fx.root().join("home/user/svc")).unwrap();
        c.user_svdirs = vec![fx.root().join("home/user/svc")];
        c.poll_ms = 1; // clamped to the minimum: the worker now polls without any request
        e.tx.send(Request::Reconfigure(c)).unwrap();
        let s = next_snapshot(&e, |s| s.generation > first.generation);
        assert!(
            s.user_svdirs
                .iter()
                .any(|(d, _)| d.ends_with("home/user/svc"))
        );
        // poll_ms 1 was clamped to 100 ms: another snapshot arrives without any request.
        next_snapshot(&e, |n| n.generation > s.generation);
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn describes_system_services_through_xbps_query() {
        let mut fx = running_root();
        fx.available("b")
            .link("b", "default")
            .available("c")
            .link("c", "default");
        fx.xbps_query_stub();
        let runner = Arc::new(FakeRunner::new());
        // a and b: one package (b's `run` is a symlink); c: admin-made (not listed).
        runner.push_exit(
            0,
            "pkg-1.0_1: /etc/sv/a/log/run (regular file)\n\
             pkg-1.0_1: /etc/sv/a/run (regular file)\n\
             pkg-1.0_1: /etc/sv/b/run -> /usr/bin/b (link)\n\
             -evil: /etc/sv/c/run (regular file)\n",
            "",
        );
        runner.push_exit(
            0,
            "ii other-2_1       Something else\nii pkg-1.0_1       A \x1b[31mdaemon\x1b[0m\n",
            "",
        );
        let e = spawn(cfg(&fx, 100), fx.paths(), runner.clone());
        let s = next_snapshot(&e, |s| s.services.iter().any(|x| x.description.is_some()));
        assert_eq!(
            row(&s, "a").description.as_deref(),
            Some("A \\x1b[31mdaemon\\x1b[0m")
        );
        assert_eq!(row(&s, "c").description, None);
        assert_eq!(row(&s, "b").description, row(&s, "a").description);
        // later polls ask nothing again
        next_snapshot(&e, |n| n.generation > s.generation + 1);
        let calls = runner.calls();
        let argv: Vec<Vec<String>> = calls
            .iter()
            .map(|c| {
                c.argv[1..]
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect()
            })
            .collect();
        assert_eq!(argv.len(), 2, "one owner and one list call: {argv:?}");
        assert_eq!(argv[0][0], "-o");
        assert!(argv[0][1].ends_with("etc/sv/*/run"), "{argv:?}");
        assert_eq!(argv[1], ["-l"]);
        runner.assert_env_allowlisted();
        assert!(calls.iter().all(|c| c.timeout.is_some()));
        e.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn a_failed_description_lookup_is_tried_again_but_not_at_every_refresh() {
        for (retry, listed) in [
            (Duration::from_millis(150), true),
            (Duration::from_secs(60), false),
        ] {
            let mut fx = running_root();
            fx.xbps_query_stub();
            let runner = Arc::new(FakeRunner::new());
            runner.push_exit(1, "", "locked");
            runner.push_exit(0, "pkg-1_1: /etc/sv/a/run (regular file)\n", "");
            runner.push_exit(0, "ii pkg-1_1 A daemon\n", "");
            let e = spawn_with(
                cfg(&fx, 100),
                fx.paths(),
                runner.clone(),
                Tuning {
                    desc_retry: retry,
                    ..tune()
                },
            );
            if listed {
                let s = next_snapshot(&e, |s| row(s, "a").description.is_some());
                assert_eq!(row(&s, "a").description.as_deref(), Some("A daemon"));
            } else {
                next_snapshot(&e, |s| s.generation > 4);
                assert_eq!(runner.calls().len(), 1);
            }
            e.shutdown(Duration::from_secs(2));
        }
    }

    #[test]
    fn no_description_lookup_without_xbps_query() {
        let fx = running_root();
        let runner = Arc::new(FakeRunner::new());
        let e = spawn(cfg(&fx, 60_000), fx.paths(), runner.clone());
        let s = next_snapshot(&e, |_| true);
        assert_eq!(row(&s, "a").description, None);
        e.shutdown(Duration::from_secs(2));
        assert!(runner.calls().is_empty());
    }
}
