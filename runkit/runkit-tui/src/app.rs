//! Application state, key routing and the engine wiring. No terminal I/O happens here, so every
//! behaviour is testable by feeding keys and [`Event`]s.
//!
//! # Contract for the screen modules
//!
//! `ui/{detail,logs,config,dashboard,diagnostics,settings}.rs` each expose
//! `render(f, area, &App)` and `handle_key(&mut App, KeyEvent) -> bool`; `ui/list.rs` and
//! `ui/help.rs` follow the same shape. A screen module never needs to edit this file.
//!
//! * **Key routing.** An open confirmation dialog gets keys first. Otherwise the active screen's
//!   `handle_key` runs; if it returns `false` the global map (see `ui/help.rs`) applies. A screen
//!   that edits text (a search box) must consume every key while editing, including `q`, `?`,
//!   digits and `Esc`, and say so with its own `editing` flag.
//! * **Data.** Read the latest snapshot with [`App::snapshot`], the service under inspection with
//!   [`App::target_service`], and the inspect payload (run/conf/log-run text, raw status, log
//!   source) with `app.inspect`, which is `Some` only for the current target. Text from
//!   [`Event::Inspected`] and [`Event::LogLines`] is already display-safe. Anything else that
//!   comes from the filesystem (service names, paths) must pass `runkit_core::display_safe`.
//! * **Per-screen state** lives in `app.logs`, `app.config`, `app.diagnostics`, `app.settings`
//!   and `app.help_scroll`. Fields are public to the crate; they are the interface between the
//!   screen modules.
//! * **Engine.** Screens talk to the worker through [`App::send`] (a [`Request`]); results come
//!   back through [`App::on_event`], which already stores log lines in `app.logs.lines` and
//!   inspect data in `app.inspect`. Entering Details, Logs or Config sends `Inspect`; entering
//!   Logs also starts `Logs { follow: true }`, leaving it sends `StopLogs`.
//! * **Messages.** Warnings and errors from the engine are kept in `app.messages` (newest last,
//!   capped) for the Diagnostics screen; the newest is also on the footer status line.
//! * **Operations.** A screen asks for an operation with [`App::request_op`]; planning,
//!   the confirmation dialog, direct execution and privileged execution are handled here.
//! * **Rendering.** `render` is pure and uses [`crate::ui`] helpers for badges and theme.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant, SystemTime};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use runkit_core::{
    Config, Engine, EscKind, Escalator, Event, FileEntry, FileView, Filter, Inspect, LogOrigin,
    LogPager, Operation, PLAN_TTL, Paths, Plan, Request, RunState, Scope, Service, ServiceId,
    Snapshot, display_safe, search,
};

use crate::ui;
use crate::ui::snapshots::SnapshotsState;
use crate::xbps::XbpsState;

/// Status-line messages disappear after this long.
const STATUS_TTL: Duration = Duration::from_secs(5);
/// Keys are ignored this long after the dialog opens, so type-ahead cannot confirm it.
const CONFIRM_GUARD: Duration = Duration::from_millis(300);
const MESSAGES_MAX: usize = 200;
/// Screens reachable with Tab and the digits (all but Help).
const TABS: usize = Screen::ALL.len() - 1;
const LOG_LINES_MAX: usize = 10_000;

/// Filters in display order; the default is `SystemEnabled`.
pub const FILTERS: [Filter; 7] = [
    Filter::All,
    Filter::SystemEnabled,
    Filter::UserEnabled,
    Filter::Available,
    Filter::Running,
    Filter::Stopped,
    Filter::Problems,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Services,
    Details,
    Logs,
    Config,
    Diagnostics,
    Settings,
    Xbps,
    Snapshots,
    Help,
}

impl Screen {
    /// Screens in tab order. Help is last and reached with `?`.
    pub const ALL: [Screen; 10] = [
        Screen::Dashboard,
        Screen::Services,
        Screen::Details,
        Screen::Logs,
        Screen::Config,
        Screen::Diagnostics,
        Screen::Settings,
        Screen::Xbps,
        Screen::Snapshots,
        Screen::Help,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Screen::Dashboard => "Dashboard",
            Screen::Services => "Services",
            Screen::Details => "Details",
            Screen::Logs => "Logs",
            Screen::Config => "Config",
            Screen::Diagnostics => "Diagnostics",
            Screen::Settings => "Settings",
            Screen::Xbps => "xbps-src",
            Screen::Snapshots => "Snapshots",
            Screen::Help => "Help",
        }
    }

    /// Title for narrow terminals, so all tabs fit 80 columns.
    pub fn short_title(self) -> &'static str {
        match self {
            Screen::Dashboard => "Dash",
            Screen::Diagnostics => "Diag",
            Screen::Settings => "Prefs",
            Screen::Xbps => "Xbps",
            Screen::Snapshots => "Snap",
            _ => self.title(),
        }
    }

    /// Needs a target service (and an inspect round trip).
    fn needs_target(self) -> bool {
        matches!(self, Screen::Details | Screen::Logs | Screen::Config)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub level: Level,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Scope,
    Enabled,
    State,
    Pid,
    Uptime,
}

impl SortKey {
    const ALL: [SortKey; 6] = [
        SortKey::Name,
        SortKey::Scope,
        SortKey::Enabled,
        SortKey::State,
        SortKey::Pid,
        SortKey::Uptime,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Scope => "scope",
            SortKey::Enabled => "enabled",
            SortKey::State => "state",
            SortKey::Pid => "pid",
            SortKey::Uptime => "uptime",
        }
    }
}

/// An open confirmation dialog: the plan exactly as the engine returned it.
#[derive(Debug, Clone)]
pub struct Confirm {
    pub plan: Plan,
    /// What the user typed for a protected service.
    pub typed: String,
    pub scroll: u16,
    pub opened: Instant,
    /// Set by the last draw: how far the body can scroll.
    pub max_scroll: Cell<u16>,
}

#[derive(Debug, Clone, Default)]
pub struct LogsState {
    pub target: Option<ServiceId>,
    /// Display-safe lines as delivered (timestamp prefix included), oldest first.
    pub lines: Vec<String>,
    /// Set for a service without a log of its own.
    pub origin: Option<LogOrigin>,
    /// Which page of older lines is shown, if any.
    pub pager: LogPager,
    pub paused: bool,
    /// While paused, only `lines[..frozen]` is shown.
    pub frozen: usize,
    /// Lines scrolled up from the end.
    pub scroll: usize,
    /// Rows of the lowest shown line that are below the view: long lines are wrapped.
    pub sub: usize,
    pub search: String,
    /// The search box has focus; the screen must consume every key.
    pub editing: bool,
    /// Index into `lines` of the match the last `n`/`N` centred; forgotten when the view moves.
    pub last_hit: Option<usize>,
}

impl LogsState {
    /// The lines the viewer shows: frozen while paused.
    pub fn visible(&self) -> &[String] {
        let end = if self.paused {
            self.frozen.min(self.lines.len())
        } else {
            self.lines.len()
        };
        &self.lines[..end]
    }

    pub fn toggle_pause(&mut self) {
        // what arrived while paused is below a scrolled view, which stays where it is
        if self.paused && (self.scroll > 0 || self.sub > 0) {
            self.scroll += self.lines.len().saturating_sub(self.frozen);
        }
        self.paused = !self.paused;
        self.frozen = self.lines.len();
    }

    fn clear(&mut self, target: Option<ServiceId>) {
        *self = LogsState {
            target,
            ..LogsState::default()
        };
    }
}

/// The Config screen: the files the engine listed for the target and the ones it has read.
#[derive(Debug, Clone, Default)]
pub struct ConfigState {
    pub entries: Vec<FileEntry>,
    /// The engine answered `ListFiles` for the target.
    pub listed: bool,
    /// Index into `entries`.
    pub selected: usize,
    pub scroll: u16,
    /// `ReadFile` answers by `rel`; absent while the read is in flight.
    pub views: HashMap<String, Result<FileView, String>>,
    requested: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DiagnosticsState {
    pub scroll: u16,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsState {
    pub selected: usize,
    /// The text box of the row being edited; the screen must consume every key while `Some`.
    pub edit: Option<String>,
    /// Outcome of the last save, shown until the next edit.
    pub feedback: Option<Message>,
}

pub struct App {
    tx: Sender<Request>,
    pub paths: Paths,
    pub cfg: Config,
    snap: Option<Arc<Snapshot>>,
    pub screen: Screen,
    previous: Screen,
    pub filter: Filter,
    pub search: String,
    /// Search box has focus on the Services screen.
    pub searching: bool,
    pub sort: SortKey,
    pub sort_desc: bool,
    /// Indices into the snapshot's services after filter, search and sort.
    pub visible: Vec<usize>,
    pub cursor: usize,
    pub selected: HashSet<ServiceId>,
    /// The service Details, Logs and Config show.
    pub target: Option<ServiceId>,
    pub inspect: Option<Inspect>,
    pub confirm: Option<Confirm>,
    /// Waiting for `Event::Planned`.
    pending: Option<Vec<(ServiceId, Operation)>>,
    /// A plan whose script the main loop must run through the escalator.
    script_job: Option<Plan>,
    pub status: Option<Message>,
    status_at: Option<Instant>,
    /// A plan whose direct steps are still running: its script waits for `DirectDone` so a
    /// privileged step never races a direct one for the same service.
    script_wait: Option<Plan>,
    pub confirm_guard: Duration,
    /// Escalator forced by `--escalate` or `RUNKIT_ESCALATE`: never written to the config file.
    pub esc_override: Option<EscKind>,
    /// Started with `--config`: the file `Config::save` writes is not the one in use.
    pub config_override: bool,
    /// `NO_COLOR` is set: the frame is drawn without colours (modifiers such as reverse video
    /// stay). crossterm answers every colour change with a bare `ESC[m` there, which also
    /// switches off reverse, bold and dim, so colours are removed before the terminal sees them.
    pub no_color: bool,
    /// Body size of the last frame, for wrapping and page sizes outside `render`.
    pub view: Cell<(u16, u16)>,
    pub messages: Vec<Message>,
    pub quit: bool,
    pub logs: LogsState,
    pub config: ConfigState,
    pub diagnostics: DiagnosticsState,
    pub settings: SettingsState,
    pub xbps: XbpsState,
    /// Read when Diagnostics opens: it walks `/proc`.
    pub outdated: Vec<runkit_core::outdated::Outdated>,
    pub snapshots: SnapshotsState,
    pub help_scroll: u16,
    pub details_scroll: u16,
}

impl App {
    pub fn new(tx: Sender<Request>, paths: Paths, cfg: Config) -> App {
        let xbps = XbpsState::new(&paths);
        App {
            tx,
            paths,
            cfg,
            snap: None,
            screen: Screen::Services,
            previous: Screen::Services,
            filter: Filter::SystemEnabled,
            search: String::new(),
            searching: false,
            sort: SortKey::Name,
            sort_desc: false,
            visible: Vec::new(),
            cursor: 0,
            selected: HashSet::new(),
            target: None,
            inspect: None,
            confirm: None,
            pending: None,
            script_job: None,
            status: None,
            status_at: None,
            script_wait: None,
            confirm_guard: CONFIRM_GUARD,
            esc_override: None,
            config_override: false,
            no_color: false,
            view: Cell::new((80, 20)),
            messages: Vec::new(),
            quit: false,
            logs: LogsState::default(),
            config: ConfigState::default(),
            diagnostics: DiagnosticsState::default(),
            xbps,
            settings: SettingsState::default(),
            outdated: vec![],
            snapshots: SnapshotsState::default(),
            help_scroll: 0,
            details_scroll: 0,
        }
    }

    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snap.as_deref()
    }

    pub fn services(&self) -> &[Service] {
        self.snapshot().map_or(&[], |s| &s.services)
    }

    pub fn service(&self, id: &ServiceId) -> Option<&Service> {
        self.services().iter().find(|s| &s.id == id)
    }

    pub fn target_service(&self) -> Option<&Service> {
        self.target.as_ref().and_then(|id| self.service(id))
    }

    /// The service under the list cursor.
    pub fn cursor_service(&self) -> Option<&Service> {
        self.visible
            .get(self.cursor)
            .and_then(|&i| self.services().get(i))
    }

    /// "Now" for uptimes: the snapshot time, so a frame is a pure function of the state.
    pub fn now(&self) -> SystemTime {
        self.snapshot()
            .map_or(SystemTime::UNIX_EPOCH, |s| s.taken_at)
    }

    pub fn escalator(&self) -> Option<&Escalator> {
        self.snapshot().and_then(|s| s.escalator.as_ref())
    }

    pub fn send(&self, req: Request) {
        if self.tx.send(req).is_err() {
            tracing::error!("engine is gone");
        }
    }

    pub fn set_status(&mut self, level: Level, text: &str) {
        let text = display_safe(text).into_owned();
        self.status = Some(Message { level, text });
        self.status_at = Some(Instant::now());
    }

    /// Drops a status message that has been shown long enough; called every loop turn.
    pub fn tick(&mut self) {
        if self.status_at.is_some_and(|t| t.elapsed() > STATUS_TTL) {
            self.status = None;
            self.status_at = None;
        }
        self.xbps.poll();
        self.drain_xbps_notice();
    }

    /// Moves the xbps-src screen's message to the status line (and the Diagnostics list).
    pub fn drain_xbps_notice(&mut self) {
        if let Some((level, text)) = self.xbps.notice.take() {
            self.note(level, &text);
        }
    }

    /// The engine's answer to `Reconfigure` is a snapshot; the file part of a settings change is
    /// done by the caller. Applies `cfg` as the effective configuration.
    pub fn apply_config(&mut self, cfg: Config) {
        self.cfg = cfg.clone();
        self.send(Request::Reconfigure(cfg));
    }

    pub fn note(&mut self, level: Level, text: &str) {
        self.set_status(level, text);
        if let Some(m) = self.status.clone() {
            self.messages.push(m);
            if self.messages.len() > MESSAGES_MAX {
                self.messages.remove(0);
            }
        }
    }

    // ---- engine events -----------------------------------------------------------------------

    pub fn on_event(&mut self, ev: Event) {
        match ev {
            Event::Snapshot(s) => {
                let keep = self.cursor_service().map(|s| s.id.clone());
                self.snap = Some(s);
                self.rebuild_keeping(keep);
            }
            Event::Planned(Ok(plan)) => {
                if self.pending.take().is_some() {
                    self.status = None;
                    self.confirm = Some(Confirm {
                        plan,
                        typed: String::new(),
                        scroll: 0,
                        opened: Instant::now(),
                        max_scroll: Cell::new(0),
                    });
                }
            }
            Event::Planned(Err(e)) => {
                self.pending = None;
                let text = runkit_core::plan_error_text(&e);
                // the refusal says what to press: keep the whole line for it
                let text = match e {
                    runkit_core::PlanError::NotSupervised(_)
                    | runkit_core::PlanError::NotInRunlevel { .. } => text,
                    _ => format!("cannot plan: {text}"),
                };
                self.note(Level::Error, &text);
            }
            Event::DirectDone(results) => {
                let ok = results.iter().all(|(_, r)| r.is_ok());
                self.direct_done(&results);
                if let Some(plan) = self.script_wait.take() {
                    if ok {
                        self.script_job = Some(plan);
                    } else {
                        self.note(
                            Level::Error,
                            "a direct step failed: the privileged steps were not run",
                        );
                    }
                }
            }
            Event::Files { id, entries } => {
                if self.target.as_ref() == Some(&id) {
                    self.config.selected =
                        self.config.selected.min(entries.len().saturating_sub(1));
                    self.config.entries = entries;
                    self.config.listed = true;
                    self.read_selected_file();
                }
            }
            Event::FileRead { id, rel, result } => {
                if self.target.as_ref() == Some(&id) {
                    self.config.views.insert(rel, result);
                }
            }
            Event::Inspected(i) => {
                if self.target.as_ref() == Some(&i.service.id) {
                    self.inspect = Some(i);
                }
            }
            Event::LogLines { id, lines, reset } => {
                if self.logs.target.as_ref() == Some(&id) {
                    if reset {
                        self.logs.pager = LogPager::default();
                        self.logs.lines.clear();
                        self.logs.frozen = 0;
                        self.logs.last_hit = None;
                    }
                    // Keep a scrolled-up view stable while new lines arrive.
                    if !self.logs.paused && (self.logs.scroll > 0 || self.logs.sub > 0) {
                        self.logs.scroll += lines.len();
                    }
                    self.logs.lines.extend(lines);
                    let over = self.logs.lines.len().saturating_sub(LOG_LINES_MAX);
                    if over > 0 {
                        self.logs.lines.drain(..over);
                        self.logs.frozen = self.logs.frozen.saturating_sub(over);
                        self.logs.last_hit = self.logs.last_hit.and_then(|h| h.checked_sub(over));
                    }
                }
            }
            Event::LogPage { id, page } => {
                if self.logs.target.as_ref() == Some(&id) && self.logs.pager.accept(&page) {
                    let logs = &mut self.logs;
                    logs.lines = page.lines;
                    (logs.scroll, logs.sub, logs.frozen) = (0, 0, 0);
                    (logs.paused, logs.last_hit) = (false, None);
                }
            }
            Event::LogOrigin { id, origin } => {
                if self.logs.target.as_ref() == Some(&id) {
                    self.logs.origin = Some(origin);
                }
            }
            Event::Warning(w) => self.note(Level::Warn, &w),
            Event::Error(e) => {
                if self.script_wait.take().is_some() {
                    self.note(Level::Error, "the privileged steps were not run");
                }
                self.note(Level::Error, &e);
            }
            Event::Stopped => {
                self.script_wait = None;
                self.note(Level::Error, "the engine worker stopped");
            }
        }
    }

    fn direct_done(&mut self, results: &[(ServiceId, Result<(), String>)]) {
        let failed: Vec<String> = results
            .iter()
            .filter_map(|(id, r)| {
                r.as_ref()
                    .err()
                    .map(|e| format!("{}: {e}", display_safe(&id.name)))
            })
            .collect();
        for f in &failed {
            self.note(Level::Error, f);
        }
        if failed.is_empty() && !results.is_empty() {
            self.set_status(
                Level::Info,
                &format!("done ({} step results)", results.len()),
            );
        }
    }

    /// Recomputes the visible rows, keeping the cursor on the same service when it is still there.
    pub fn rebuild(&mut self) {
        let keep = self.cursor_service().map(|s| s.id.clone());
        self.rebuild_keeping(keep);
    }

    fn rebuild_keeping(&mut self, keep: Option<ServiceId>) {
        let Some(snap) = self.snap.clone() else {
            return;
        };
        let services = &snap.services;
        let mut rows: Vec<usize> = (0..services.len())
            .filter(|&i| self.filter.matches(&services[i]) && search(&services[i], &self.search))
            .collect();
        let (key, desc, now) = (self.sort, self.sort_desc, snap.taken_at);
        rows.sort_by(|&a, &b| {
            let ord = compare(key, &services[a], &services[b], now)
                .then_with(|| services[a].id.name.cmp(&services[b].id.name));
            if desc { ord.reverse() } else { ord }
        });
        let at = keep.and_then(|id| rows.iter().position(|&i| services[i].id == id));
        let existing: HashSet<&ServiceId> = services.iter().map(|s| &s.id).collect();
        self.selected.retain(|id| existing.contains(id));
        self.cursor = at.unwrap_or(self.cursor.min(rows.len().saturating_sub(1)));
        self.visible = rows;
    }

    // ---- navigation --------------------------------------------------------------------------

    pub fn move_cursor(&mut self, by: isize) {
        let last = self.visible.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(by).min(last);
    }

    pub fn cycle_filter(&mut self, forward: bool) {
        let at = FILTERS.iter().position(|f| *f == self.filter).unwrap_or(0);
        let n = FILTERS.len();
        self.filter = FILTERS[(at + if forward { 1 } else { n - 1 }) % n];
        self.rebuild();
    }

    pub fn cycle_sort(&mut self) {
        let at = SortKey::ALL
            .iter()
            .position(|k| *k == self.sort)
            .unwrap_or(0);
        self.sort = SortKey::ALL[(at + 1) % SortKey::ALL.len()];
        self.rebuild();
    }

    /// Switches screen. Details, Logs and Config need a target: from the Services screen it is
    /// the row under the cursor, elsewhere the current one.
    pub fn goto(&mut self, screen: Screen) {
        if screen == self.screen {
            return;
        }
        if screen == Screen::Diagnostics {
            self.outdated = runkit_core::outdated::outdated(&self.paths);
        }
        if self.screen == Screen::Services && screen.needs_target() {
            let Some(s) = self.cursor_service() else {
                self.set_status(Level::Warn, "no service selected");
                return;
            };
            self.target = Some(s.id.clone());
        }
        if screen == Screen::Details {
            self.details_scroll = 0;
        }
        if screen.needs_target() {
            let Some(id) = self.target.clone() else {
                self.set_status(Level::Warn, "select a service in the list first");
                return;
            };
            if self.inspect.as_ref().is_some_and(|i| i.service.id != id) {
                self.inspect = None;
            }
            self.send(Request::Inspect(id.clone()));
            if screen == Screen::Logs {
                self.logs.clear(Some(id.clone()));
                self.send(Request::Logs {
                    id: id.clone(),
                    follow: true,
                });
            }
            if screen == Screen::Config {
                self.config = ConfigState::default();
                self.send(Request::ListFiles(id));
            }
        }
        if self.screen == Screen::Logs {
            self.send(Request::StopLogs);
        }
        if screen == Screen::Xbps && !self.xbps.loaded {
            self.xbps.refresh();
        }
        if screen == Screen::Snapshots {
            ui::snapshots::enter(self);
        }
        if screen == Screen::Help {
            self.previous = self.screen;
        }
        self.status = None;
        self.screen = screen;
    }

    /// Asks for the text of the selected Config file unless it was already asked for.
    pub fn read_selected_file(&mut self) {
        let (Some(id), Some(e)) = (
            self.target.clone(),
            self.config.entries.get(self.config.selected),
        ) else {
            return;
        };
        let rel = e.rel.clone();
        if self.config.requested.insert(rel.clone()) {
            self.send(Request::ReadFile { id, rel });
        }
    }

    /// Re-lists and re-reads the Config files.
    pub fn reload_files(&mut self) {
        let Some(id) = self.target.clone() else {
            return;
        };
        self.config.views.clear();
        self.config.requested.clear();
        self.send(Request::ListFiles(id));
    }

    fn cycle_screen(&mut self, forward: bool) {
        let tabs = &Screen::ALL[..TABS];
        let at = tabs.iter().position(|s| *s == self.screen).unwrap_or(0);
        self.goto(tabs[(at + if forward { 1 } else { TABS - 1 }) % TABS]);
    }

    fn back(&mut self) {
        match self.screen {
            Screen::Help => self.goto(self.previous),
            Screen::Services => {}
            Screen::Dashboard => self.goto(Screen::Services),
            _ => self.goto(Screen::Services),
        }
    }

    // ---- keys --------------------------------------------------------------------------------

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if let Some(c) = &self.confirm {
            if c.opened.elapsed() >= self.confirm_guard {
                ui::confirm::handle_key(self, key);
            }
            return;
        }
        let consumed = match self.screen {
            Screen::Dashboard => ui::dashboard::handle_key(self, key),
            Screen::Services => ui::list::handle_key(self, key),
            Screen::Details => ui::detail::handle_key(self, key),
            Screen::Logs => ui::logs::handle_key(self, key),
            Screen::Config => ui::config::handle_key(self, key),
            Screen::Diagnostics => ui::diagnostics::handle_key(self, key),
            Screen::Settings => ui::settings::handle_key(self, key),
            Screen::Xbps => ui::xbps::handle_key(self, key),
            Screen::Snapshots => ui::snapshots::handle_key(self, key),
            Screen::Help => ui::help::handle_key(self, key),
        };
        if !consumed {
            self.global_key(key);
        }
    }

    fn global_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => self.goto(Screen::Help),
            KeyCode::Char('r') => {
                self.send(Request::Refresh);
                if self.screen == Screen::Config {
                    self.reload_files();
                }
                self.set_status(Level::Info, "refreshing");
            }
            KeyCode::Tab => self.cycle_screen(true),
            KeyCode::BackTab => self.cycle_screen(false),
            KeyCode::Esc => self.back(),
            KeyCode::Char(c @ '1'..='9') => {
                self.goto(Screen::ALL[usize::from(c as u8 - b'1')]);
            }
            _ => {}
        }
    }

    // ---- operations --------------------------------------------------------------------------

    /// The services an operation key acts on: the selection, else the cursor row, else the
    /// target on the other screens.
    fn op_targets(&self) -> Vec<ServiceId> {
        if self.screen != Screen::Services {
            return self.target.iter().cloned().collect();
        }
        if self.selected.is_empty() {
            return self
                .cursor_service()
                .map(|s| s.id.clone())
                .into_iter()
                .collect();
        }
        self.visible
            .iter()
            .map(|&i| &self.services()[i].id)
            .filter(|id| self.selected.contains(id))
            .cloned()
            .collect()
    }

    /// Asks the engine for a plan; the confirmation dialog opens when it arrives.
    pub fn request_op(&mut self, op: Operation) {
        let request: Vec<_> = self
            .op_targets()
            .into_iter()
            .map(|id| (id, op.clone()))
            .collect();
        self.plan(request);
    }

    fn plan(&mut self, request: Vec<(ServiceId, Operation)>) {
        if request.is_empty() {
            self.set_status(Level::Warn, "no service selected");
            return;
        }
        if self.script_wait.is_some() {
            self.set_status(Level::Warn, "wait: the previous steps are still running");
            return;
        }
        self.set_status(Level::Info, "planning...");
        self.pending = Some(request.clone());
        self.send(Request::Plan(request));
    }

    /// Enter in the dialog: runs the plan, or refuses/re-plans it.
    pub fn confirm_accept(&mut self) {
        let Some(c) = self.confirm.take() else { return };
        if let Some(name) = &c.plan.needs_typed_confirm
            && &c.typed != name
        {
            self.confirm = Some(c);
            self.set_status(Level::Warn, "type the text exactly to confirm");
            return;
        }
        if c.plan.created_at.elapsed() > PLAN_TTL {
            self.plan(c.plan.request);
            self.set_status(Level::Warn, "the plan expired: review the new one");
            return;
        }
        let plan = c.plan;
        self.set_status(Level::Info, "running...");
        if self.snapshots.action.is_some() {
            // Not about services: the engine has nothing to record or settle.
            self.script_job = Some(plan);
            return;
        }
        // Always sent: it records the plan (and script nonce) the engine settles against.
        self.send(Request::RunDirect(plan.clone()));
        if plan.script.is_some() {
            if plan.direct.is_empty() {
                self.script_job = Some(plan);
            } else {
                self.script_wait = Some(plan);
            }
        }
        self.selected.clear();
    }

    pub fn confirm_cancel(&mut self) {
        self.confirm = None;
        self.snapshots.action = None;
        self.set_status(Level::Info, "cancelled, nothing was changed");
    }

    /// The plan whose script the main loop must run now, outside the UI.
    pub fn take_script_job(&mut self) -> Option<Plan> {
        self.script_job.take()
    }

    /// After the escalator finished: tell the engine and show the outcome.
    pub fn script_done(&mut self, plan: &Plan, summary: &str, ok: bool, overlay: Option<String>) {
        let ids = plan.request.iter().map(|(id, _)| id.clone()).collect();
        self.send(Request::Executed(ids, overlay));
        let level = if ok { Level::Info } else { Level::Error };
        self.note(level, summary);
    }

    /// Shuts the worker down; called once when the loop ends.
    pub fn shutdown(engine: Engine) {
        engine.shutdown(Duration::from_secs(2));
    }
}

fn compare(key: SortKey, a: &Service, b: &Service, now: SystemTime) -> std::cmp::Ordering {
    let scope = |s: &Service| matches!(s.id.scope, Scope::User { .. });
    let rank = |s: &Service| match s.run {
        RunState::Running { .. } => 0,
        RunState::Finishing { .. } => 1,
        RunState::Down { .. } => 2,
        RunState::Unsupervised => 3,
        RunState::Unknown(_) => 4,
    };
    let age = |s: &Service| since(&s.run).and_then(|t| now.duration_since(t).ok());
    match key {
        SortKey::Name => a.id.name.cmp(&b.id.name),
        SortKey::Scope => scope(a).cmp(&scope(b)),
        SortKey::Enabled => ui::is_enabled(b).cmp(&ui::is_enabled(a)),
        SortKey::State => rank(a).cmp(&rank(b)),
        SortKey::Pid => pid(&a.run).cmp(&pid(&b.run)),
        // Longest uptime first; services without one last.
        SortKey::Uptime => age(b).cmp(&age(a)),
    }
}

pub fn pid(run: &RunState) -> Option<u32> {
    run.pid()
}

pub fn since(run: &RunState) -> Option<SystemTime> {
    run.since()
}

#[cfg(test)]
pub(crate) mod testutil {
    //! Deterministic snapshots and apps for the tests.

    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    use runkit_core::{Enabled, Files, Link, Problem, Unknown};

    use super::*;

    pub const NOW: u64 = 1_000_000;

    fn at(secs_ago: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(NOW - secs_ago)
    }

    pub fn link() -> Link {
        Link::Symlink {
            target: PathBuf::from("/etc/sv/x"),
            dangling: false,
        }
    }

    pub fn svc(name: &str, run: RunState, enabled: bool) -> Service {
        Service {
            id: ServiceId {
                scope: Scope::System,
                name: name.into(),
            },
            dir: Some(PathBuf::from("/etc/sv").join(name)),
            control_path: Some(PathBuf::from("/var/service").join(name)),
            available: true,
            enabled: Enabled {
                default_rl: if enabled { link() } else { Link::Absent },
                active: if enabled { link() } else { Link::Absent },
                user: Link::Absent,
                other: vec![],
            },
            admin_down: false,
            files: Files::default(),
            exec_files: vec![],
            untrusted: vec![],
            run,
            log: None,
            problems: vec![],
            needs_root: true,
            supervisor_hint: false,
            from_proc: false,
            log_from_proc: false,
            infra: false,
            protected: false,
            status_as_of: None,
            settling: false,
            description: None,
        }
    }

    pub fn running(pid: u32, secs: u64) -> RunState {
        RunState::Running {
            pid,
            since: at(secs),
            paused: false,
            want_up: true,
            got_term: false,
        }
    }

    pub fn snapshot() -> Snapshot {
        let mut sshd = svc("sshd", running(812, 93_784), true);
        sshd.protected = true;
        sshd.files.log = true;
        sshd.description =
            Some("OpenSSH secure shell daemon, with a rather long description".into());
        let mut crashy = svc("crashy", running(4021, 3), true);
        crashy.problems = vec![Problem::CrashLoop];
        let mut user = svc("pipewire", running(2210, 600), true);
        user.id.scope = Scope::User {
            svdir: PathBuf::from("/home/user/service"),
        };
        user.enabled.default_rl = Link::Absent;
        user.enabled.user = link();
        let mut weird = svc(
            "wei\x1b[31mrd",
            RunState::Unknown(Unknown::NoPermission),
            true,
        );
        weird.needs_root = true;
        Snapshot {
            services: vec![
                {
                    let mut c = svc("chronyd", running(655, 45), true);
                    c.description = Some("NTP client/server".into());
                    c
                },
                svc(
                    "cupsd",
                    RunState::Down {
                        since: at(120),
                        want_up: false,
                    },
                    true,
                ),
                sshd,
                crashy,
                svc("bluetoothd", RunState::Unsupervised, false),
                user,
                weird,
            ],
            active_runlevel: Some("default".into()),
            runlevels: vec!["default".into(), "single".into()],
            user_svdirs: vec![(PathBuf::from("/home/user/service"), true)],
            escalator: None,
            generation: 1,
            taken_at: SystemTime::UNIX_EPOCH + Duration::from_secs(NOW),
            procs_hidden: false,
        }
    }

    pub fn app() -> (App, Receiver<Request>) {
        let (tx, rx) = channel();
        let paths = Paths::with_env(
            std::path::Path::new("/tmp/runkit-test-root"),
            Some("/home/user"),
            None,
            None,
        );
        let cfg = Config::defaults(&paths.home);
        let mut app = App::new(tx, paths, cfg);
        app.confirm_guard = Duration::ZERO;
        app.on_event(Event::Snapshot(Arc::new(snapshot())));
        (app, rx)
    }

    pub fn plan_for(id: &ServiceId, op: Operation) -> Plan {
        Plan {
            request: vec![(id.clone(), op)],
            direct: vec![],
            script: None,
            warnings: vec![],
            needs_typed_confirm: None,
            generation: 1,
            created_at: Instant::now(),
        }
    }
}

#[cfg(test)]
mod tests {
    use runkit_core::{PlanError, Script};

    use super::testutil::*;
    use super::*;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn press(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.handle_key(key(c));
        }
    }

    fn names(app: &App) -> Vec<String> {
        app.visible
            .iter()
            .map(|&i| app.services()[i].id.name.clone())
            .collect()
    }

    #[test]
    fn default_filter_is_system_enabled() {
        let (app, _rx) = app();
        assert_eq!(app.filter, Filter::SystemEnabled);
        let n = names(&app);
        assert!(n.contains(&"sshd".to_string()));
        assert!(!n.contains(&"pipewire".to_string()));
        assert!(!n.contains(&"bluetoothd".to_string()));
    }

    #[test]
    fn filters_cycle_in_order_and_combine_with_search() {
        let (mut app, _rx) = app();
        press(&mut app, "f");
        assert_eq!(app.filter, Filter::UserEnabled);
        assert_eq!(names(&app), ["pipewire"]);
        press(&mut app, "F");
        press(&mut app, "/");
        assert!(app.searching);
        press(&mut app, "cr");
        assert_eq!(names(&app), ["crashy"]);
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(!app.searching);
        assert_eq!(app.search, "cr");
        // Esc leaves search mode and clears nothing once accepted; clearing is Esc while typing.
        press(&mut app, "/");
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.search.is_empty());
        assert_eq!(names(&app).len(), 5);
    }

    #[test]
    fn sorting_cycles_and_reverses() {
        let (mut app, _rx) = app();
        assert_eq!(names(&app)[0], "chronyd");
        press(&mut app, "S");
        assert_eq!(names(&app)[0].chars().next(), Some('w'));
        press(&mut app, "S");
        press(&mut app, "s");
        assert_eq!(app.sort, SortKey::Scope);
    }

    #[test]
    fn navigation_reaches_every_screen() {
        let (mut app, rx) = app();
        for (k, s) in [
            ('1', Screen::Dashboard),
            ('2', Screen::Services),
            ('6', Screen::Diagnostics),
            ('7', Screen::Settings),
            ('8', Screen::Xbps),
            ('?', Screen::Help),
        ] {
            press(&mut app, &k.to_string());
            assert_eq!(app.screen, s);
        }
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(app.screen, Screen::Xbps);
        press(&mut app, "2");
        press(&mut app, "3");
        assert_eq!(app.screen, Screen::Details);
        assert!(matches!(rx.try_recv(), Ok(Request::Inspect(_))));
        press(&mut app, "4");
        assert_eq!(app.screen, Screen::Logs);
        press(&mut app, "5");
        assert_eq!(app.screen, Screen::Config);
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(app.screen, Screen::Services);
        app.handle_key(KeyEvent::from(KeyCode::Tab));
        assert_eq!(app.screen, Screen::Details);
        press(&mut app, "q");
        assert!(app.quit);
    }

    #[test]
    fn leaving_logs_stops_the_tail() {
        let (mut app, rx) = app();
        press(&mut app, "l");
        assert_eq!(app.screen, Screen::Logs);
        press(&mut app, "1");
        let reqs: Vec<_> = rx.try_iter().collect();
        assert!(
            reqs.iter()
                .any(|r| matches!(r, Request::Logs { follow: true, .. }))
        );
        assert!(matches!(reqs.last(), Some(Request::StopLogs)));
    }

    #[test]
    fn log_lines_are_kept_for_the_target_only() {
        let (mut app, _rx) = app();
        press(&mut app, "l");
        let id = app.logs.target.clone().unwrap();
        let other = ServiceId {
            scope: Scope::System,
            name: "other".into(),
        };
        app.on_event(Event::LogLines {
            id: other,
            lines: vec!["x".into()],
            reset: false,
        });
        app.on_event(Event::LogLines {
            id,
            lines: vec!["a".into(), "b".into()],
            reset: false,
        });
        assert_eq!(app.logs.lines, ["a", "b"]);
        app.logs.toggle_pause();
        app.logs.lines.push("c".into());
        assert_eq!(app.logs.visible(), ["a", "b"]);
    }

    #[test]
    fn operation_flows_through_plan_and_confirm() {
        let (mut app, rx) = app();
        let id = app.cursor_service().unwrap().id.clone();
        press(&mut app, "R");
        let Ok(Request::Plan(req)) = rx.try_recv() else {
            panic!("expected a plan request")
        };
        assert_eq!(req, vec![(id.clone(), Operation::Restart)]);
        app.on_event(Event::Planned(Ok(plan_for(&id, Operation::Restart))));
        assert!(app.confirm.is_some());
        press(&mut app, "n");
        assert!(app.confirm.is_none());
        assert!(rx.try_recv().is_err());
        // A plan nobody asked for is ignored.
        app.on_event(Event::Planned(Ok(plan_for(&id, Operation::Stop))));
        assert!(app.confirm.is_none());
    }

    #[test]
    fn confirm_runs_direct_and_queues_script() {
        let (mut app, rx) = app();
        let id = app.cursor_service().unwrap().id.clone();
        press(&mut app, "d");
        let _ = rx.try_recv();
        let mut plan = plan_for(&id, Operation::Stop);
        plan.script = Some(Script {
            text: "echo".into(),
            nonce: "0".repeat(32),
            steps: vec!["stop".into()],
            actions: vec![],
        });
        app.on_event(Event::Planned(Ok(plan)));
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(rx.try_recv(), Ok(Request::RunDirect(_))));
        let job = app.take_script_job().expect("script queued");
        app.script_done(&job, "ok", true, None);
        assert!(matches!(rx.try_recv(), Ok(Request::Executed(..))));
    }

    #[test]
    fn protected_service_needs_the_typed_name() {
        let (mut app, rx) = app();
        press(&mut app, "jjjd");
        assert_eq!(app.cursor_service().unwrap().id.name, "sshd");
        let id = app.cursor_service().unwrap().id.clone();
        let _ = rx.try_iter().count();
        let mut plan = plan_for(&id, Operation::Stop);
        plan.needs_typed_confirm = Some("sshd".into());
        app.on_event(Event::Planned(Ok(plan)));
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.confirm.is_some(), "refused without the name");
        press(&mut app, "sshd");
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.confirm.is_none());
        assert!(matches!(rx.try_recv(), Ok(Request::RunDirect(_))));
    }

    #[test]
    fn plan_errors_become_status_and_selection_is_safe() {
        let (mut app, rx) = app();
        press(&mut app, " ");
        assert_eq!(app.selected.len(), 1);
        press(&mut app, "jjj ");
        assert_eq!(
            app.selected.len(),
            1,
            "a protected service is not selectable"
        );
        assert_eq!(app.status.as_ref().unwrap().level, Level::Warn);
        press(&mut app, "u");
        assert!(matches!(rx.try_recv(), Ok(Request::Plan(r)) if r.len() == 1));
        app.on_event(Event::Planned(Err(PlanError::NoEscalator)));
        assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.selected.is_empty());
    }

    #[test]
    fn the_not_enabled_refusal_is_readable_at_80_columns() {
        let (mut app, _rx) = app();
        press(&mut app, "u");
        app.on_event(Event::Planned(Err(PlanError::NotSupervised(
            "docker".into(),
        ))));
        let m = app.status.as_ref().unwrap();
        assert_eq!(m.level, Level::Error);
        // " ERROR: " leaves 71 cells: the way out must be among them
        let shown: String = m.text.chars().take(70).collect();
        assert!(
            shown.starts_with("docker is not enabled: enable it (e)"),
            "{shown}"
        );
    }

    #[test]
    fn untrusted_text_is_escaped_in_status() {
        let (mut app, _rx) = app();
        app.on_event(Event::Error("bad \x1b[2J".into()));
        assert!(!app.status.as_ref().unwrap().text.contains('\x1b'));
    }

    #[test]
    fn real_engine_on_a_fixture_root() {
        use runkit_core::testkit::{FakeRunner, FixtureRoot};
        let mut fx = FixtureRoot::new();
        fx.available("alpha")
            .link("alpha", "default")
            .available("beta");
        let (paths, cfg) = (fx.paths(), Config::defaults(&fx.paths().home));
        let engine = runkit_core::spawn(cfg.clone(), paths.clone(), Arc::new(FakeRunner::new()));
        let mut app = App::new(engine.tx.clone(), paths, cfg);
        let wait = Duration::from_secs(5);
        while app.snapshot().is_none() {
            app.on_event(engine.rx.recv_timeout(wait).expect("first snapshot"));
        }
        assert_eq!(names(&app), ["alpha"]);
        press(&mut app, "ffffff");
        assert_eq!(app.filter, Filter::All);
        assert_eq!(names(&app), ["alpha", "beta"]);
        // A fixture root never gets a script (the core refuses escalation), only direct steps.
        press(&mut app, "u");
        loop {
            app.on_event(engine.rx.recv_timeout(wait).expect("plan result"));
            if app.confirm.is_some() || app.status.as_ref().is_some_and(|m| m.level == Level::Error)
            {
                break;
            }
        }
        assert!(app.confirm.as_ref().is_none_or(|c| c.plan.script.is_none()));
        engine.shutdown(wait);
    }

    #[test]
    fn a_script_waits_for_the_direct_steps_of_its_plan() {
        let (mut app, rx) = app();
        let id = app.cursor_service().unwrap().id.clone();
        press(&mut app, "d");
        let _ = rx.try_recv();
        let mut plan = plan_for(&id, Operation::Stop);
        plan.direct = vec![(
            id.clone(),
            runkit_core::DirectStep::DownFile {
                dir: "/etc/sv/x".into(),
                present: true,
            },
        )];
        plan.script = Some(Script {
            text: "echo".into(),
            nonce: "0".repeat(32),
            steps: vec!["kill".into()],
            actions: vec![],
        });
        app.on_event(Event::Planned(Ok(plan)));
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(rx.try_recv(), Ok(Request::RunDirect(_))));
        assert!(
            app.take_script_job().is_none(),
            "not before the direct steps finished"
        );
        // Nothing else can be planned meanwhile.
        press(&mut app, "u");
        assert!(rx.try_recv().is_err());
        app.on_event(Event::DirectDone(vec![(id.clone(), Ok(()))]));
        assert!(app.take_script_job().is_some());
    }

    #[test]
    fn a_failed_direct_step_or_a_stale_plan_cancels_the_script() {
        for ev in [
            Event::DirectDone(vec![(
                ServiceId {
                    scope: Scope::System,
                    name: "x".into(),
                },
                Err("boom".into()),
            )]),
            Event::Error("plan is stale".into()),
        ] {
            let (mut app, rx) = app();
            let id = app.cursor_service().unwrap().id.clone();
            press(&mut app, "d");
            let _ = rx.try_recv();
            let mut plan = plan_for(&id, Operation::Stop);
            plan.direct = vec![(
                id.clone(),
                runkit_core::DirectStep::Unlink { link: "/x".into() },
            )];
            plan.script = Some(Script {
                text: "echo".into(),
                nonce: "0".repeat(32),
                steps: vec!["s".into()],
                actions: vec![],
            });
            app.on_event(Event::Planned(Ok(plan)));
            app.handle_key(KeyEvent::from(KeyCode::Enter));
            app.on_event(ev);
            assert!(app.take_script_job().is_none());
            assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
        }
    }

    #[test]
    fn keys_right_after_the_dialog_opens_are_ignored() {
        let (mut app, _rx) = app();
        app.confirm_guard = Duration::from_secs(60);
        let id = app.cursor_service().unwrap().id.clone();
        press(&mut app, "d");
        app.on_event(Event::Planned(Ok(plan_for(&id, Operation::Stop))));
        press(&mut app, "y");
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.confirm.is_some(), "type-ahead did not confirm");
        app.confirm_guard = Duration::ZERO;
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.confirm.is_none());
    }

    #[test]
    fn status_messages_expire_and_clear_on_screen_change() {
        let (mut app, _rx) = app();
        app.set_status(Level::Info, "hello");
        app.tick();
        assert!(app.status.is_some());
        app.status_at = Some(Instant::now() - Duration::from_secs(6));
        app.tick();
        assert!(app.status.is_none());
        app.set_status(Level::Info, "again");
        press(&mut app, "1");
        assert!(app.status.is_none());
    }

    #[test]
    fn esc_clears_the_search_then_the_selection() {
        let (mut app, _rx) = app();
        press(&mut app, " /cr");
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(names(&app), ["crashy"]);
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.search.is_empty() && names(&app).len() > 1);
        assert!(!app.selected.is_empty());
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.selected.is_empty());
        // Ctrl-U empties the box while typing and does not type a "u".
        press(&mut app, "/ab");
        app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert!(app.searching && app.search.is_empty());
    }

    #[test]
    fn actions_on_an_empty_list_do_nothing() {
        let (mut app, rx) = app();
        press(&mut app, "/zzzz");
        app.handle_key(KeyEvent::from(KeyCode::Enter));
        assert!(app.visible.is_empty());
        for k in ["u", "d", "e", " ", "P"] {
            press(&mut app, k);
            assert_eq!(
                app.status.as_ref().unwrap().text,
                "no service selected",
                "{k}"
            );
            app.status = None;
        }
        for k in [KeyCode::Enter, KeyCode::Char('l'), KeyCode::Char('C')] {
            app.handle_key(KeyEvent::from(k));
            assert_eq!(app.screen, Screen::Services);
            assert_eq!(app.status.as_ref().unwrap().text, "no service selected");
        }
        assert!(rx.try_iter().all(|r| !matches!(r, Request::Plan(_))));
    }

    #[test]
    fn manual_refresh_sends_a_request() {
        let (mut app, rx) = app();
        press(&mut app, "r");
        assert!(matches!(rx.try_recv(), Ok(Request::Refresh)));
    }
}
