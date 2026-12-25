//! UI state, separate from rendering. Everything here is plain data and pure functions: engine
//! events go through [`apply`], user actions through the `GuiState` methods, and both return the
//! `Request`s the caller must send. No window, signal or thread is needed to test it.
//!
//! Privilege rule (docs/SECURITY.md section 7): the GUI never runs a script and never becomes
//! root. Every action is planned and confirmed first; privileged steps go to `runkit-helper` as a
//! [`Job`], or, when the helper cannot do them, the whole plan is refused with a notice.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use runkit_core::helper::{Action as Step, HelperOutcome, HelperReport, MAX_STEPS};
use runkit_core::snapshots::Action as SnapAction;
use runkit_core::{
    Config, Event, FileEntry, FileKind, FileView, Filter, Inspect, Link, LogOrigin, LogPager,
    Operation, PLAN_TTL, Paths, Plan, PlanError, Request, RunState, Scope, Service, ServiceId,
    Snapshot, Target, display_safe, op_name, parse_dirs, parse_poll, plan_error_text,
};

use crate::keys::{Action, key_for_op};
use crate::prefs::{self, Prefs};
use crate::snapshots::SnapState;
use crate::theme::{self, Accent, Mode, Theme};
use crate::xbps::XbpsState;

/// Input after the confirm dialog opens is ignored for this long (no accidental Enter).
pub const CONFIRM_GUARD: Duration = Duration::from_millis(300);
/// Persistent message log, like the TUI.
pub const MESSAGES_MAX: usize = 200;
/// Log lines kept in memory.
pub const LOG_LINES_MAX: usize = 10_000;
/// Toasts on screen at once.
pub const TOASTS_MAX: usize = 5;

/// The sidebar entries, digits 1 to 9 and 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Services,
    Details,
    Logs,
    Config,
    Diagnostics,
    Settings,
    Appearance,
    /// The xbps-src section; its sub-views are `xbps::Tab`s.
    Xbps,
    Snapshots,
}

impl Screen {
    pub const ALL: [Screen; 10] = [
        Screen::Dashboard,
        Screen::Services,
        Screen::Details,
        Screen::Logs,
        Screen::Config,
        Screen::Diagnostics,
        Screen::Settings,
        Screen::Appearance,
        Screen::Xbps,
        Screen::Snapshots,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Screen::Dashboard => "Dashboard",
            Screen::Services => "Services",
            Screen::Details => "Details",
            Screen::Logs => "Logs",
            Screen::Config => "Config",
            Screen::Diagnostics => "Diagnostics",
            Screen::Settings => "Settings",
            Screen::Appearance => "Appearance",
            Screen::Xbps => "xbps-src",
            Screen::Snapshots => "Snapshots",
        }
    }

    /// The key digit: `'1'..='9'`, then `'0'` as on the keyboard.
    pub fn digit(self) -> char {
        let i = Screen::ALL.iter().position(|s| *s == self).unwrap_or(0);
        char::from(b'0' + ((i + 1) % 10) as u8)
    }

    pub fn from_digit(c: char) -> Option<Screen> {
        Screen::ALL.iter().copied().find(|s| s.digit() == c)
    }

    /// Details, Logs and Config act on the selected service.
    pub fn needs_service(self) -> bool {
        matches!(self, Screen::Details | Screen::Logs | Screen::Config)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    /// Word shown next to the glyph, so level is never colour only.
    pub fn label(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warn => "warning",
            Level::Error => "error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub level: Level,
    pub text: String,
}

/// A transient copy of a message. The views dismiss info/warn after ~4 s; errors stay until closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub id: u64,
    pub level: Level,
    pub text: String,
}

/// The confirm dialog: every runnable plan goes through it.
#[derive(Debug)]
pub struct Confirm {
    pub plan: Plan,
    pub typed: String,
    pub opened: Instant,
}

/// Privileged steps the user confirmed, waiting for `app.rs` to hand them to the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub ops: Vec<(ServiceId, Operation)>,
    pub steps: Vec<Step>,
}

/// The helper is running (or the authorisation dialog is up).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    /// e.g. "enable docker" (display-safe).
    pub what: String,
    ids: Vec<ServiceId>,
    /// The reviewed step descriptions, step 1 first.
    steps: Vec<String>,
    /// Steps of the same plan that needed no administrator rights.
    direct: usize,
}

/// What the helper did, shown until closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub title: &'static str,
    pub summary: String,
    /// One line per privileged step.
    pub lines: Vec<String>,
}

/// A plan the GUI refuses because it needs privileges. Shown as a notice; nothing is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    /// e.g. "stop sshd" (display-safe).
    pub what: String,
    /// The TUI key that does the same action, if there is one.
    pub key: Option<char>,
}

#[derive(Debug, Default)]
pub struct LogsState {
    pub target: Option<ServiceId>,
    pub lines: Vec<String>,
    /// Lines received so far; the view keys its auto-scroll on it because `lines.len()` stops
    /// changing once the buffer is full.
    pub received: u64,
    pub following: bool,
    /// Set for a service without a log of its own.
    pub origin: Option<LogOrigin>,
    /// Which page of older lines is shown, if any.
    pub pager: LogPager,
}

/// Text of the settings fields, validated only when applied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsForm {
    pub poll: String,
    pub user_svdirs: String,
    pub user_available: String,
    pub error: Option<String>,
}

impl SettingsForm {
    pub fn from_config(cfg: &Config) -> SettingsForm {
        let join = |v: &[PathBuf]| {
            v.iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        SettingsForm {
            poll: cfg.poll_ms.to_string(),
            user_svdirs: join(&cfg.user_svdirs),
            user_available: join(&cfg.user_available),
            error: None,
        }
    }
}

/// Counts for the dashboard and the filter chips. Infrastructure services are never counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub running: usize,
    pub stopped: usize,
    pub problems: usize,
    pub system_enabled: usize,
    pub user_enabled: usize,
    /// The rest of `total`: in neither group (also disabled but still running).
    pub not_enabled: usize,
    /// Services whose state is unreadable without root: not in running/stopped.
    pub hidden_unknown: usize,
}

pub fn count(snap: &Snapshot, f: Filter) -> usize {
    snap.services
        .iter()
        .filter(|s| !s.infra && f.matches(s))
        .count()
}

pub fn counts(snap: &Snapshot) -> Counts {
    Counts {
        total: count(snap, Filter::All),
        running: count(snap, Filter::Running),
        stopped: count(snap, Filter::Stopped),
        problems: count(snap, Filter::Problems),
        system_enabled: count(snap, Filter::SystemEnabled),
        user_enabled: count(snap, Filter::UserEnabled),
        not_enabled: snap
            .services
            .iter()
            .filter(|s| {
                !s.infra && !Filter::SystemEnabled.matches(s) && !Filter::UserEnabled.matches(s)
            })
            .count(),
        hidden_unknown: Filter::Running.hidden_unknown(&snap.services),
    }
}

/// The filters in the order of the chips and of `f`/`F`.
pub const FILTERS: [Filter; 7] = [
    Filter::All,
    Filter::SystemEnabled,
    Filter::UserEnabled,
    Filter::Available,
    Filter::Running,
    Filter::Stopped,
    Filter::Problems,
];

/// The sortable columns of the service list: the terminal UI's sort keys that have a column here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Scope,
    Enabled,
    State,
    Uptime,
}

impl SortKey {
    pub const ALL: [SortKey; 5] = [
        SortKey::Name,
        SortKey::Scope,
        SortKey::Enabled,
        SortKey::State,
        SortKey::Uptime,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "Name",
            SortKey::Scope => "Scope",
            SortKey::Enabled => "Enabled",
            SortKey::State => "State",
            SortKey::Uptime => "Uptime",
        }
    }

    /// The `aria-sort` value of this column. Uptime starts with the longest first, which is
    /// descending; the others start ascending.
    pub fn aria(self, desc: bool) -> &'static str {
        if desc != (self == SortKey::Uptime) {
            "descending"
        } else {
            "ascending"
        }
    }
}

/// The same order as the terminal UI's sort (runkit-tui, `compare`).
fn compare(key: SortKey, a: &Service, b: &Service, now: SystemTime) -> Ordering {
    let user = |s: &Service| matches!(s.id.scope, Scope::User { .. });
    let enabled = |s: &Service| {
        let link = if user(s) {
            &s.enabled.user
        } else {
            &s.enabled.default_rl
        };
        *link != Link::Absent
    };
    let rank = |s: &Service| match s.run {
        RunState::Running { .. } => 0,
        RunState::Finishing { .. } => 1,
        RunState::Down { .. } => 2,
        RunState::Unsupervised => 3,
        RunState::Unknown(_) => 4,
    };
    let age = |s: &Service| s.run.since().and_then(|t| now.duration_since(t).ok());
    match key {
        SortKey::Name => a.id.name.to_lowercase().cmp(&b.id.name.to_lowercase()),
        SortKey::Scope => user(a).cmp(&user(b)),
        SortKey::Enabled => enabled(b).cmp(&enabled(a)),
        SortKey::State => rank(a).cmp(&rank(b)),
        // Longest uptime first; services without one last.
        SortKey::Uptime => age(b).cmp(&age(a)),
    }
}

/// Protected and infrastructure services are never part of a selection, as in the terminal UI
/// (the planner refuses them in a bulk request).
pub fn markable(s: &Service) -> bool {
    !s.protected && !s.infra
}

/// The config the engine gets. `escalate` picks the terminal UI's tool: left in, a tool that is
/// not installed would make the planner refuse what the helper can do.
pub fn engine_config(cfg: &Config) -> Config {
    Config {
        escalate: None,
        ..cfg.clone()
    }
}

pub struct GuiState {
    pub snap: Option<Arc<Snapshot>>,
    pub screen: Screen,
    pub filter: Filter,
    pub search: String,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub selected: Option<ServiceId>,
    /// The services ticked for one action on all of them; `selected` stays the cursor row.
    pub marked: HashSet<ServiceId>,
    /// A text input has focus: global keys are swallowed.
    pub typing: bool,
    pub help: bool,
    pub inspect: Option<Inspect>,
    pub files: Vec<FileEntry>,
    pub files_listed: bool,
    pub file_views: HashMap<String, Result<FileView, String>>,
    pub open_file: Option<String>,
    pub logs: LogsState,
    /// Operations sent to `Plan` and not answered yet.
    pub pending: Option<Vec<(ServiceId, Operation)>>,
    pub confirm: Option<Confirm>,
    /// Mutually exclusive with `confirm`; a new plan click closes it.
    pub blocked: Option<Blocked>,
    /// A service an action was refused for because it is not enabled, offered with an Enable
    /// button.
    pub refused: Option<ServiceId>,
    /// pkexec, `runkit-helper` and its polkit policy are installed.
    pub helper_ok: bool,
    /// Taken by `app.rs`, which runs the helper off the UI thread.
    pub job: Option<Job>,
    pub running: Option<Running>,
    pub snaps: SnapState,
    pub report: Option<Report>,
    pub messages: Vec<Message>,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    pub cfg: Config,
    pub paths: Paths,
    /// Started with `--config`: the file is not edited from the GUI.
    pub config_override: bool,
    /// Started with `--root`: privileged actions are disabled.
    pub root_mode: bool,
    pub settings: SettingsForm,
    pub stopped: bool,
    pub confirm_guard: Duration,
    /// The committed theme id.
    pub theme_active: &'static str,
    /// Shown but not saved until Apply; dropped when leaving Appearance.
    pub theme_preview: Option<&'static str>,
    /// Gallery selection (index into `THEMES`).
    pub theme_cursor: usize,
    /// Committed light/dark choice and accent (only used by themes that offer them).
    pub mode_active: Mode,
    pub accent_active: Accent,
    /// Unsaved previews of the above, like `theme_preview`.
    pub mode_preview: Option<Mode>,
    pub accent_preview: Option<Accent>,
    /// `gui.toml`; `None` = do not persist. Unaffected by `--config`.
    pub gui_prefs: Option<PathBuf>,
    pub xbps: XbpsState,
}

impl GuiState {
    pub fn new(cfg: Config, paths: Paths, config_override: bool) -> GuiState {
        let xbps = XbpsState::new(None, None, &paths.home);
        GuiState {
            snap: None,
            screen: Screen::Services,
            filter: Filter::SystemEnabled,
            search: String::new(),
            sort: SortKey::Name,
            sort_desc: false,
            selected: None,
            marked: HashSet::new(),
            typing: false,
            help: false,
            inspect: None,
            files: vec![],
            files_listed: false,
            file_views: HashMap::new(),
            open_file: None,
            logs: LogsState::default(),
            pending: None,
            confirm: None,
            blocked: None,
            refused: None,
            helper_ok: false,
            job: None,
            running: None,
            snaps: SnapState::new(&paths),
            report: None,
            messages: vec![],
            toasts: vec![],
            next_toast: 0,
            settings: SettingsForm::from_config(&cfg),
            root_mode: paths.root != std::path::Path::new("/"),
            cfg,
            paths,
            config_override,
            stopped: false,
            confirm_guard: CONFIRM_GUARD,
            theme_active: theme::DEFAULT_ID,
            theme_preview: None,
            theme_cursor: 0,
            mode_active: Mode::default(),
            accent_active: Accent::default(),
            mode_preview: None,
            accent_preview: None,
            gui_prefs: None,
            xbps,
        }
    }

    /// The theme on screen: the preview, else the committed one.
    pub fn theme(&self) -> &'static Theme {
        theme::resolve(self.theme_preview.unwrap_or(self.theme_active))
    }

    fn theme_index(id: &str) -> usize {
        theme::THEMES.iter().position(|t| t.id == id).unwrap_or(0)
    }

    pub fn theme_preview_at(&mut self, i: usize) {
        let i = i.min(theme::THEMES.len() - 1);
        self.theme_cursor = i;
        let id = theme::THEMES[i].id;
        self.theme_preview = (id != self.theme_active).then_some(id);
    }

    /// The light/dark choice on screen: the preview, else the committed one.
    pub fn mode(&self) -> Mode {
        self.mode_preview.unwrap_or(self.mode_active)
    }

    pub fn accent(&self) -> Accent {
        self.accent_preview.unwrap_or(self.accent_active)
    }

    /// Anything previewed but not yet applied.
    pub fn appearance_pending(&self) -> bool {
        self.theme_preview.is_some() || self.mode_preview.is_some() || self.accent_preview.is_some()
    }

    pub fn mode_preview_at(&mut self, m: Mode) {
        self.mode_preview = (m != self.mode_active).then_some(m);
    }

    pub fn accent_preview_at(&mut self, a: Accent) {
        self.accent_preview = (a != self.accent_active).then_some(a);
    }

    /// Drops every unsaved preview.
    pub fn theme_revert(&mut self) {
        self.theme_preview = None;
        self.mode_preview = None;
        self.accent_preview = None;
        self.theme_cursor = Self::theme_index(self.theme_active);
    }

    /// Commits and saves. A save error is a toast; the choice stays for this session.
    fn theme_commit(&mut self, mut p: Prefs) {
        p.xbps_repo = self.xbps.saved.clone();
        self.theme_active = p.theme;
        self.mode_active = p.mode;
        self.accent_active = p.accent;
        self.theme_revert();
        if let Some(path) = &self.gui_prefs
            && let Err(e) = prefs::save(path, &p)
        {
            self.note(Level::Error, &format!("cannot save the theme: {e}"));
        }
    }

    /// Until the first snapshot arrives (skeleton state).
    pub fn loading(&self) -> bool {
        self.snap.is_none() && !self.stopped
    }

    pub fn modal_open(&self) -> bool {
        self.dialog() != 0
    }

    /// Which dialog is open (0 = none), so focus is moved again when one replaces another.
    pub fn dialog(&self) -> u8 {
        if self.running.is_some() {
            1
        } else if self.report.is_some() {
            2
        } else if self.confirm.is_some() {
            3
        } else if self.blocked.is_some() {
            4
        } else if self.help {
            5
        } else if self.xbps.confirm.is_some() {
            6
        } else if self.snaps.confirm.is_some() {
            7
        } else if self.refused.is_some() {
            8
        } else {
            0
        }
    }

    /// Services matching the filter and search, in the chosen order (ties by name, system before
    /// user).
    pub fn visible(&self) -> Vec<&Service> {
        let Some(snap) = &self.snap else {
            return vec![];
        };
        let mut v: Vec<&Service> = snap
            .services
            .iter()
            .filter(|s| {
                self.filter.matches(s)
                    && (self.search.is_empty() || runkit_core::search(s, &self.search))
            })
            .collect();
        let tie = |s: &Service| {
            (
                s.id.name.to_lowercase(),
                matches!(s.id.scope, Scope::User { .. }),
            )
        };
        v.sort_by(|a, b| {
            let ord = compare(self.sort, a, b, snap.taken_at).then_with(|| tie(a).cmp(&tie(b)));
            if self.sort_desc { ord.reverse() } else { ord }
        });
        v
    }

    pub fn selected_service(&self) -> Option<&Service> {
        let id = self.selected.as_ref()?;
        self.snap.as_ref()?.services.iter().find(|s| &s.id == id)
    }

    // ---- messages ----------------------------------------------------------------------------

    /// Records a message in the persistent log and shows it as a toast.
    pub fn note(&mut self, level: Level, text: &str) {
        let text = display_safe(text).into_owned();
        self.messages.push(Message {
            level,
            text: text.clone(),
        });
        if self.messages.len() > MESSAGES_MAX {
            self.messages.remove(0);
        }
        self.next_toast += 1;
        self.toasts.push(Toast {
            id: self.next_toast,
            level,
            text,
        });
        if self.toasts.len() > TOASTS_MAX {
            self.toasts.remove(0);
        }
    }

    pub fn dismiss_toast(&mut self, id: u64) {
        self.toasts.retain(|t| t.id != id);
    }

    // ---- navigation and selection ------------------------------------------------------------

    /// Switches screen. Details, Logs and Config need a selected service.
    pub fn goto(&mut self, screen: Screen) -> Vec<Request> {
        let mut out = self.stop_logs();
        if screen.needs_service() && self.selected.is_none() {
            self.note(Level::Warn, "select a service first");
            return out;
        }
        if screen != Screen::Appearance {
            self.theme_revert();
        }
        self.screen = screen;
        self.typing = false;
        if screen == Screen::Xbps {
            self.xbps_load_once();
        }
        out.extend(self.enter());
        out
    }

    /// Requests the data the current screen shows for the selected service.
    fn enter(&mut self) -> Vec<Request> {
        let Some(id) = self.selected.clone() else {
            return vec![];
        };
        match self.screen {
            Screen::Details => vec![Request::Inspect(id)],
            Screen::Logs => {
                self.logs.target = Some(id.clone());
                self.logs.lines.clear();
                self.logs.origin = None;
                self.logs.pager = LogPager::default();
                self.logs.following = true;
                vec![Request::Logs { id, follow: true }]
            }
            Screen::Config if !self.files_listed => vec![Request::ListFiles(id)],
            _ => vec![],
        }
    }

    fn stop_logs(&mut self) -> Vec<Request> {
        if std::mem::take(&mut self.logs.following) {
            vec![Request::StopLogs]
        } else {
            vec![]
        }
    }

    /// Selects a service (or none) and drops everything cached for the previous one.
    pub fn select(&mut self, id: Option<ServiceId>) -> Vec<Request> {
        if self.selected == id {
            return vec![];
        }
        let mut out = self.stop_logs();
        self.selected = id;
        self.inspect = None;
        self.clear_files();
        self.logs = LogsState::default();
        if self.selected.is_none() && self.screen.needs_service() {
            self.screen = Screen::Services;
        }
        out.extend(self.enter());
        out
    }

    fn clear_files(&mut self) {
        self.files.clear();
        self.files_listed = false;
        self.file_views.clear();
        self.open_file = None;
    }

    /// Moves the selection by `delta` rows in the visible list (clamped); selects the first or
    /// last row when nothing visible is selected.
    pub fn move_selection(&mut self, delta: i32) -> Vec<Request> {
        let ids: Vec<ServiceId> = self.visible().iter().map(|s| s.id.clone()).collect();
        if ids.is_empty() {
            return vec![];
        }
        let cur = self
            .selected
            .as_ref()
            .and_then(|id| ids.iter().position(|i| i == id));
        let next = match cur {
            Some(i) => i.saturating_add_signed(delta as isize).min(ids.len() - 1),
            None if delta < 0 => ids.len() - 1,
            None => 0,
        };
        self.select(Some(ids[next].clone()))
    }

    pub fn select_edge(&mut self, last: bool) -> Vec<Request> {
        let id = {
            let v = self.visible();
            if last { v.last() } else { v.first() }.map(|s| s.id.clone())
        };
        match id {
            Some(id) => self.select(Some(id)),
            None => vec![],
        }
    }

    pub fn set_filter(&mut self, f: Filter) {
        self.filter = f;
    }

    pub fn cycle_filter(&mut self, step: isize) {
        let i = FILTERS.iter().position(|f| *f == self.filter).unwrap_or(0);
        let n = FILTERS.len() as isize;
        self.filter = FILTERS[(i as isize + step).rem_euclid(n) as usize];
    }

    /// A click on a column title: sort by it, or reverse when it already is the sort column.
    pub fn sort_by(&mut self, key: SortKey) {
        self.sort_desc = self.sort == key && !self.sort_desc;
        self.sort = key;
    }

    /// `s`: the next column, keeping the direction, as in the terminal UI.
    pub fn cycle_sort(&mut self) {
        let at = SortKey::ALL
            .iter()
            .position(|k| *k == self.sort)
            .unwrap_or(0);
        self.sort = SortKey::ALL[(at + 1) % SortKey::ALL.len()];
    }

    pub fn set_search(&mut self, q: String) {
        self.search = q;
    }

    /// Refresh now. On Config it also reloads the file list (cache dropped); on Logs it re-reads
    /// the file once without following.
    pub fn refresh(&mut self) -> Vec<Request> {
        let mut out = vec![Request::Refresh];
        match (self.screen, self.selected.clone()) {
            (Screen::Xbps, _) => self.xbps_reload(),
            (Screen::Config, Some(id)) => {
                self.clear_files();
                out.push(Request::ListFiles(id));
            }
            (Screen::Details, Some(id)) => out.push(Request::Inspect(id)),
            (Screen::Logs, Some(id)) => {
                self.logs.following = false;
                out.push(Request::Logs { id, follow: false });
            }
            _ => {}
        }
        out
    }

    /// Follow toggle on the Logs screen.
    pub fn set_follow(&mut self, on: bool) -> Vec<Request> {
        let Some(id) = self.selected.clone() else {
            return vec![];
        };
        if on == self.logs.following {
            return vec![];
        }
        self.logs.following = on;
        if on {
            vec![Request::Logs { id, follow: true }]
        } else {
            vec![Request::StopLogs]
        }
    }

    /// The page before the oldest one shown; following stops.
    pub fn older_logs(&mut self) -> Vec<Request> {
        let (Some(id), Some(before)) = (self.selected.clone(), self.logs.pager.older()) else {
            return vec![];
        };
        self.logs.following = false;
        vec![Request::LogPage { id, before }]
    }

    /// One page forward; from the newest page back to following the log.
    pub fn newer_logs(&mut self) -> Vec<Request> {
        let Some(id) = self.selected.clone() else {
            return vec![];
        };
        if self.logs.pager.page().is_none() {
            return vec![];
        }
        match self.logs.pager.newer() {
            Some(before) => vec![Request::LogPage { id, before }],
            None => self.set_follow(true),
        }
    }

    /// Opens a file of the Config screen; read once, then served from the cache.
    pub fn open_file(&mut self, rel: &str) -> Vec<Request> {
        self.open_file = Some(rel.to_string());
        match &self.selected {
            Some(id) if !self.file_views.contains_key(rel) => vec![Request::ReadFile {
                id: id.clone(),
                rel: rel.to_string(),
            }],
            _ => vec![],
        }
    }

    // ---- several services ---------------------------------------------------------------------

    /// Ticks or unticks one service.
    pub fn toggle_mark(&mut self, id: &ServiceId) {
        if self.marked.remove(id) {
            return;
        }
        let ok = self
            .snap
            .as_ref()
            .and_then(|sn| sn.services.iter().find(|x| &x.id == id))
            .is_some_and(markable);
        if ok {
            self.marked.insert(id.clone());
        } else {
            self.note(
                Level::Warn,
                "protected and infrastructure services are acted on one at a time",
            );
        }
    }

    /// `*`: tick every listed service; when exactly those are ticked, untick all.
    pub fn mark_all(&mut self) {
        let all: Vec<ServiceId> = self
            .visible()
            .into_iter()
            .filter(|s| markable(s))
            .map(|s| s.id.clone())
            .collect();
        if self.marked.len() == all.len() && all.iter().all(|i| self.marked.contains(i)) {
            self.marked.clear();
        } else {
            self.marked.extend(all);
        }
    }

    /// The ticked services in list order: what an action on the Services page acts on. Ticked
    /// services the filter or search hides are left alone.
    pub fn marked_listed(&self) -> Vec<&Service> {
        let mut v = self.visible();
        v.retain(|s| self.marked.contains(&s.id));
        v
    }

    // ---- operations: plan, confirm ------------------------------------------------------------

    /// Plans an operation on the ticked services (Services page), else on the selected one. Every
    /// action starts here, never anywhere else.
    pub fn request_op(&mut self, op: Operation) -> Vec<Request> {
        if self.screen == Screen::Services && !self.marked.is_empty() {
            let request: Vec<_> = self
                .marked_listed()
                .into_iter()
                .map(|s| (s.id.clone(), op.clone()))
                .collect();
            if request.is_empty() {
                self.note(
                    Level::Warn,
                    "no ticked service is in this list: change the filter, or Esc unticks all",
                );
                return vec![];
            }
            return self.plan(request);
        }
        let Some(id) = self.selected.clone() else {
            self.note(Level::Warn, "no service selected");
            return vec![];
        };
        self.plan(vec![(id, op)])
    }

    fn plan(&mut self, request: Vec<(ServiceId, Operation)>) -> Vec<Request> {
        if self.stopped {
            self.note(Level::Error, "the engine worker stopped");
            return vec![];
        }
        if self.pending.is_some() || self.confirm.is_some() || self.running.is_some() {
            self.note(Level::Warn, "finish the current action first");
            return vec![];
        }
        self.blocked = None;
        self.refused = None;
        self.report = None;
        self.pending = Some(request.clone());
        vec![Request::Plan(request)]
    }

    fn what(request: &[(ServiceId, Operation)]) -> String {
        request
            .iter()
            .map(|(id, op)| format!("{} {}", op_name(op), display_safe(&id.name)))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The Enable button of the "not enabled" dialog: the same plan as `e`.
    pub fn enable_refused(&mut self) -> Vec<Request> {
        let Some(id) = self.refused.take() else {
            return vec![];
        };
        self.plan(vec![(id, Operation::Enable(Target::Default))])
    }

    /// The helper can do this plan's privileged steps (or there are none).
    fn can_run(&self, plan: &Plan) -> bool {
        plan.script
            .as_ref()
            .is_none_or(|s| self.helper_ok && !self.root_mode && !s.actions.is_empty())
    }

    fn blocked_from(request: &[(ServiceId, Operation)]) -> Blocked {
        Blocked {
            what: GuiState::what(request),
            key: request.first().and_then(|(_, op)| key_for_op(op)),
        }
    }

    /// The Confirm button (or Enter on it). Re-checks the typed name, the input guard and the
    /// plan age; an expired plan is re-planned, never run.
    pub fn accept(&mut self, now: Instant) -> Vec<Request> {
        let Some(c) = self.confirm.take() else {
            return vec![];
        };
        if let Some(name) = &c.plan.needs_typed_confirm
            && &c.typed != name
        {
            self.confirm = Some(c);
            self.note(Level::Warn, "type the service name exactly to confirm");
            return vec![];
        }
        if now.saturating_duration_since(c.opened) < self.confirm_guard {
            self.confirm = Some(c);
            return vec![];
        }
        if !self.can_run(&c.plan) {
            // Cannot happen (Planned never opens the dialog for such a plan); refuse anyway.
            self.blocked = Some(GuiState::blocked_from(&c.plan.request));
            return vec![];
        }
        if c.plan.created_at.elapsed() > PLAN_TTL {
            self.pending = Some(c.plan.request.clone());
            self.note(Level::Warn, "the plan expired: review the new one");
            return vec![Request::Plan(c.plan.request)];
        }
        let mut plan = c.plan;
        for (id, _) in &plan.request {
            self.marked.remove(id);
        }
        if let Some(script) = plan.script.take() {
            let ids = plan.request.iter().map(|(id, _)| id.clone()).collect();
            self.running = Some(Running {
                what: GuiState::what(&plan.request),
                ids,
                steps: script.steps,
                direct: plan.direct.len(),
            });
            self.job = Some(Job {
                ops: plan.request.clone(),
                steps: script.actions,
            });
            // The two halves touch different services, so neither waits for the other.
            if plan.direct.is_empty() {
                return vec![];
            }
        }
        self.note(Level::Info, "running...");
        vec![Request::RunDirect(plan)]
    }

    /// The helper finished: report every step and let the engine refresh and settle.
    pub fn helper_done(&mut self, r: HelperReport) -> Vec<Request> {
        let Some(run) = self.running.take() else {
            return vec![];
        };
        let (title, level, mut summary) = match r.outcome {
            HelperOutcome::Success => ("Done", Level::Info, "Every step succeeded.".to_owned()),
            HelperOutcome::Failed { step } => (
                if r.ok.is_empty() {
                    "Failed"
                } else {
                    "Partly done"
                },
                Level::Error,
                format!("Step {step} failed; later steps were not run."),
            ),
            HelperOutcome::Denied => (
                "Not authorised",
                Level::Warn,
                "Authorisation was dismissed or refused: no privileged step ran.".to_owned(),
            ),
            HelperOutcome::NotRun => (
                "Not run",
                Level::Error,
                "No privileged step ran.".to_owned(),
            ),
            HelperOutcome::Unknown => (
                "Outcome unknown",
                Level::Error,
                "The helper did not finish its report: the state may be partly changed.".to_owned(),
            ),
        };
        if !r.detail.is_empty() {
            summary = format!("{summary} {}", r.detail);
        }
        let lines = run
            .steps
            .iter()
            .enumerate()
            .map(|(i, desc)| {
                let k = i + 1;
                let state = if r.ok.contains(&k) {
                    "done"
                } else {
                    match r.outcome {
                        HelperOutcome::Failed { step } if k == step => "failed",
                        HelperOutcome::Failed { step } if k < step => "unknown",
                        HelperOutcome::Unknown | HelperOutcome::Success => "unknown",
                        _ => "not run",
                    }
                };
                let warnings: String = r
                    .warnings
                    .iter()
                    .filter(|(s, _)| *s == k)
                    .map(|(_, w)| format!(" (warning: {w})"))
                    .collect();
                format!("{k}. {desc}: {state}{warnings}")
            })
            .collect();
        for (_, w) in r.warnings.iter().filter(|(s, _)| *s == 0) {
            self.note(Level::Warn, w);
        }
        if run.direct > 0 {
            summary.push_str(
                " Steps that need no administrator rights ran separately; see the messages.",
            );
        }
        self.note(level, &format!("{}: {}", run.what, title.to_lowercase()));
        self.confirm = None;
        self.help = false;
        self.report = Some(Report {
            title,
            summary,
            lines,
        });
        vec![Request::Executed(run.ids, None)]
    }

    /// Hands a snapshot action to `app.rs`; the password dialog follows.
    pub fn snap_run(&mut self, action: SnapAction) {
        if self.running.is_some() || !self.snaps.usable() {
            return;
        }
        self.snaps.confirm = None;
        self.running = Some(Running {
            what: action.title(),
            ids: vec![],
            steps: vec![action.title()],
            direct: 0,
        });
        self.snaps.job = Some(action);
    }

    pub fn snap_done(&mut self, action: &SnapAction, r: HelperReport) {
        if matches!(
            r.outcome,
            HelperOutcome::Failed { .. } | HelperOutcome::Unknown
        ) {
            // What is on screen may be out of date: load it again before the next action.
            self.snaps.list = None;
        }
        if r.outcome != HelperOutcome::Success {
            self.helper_done(r);
            return;
        }
        self.running = None;
        for (_, w) in &r.warnings {
            self.note(Level::Warn, w);
        }
        match self.snaps.loaded(action, r.output.as_deref()) {
            Ok(()) => self.note(Level::Info, &format!("{}: done", action.title())),
            Err(e) => self.note(Level::Error, &e),
        }
    }

    pub fn cancel(&mut self) {
        if self.confirm.take().is_some() {
            self.note(Level::Info, "cancelled, nothing was changed");
        }
    }

    /// Esc: closes the topmost modal. Returns whether there was one.
    pub fn close_modal(&mut self) -> bool {
        // A running helper cannot be cancelled, so its dialog cannot be dismissed.
        if self.running.is_some() || self.report.take().is_some() {
            return true;
        }
        if self.help {
            self.help = false;
        } else if self.xbps.confirm.take().is_some() || self.snaps.confirm.take().is_some() {
        } else if self.confirm.is_some() {
            self.cancel();
        } else if self.blocked.take().is_none() && self.refused.take().is_none() {
            return false;
        }
        true
    }

    // ---- settings -----------------------------------------------------------------------------

    /// Validates the form into a copy of the running config.
    fn form_config(&self) -> Result<Config, String> {
        let mut cfg = self.cfg.clone();
        cfg.poll_ms = parse_poll(&self.settings.poll)?;
        cfg.user_svdirs = parse_dirs(&self.settings.user_svdirs, &self.paths.home)?;
        cfg.user_available = parse_dirs(&self.settings.user_available, &self.paths.home)?;
        Ok(cfg)
    }

    /// Apply: validate and reconfigure the running engine; the file is not written.
    pub fn settings_apply(&mut self) -> Vec<Request> {
        match self.form_config() {
            Ok(cfg) => {
                self.settings.error = None;
                self.cfg = cfg.clone();
                self.note(Level::Info, "settings applied (not saved)");
                vec![Request::Reconfigure(engine_config(&cfg))]
            }
            Err(e) => {
                self.settings.error = Some(e);
                vec![]
            }
        }
    }

    /// Save: validate, write the config file and apply. Like the TUI, the file is re-read first
    /// so keys the GUI does not edit are kept, and `--config` files are never written.
    pub fn settings_save(&mut self) -> Vec<Request> {
        let fail = |s: &mut GuiState, e: String| {
            s.settings.error = Some(e);
            vec![]
        };
        if self.config_override {
            return fail(self, "started with --config: edit that file instead".into());
        }
        let form = match self.form_config() {
            Ok(c) => c,
            Err(e) => return fail(self, e),
        };
        let mut file = match Config::load(&self.paths) {
            Ok(c) => c,
            Err(e) => return fail(self, format!("cannot read the config file: {e}")),
        };
        file.poll_ms = form.poll_ms;
        file.user_svdirs = form.user_svdirs;
        file.user_available = form.user_available;
        if let Err(e) = file.save(&self.paths) {
            return fail(self, e.to_string());
        }
        self.settings.error = None;
        self.cfg = file.clone();
        self.note(
            Level::Info,
            "settings saved; the config file was written and the change applied",
        );
        vec![Request::Reconfigure(engine_config(&file))]
    }

    // ---- dispatch ------------------------------------------------------------------------------

    /// Runs a key action. `Quit` is handled by the caller (it needs the window).
    pub fn perform(&mut self, action: Action) -> Vec<Request> {
        match action {
            Action::Goto(s) => self.goto(s),
            Action::FocusSearch => {
                let out = self.goto(Screen::Services);
                self.typing = true;
                out
            }
            Action::Move(d) => self.move_selection(d),
            Action::Edge(last) => self.select_edge(last),
            Action::OpenDetails => self.goto(Screen::Details),
            Action::Back => {
                if self.screen == Screen::Services && !self.search.is_empty() {
                    self.search.clear();
                    vec![]
                } else if self.screen == Screen::Services && !self.marked.is_empty() {
                    self.marked.clear();
                    vec![]
                } else {
                    self.goto(Screen::Services)
                }
            }
            Action::Refresh => self.refresh(),
            Action::OlderLogs => self.older_logs(),
            Action::NewerLogs => self.newer_logs(),
            Action::Help => {
                self.help = true;
                vec![]
            }
            Action::Mark => {
                match self.selected.clone() {
                    Some(id) => self.toggle_mark(&id),
                    None => self.note(Level::Warn, "no service selected"),
                }
                vec![]
            }
            Action::MarkAll => {
                self.mark_all();
                vec![]
            }
            Action::CycleSort => {
                self.cycle_sort();
                vec![]
            }
            Action::ReverseSort => {
                self.sort_desc = !self.sort_desc;
                vec![]
            }
            Action::Filter(step) => {
                self.cycle_filter(step);
                vec![]
            }
            Action::Op(op) => self.request_op(op),
            Action::CloseModal => {
                self.close_modal();
                vec![]
            }
            Action::Blur => {
                self.typing = false;
                vec![]
            }
            Action::Quit => vec![],
            Action::ThemePreview(i) => {
                self.theme_preview_at(i);
                vec![]
            }
            Action::ThemeApply => {
                let theme = theme::THEMES[self.theme_cursor.min(theme::THEMES.len() - 1)].id;
                self.theme_commit(Prefs {
                    theme,
                    mode: self.mode(),
                    accent: self.accent(),
                    xbps_repo: None,
                });
                vec![]
            }
            Action::ThemeRevert => {
                self.theme_revert();
                vec![]
            }
            // Reset commits (and saves) the default: "reset" is not a preview.
            Action::ThemeReset => {
                self.theme_commit(Prefs::default());
                vec![]
            }
            Action::ModePreview(m) => {
                self.mode_preview_at(m);
                vec![]
            }
            Action::AccentPreview(a) => {
                self.accent_preview_at(a);
                vec![]
            }
        }
    }
}

/// Applies one engine event. Returns the requests to send next.
pub fn apply(s: &mut GuiState, ev: Event) -> Vec<Request> {
    match ev {
        Event::Snapshot(snap) => {
            let before = s.selected_service().cloned();
            s.marked
                .retain(|id| snap.services.iter().any(|x| &x.id == id && markable(x)));
            s.snap = Some(snap);
            let after = s.selected_service().cloned();
            if s.selected.is_some() && after.is_none() {
                return s.select(None);
            }
            if before == after {
                return vec![];
            }
            // The selected service changed: its cached details and files are stale.
            let Some(id) = s.selected.clone() else {
                return vec![];
            };
            match s.screen {
                Screen::Details => vec![Request::Inspect(id)],
                Screen::Config => {
                    // Keep the viewed file; only its content is re-read.
                    let open = s.open_file.take();
                    s.clear_files();
                    let mut out = vec![Request::ListFiles(id)];
                    if let Some(rel) = open {
                        out.extend(s.open_file(&rel));
                    }
                    out
                }
                _ => vec![],
            }
        }
        Event::Planned(Ok(plan)) => {
            if s.pending.take().is_none() {
                return vec![];
            }
            let steps = plan.script.as_ref().map_or(0, |p| p.actions.len());
            if steps > MAX_STEPS {
                // The helper would refuse after the other half had already run.
                s.note(
                    Level::Warn,
                    &format!(
                        "{steps} steps need administrator rights and one request takes {MAX_STEPS}: select fewer services"
                    ),
                );
            } else if !s.can_run(&plan) {
                // Whole plan refused, including any direct half; nothing is sent.
                s.confirm = None;
                s.blocked = Some(GuiState::blocked_from(&plan.request));
            } else {
                s.blocked = None;
                s.confirm = Some(Confirm {
                    plan,
                    typed: String::new(),
                    opened: Instant::now(),
                });
            }
            vec![]
        }
        Event::Planned(Err(e)) => {
            let request = s.pending.take();
            match (&e, request) {
                // No escalator, or --root: the privileged path is closed, same notice.
                (PlanError::NoEscalator | PlanError::TestRoot, Some(req)) => {
                    s.blocked = Some(GuiState::blocked_from(&req));
                }
                (PlanError::NotSupervised(name), Some(req)) => {
                    s.refused = req
                        .into_iter()
                        .map(|(id, _)| id)
                        .find(|id| id.scope == Scope::System && id.name == *name);
                }
                _ => s.note(
                    Level::Error,
                    &format!("cannot plan: {}", plan_error_text(&e)),
                ),
            }
            vec![]
        }
        Event::DirectDone(results) => {
            let failed: Vec<String> = results
                .iter()
                .filter_map(|(id, r)| {
                    r.as_ref()
                        .err()
                        .map(|e| format!("{}: {e}", display_safe(&id.name)))
                })
                .collect();
            for f in &failed {
                s.note(Level::Error, f);
            }
            if failed.is_empty() && !results.is_empty() {
                s.toasts.retain(|t| t.text != "running...");
                let n = results.len();
                s.note(
                    Level::Info,
                    &format!("done ({n} step{})", if n == 1 { "" } else { "s" }),
                );
            }
            vec![]
        }
        Event::Inspected(i) => {
            if s.selected.as_ref() == Some(&i.service.id) {
                s.inspect = Some(i);
            }
            vec![]
        }
        Event::Files { id, entries } => {
            if s.selected.as_ref() != Some(&id) {
                return vec![];
            }
            let first = s
                .open_file
                .is_none()
                .then(|| {
                    entries
                        .iter()
                        .find(|e| matches!(e.kind, FileKind::File))
                        .map(|e| e.rel.clone())
                })
                .flatten();
            s.files = entries;
            s.files_listed = true;
            match first {
                Some(rel) => s.open_file(&rel),
                None => vec![],
            }
        }
        Event::FileRead { id, rel, result } => {
            if s.selected.as_ref() == Some(&id) {
                s.file_views.insert(rel, result);
            }
            vec![]
        }
        Event::LogLines { id, lines, reset } => {
            if s.logs.target.as_ref() == Some(&id) {
                if reset {
                    s.logs.pager = LogPager::default();
                    s.logs.lines.clear();
                }
                s.logs.received += lines.len() as u64 + u64::from(reset);
                s.logs.lines.extend(lines);
                let over = s.logs.lines.len().saturating_sub(LOG_LINES_MAX);
                s.logs.lines.drain(..over);
            }
            vec![]
        }
        Event::LogPage { id, page } => {
            if s.logs.target.as_ref() == Some(&id) && s.logs.pager.accept(&page) {
                s.logs.received += page.lines.len() as u64 + 1;
                s.logs.lines = page.lines;
            }
            vec![]
        }
        Event::LogOrigin { id, origin } => {
            if s.logs.target.as_ref() == Some(&id) {
                // nothing to follow: the button says so, and pressing it asks again
                s.logs.following &= origin.heading.is_some();
                s.logs.origin = Some(origin);
            }
            vec![]
        }
        Event::Warning(w) => {
            s.note(Level::Warn, &w);
            vec![]
        }
        Event::Error(e) => {
            s.note(Level::Error, &e);
            vec![]
        }
        Event::Stopped => {
            s.stopped = true;
            s.pending = None;
            s.note(Level::Error, "the engine worker stopped");
            vec![]
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::PathBuf;
    use std::time::SystemTime;

    use runkit_core::{Enabled, Files, Link, RunState, Scope, Service, ServiceId, Snapshot};

    use super::*;

    pub fn svc(name: &str, scope: Scope) -> Service {
        let link = || Link::Symlink {
            target: PathBuf::from("/etc/sv").join(name),
            dangling: false,
        };
        let user = !matches!(scope, Scope::System);
        Service {
            id: ServiceId {
                scope,
                name: name.into(),
            },
            dir: None,
            control_path: None,
            available: true,
            enabled: Enabled {
                default_rl: if user { Link::Absent } else { link() },
                active: Link::Absent,
                user: if user { link() } else { Link::Absent },
                other: vec![],
            },
            admin_down: false,
            files: Files::default(),
            exec_files: vec![],
            untrusted: vec![],
            run: RunState::Down {
                since: SystemTime::UNIX_EPOCH,
                want_up: false,
            },
            log: None,
            problems: vec![],
            needs_root: false,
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

    pub fn running(mut s: Service) -> Service {
        s.run = RunState::Running {
            pid: 1,
            since: SystemTime::UNIX_EPOCH,
            paused: false,
            want_up: true,
            got_term: false,
        };
        s
    }

    pub fn snapshot(services: Vec<Service>) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            services,
            active_runlevel: Some("default".into()),
            runlevels: vec!["default".into()],
            user_svdirs: vec![],
            escalator: None,
            generation: 1,
            taken_at: SystemTime::UNIX_EPOCH,
            procs_hidden: false,
        })
    }

    pub fn user_scope() -> Scope {
        Scope::User {
            svdir: "/home/u/service".into(),
        }
    }

    pub fn state() -> GuiState {
        let paths = Paths::with_env(
            std::path::Path::new("/tmp/runkit-gui-test-root"),
            Some("/home/user"),
            None,
            None,
        );
        let cfg = Config::defaults(&paths.home);
        let mut s = GuiState::new(cfg, paths, false);
        s.confirm_guard = Duration::ZERO;
        apply(
            &mut s,
            Event::Snapshot(snapshot(vec![
                running(svc("alpha", Scope::System)),
                svc("beta", Scope::System),
                svc("gamma", user_scope()),
            ])),
        );
        s
    }

    pub fn id(s: &GuiState, name: &str) -> ServiceId {
        s.snap
            .as_ref()
            .unwrap()
            .services
            .iter()
            .find(|x| x.id.name == name)
            .unwrap()
            .id
            .clone()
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
    use runkit_core::{DirectStep, Scope, Script, Target};

    use super::testutil::*;
    use super::*;

    fn names(s: &GuiState) -> Vec<String> {
        s.visible().iter().map(|x| x.id.name.clone()).collect()
    }

    fn script_plan(id: &ServiceId) -> Plan {
        let mut p = plan_for(id, Operation::Stop);
        p.direct = vec![(
            id.clone(),
            DirectStep::Unlink {
                link: "/tmp/x".into(),
            },
        )];
        p.script = Some(Script {
            text: "echo".into(),
            nonce: "0".repeat(32),
            steps: vec!["stop".into()],
            actions: vec![],
        });
        p
    }

    #[test]
    fn loading_then_snapshot_then_empty() {
        let paths = Paths::new(std::path::Path::new("/"));
        let mut s = GuiState::new(Config::defaults(&paths.home), paths, false);
        assert!(s.loading());
        assert!(s.visible().is_empty());
        apply(&mut s, Event::Snapshot(snapshot(vec![])));
        assert!(!s.loading());
        assert!(s.visible().is_empty(), "empty state: no rows, not loading");
        assert_eq!(counts(s.snap.as_ref().unwrap()).total, 0);
    }

    #[test]
    fn the_enabled_groups_and_the_rest_add_up_to_the_total() {
        let mut snap = (**state().snap.as_ref().unwrap()).clone();
        // one more that is installed, running and not enabled
        let mut orphan = snap.services[0].clone();
        orphan.enabled.default_rl = runkit_core::Link::Absent;
        orphan.enabled.user = runkit_core::Link::Absent;
        snap.services.push(orphan);
        let c = counts(&snap);
        assert!(c.not_enabled > 0);
        assert_eq!(c.total, c.system_enabled + c.user_enabled + c.not_enabled);
    }

    #[test]
    fn filtering_search_and_counts() {
        let mut s = state();
        assert_eq!(names(&s), ["alpha", "beta"], "default SystemEnabled");
        s.set_filter(Filter::UserEnabled);
        assert_eq!(names(&s), ["gamma"]);
        s.set_filter(Filter::Running);
        assert_eq!(names(&s), ["alpha"]);
        s.set_filter(Filter::All);
        s.set_search("ET".into());
        assert_eq!(names(&s), ["beta"], "search is case-insensitive");
        let c = counts(s.snap.as_ref().unwrap());
        assert_eq!(
            (
                c.total,
                c.running,
                c.stopped,
                c.system_enabled,
                c.user_enabled
            ),
            (3, 1, 2, 2, 1)
        );
        s.cycle_filter(1);
        assert_eq!(s.filter, Filter::SystemEnabled);
        s.cycle_filter(-2);
        assert_eq!(s.filter, Filter::Problems);
    }

    #[test]
    fn infra_is_not_counted() {
        let mut infra = svc("turnstile-ready", user_scope());
        infra.infra = true;
        let snap = snapshot(vec![svc("a", Scope::System), infra]);
        assert_eq!(counts(&snap).total, 1);
    }

    #[test]
    fn selection_moves_and_clears_when_the_service_disappears() {
        let mut s = state();
        s.move_selection(1);
        assert_eq!(s.selected, Some(id(&s, "alpha")));
        s.move_selection(5);
        assert_eq!(s.selected, Some(id(&s, "beta")), "clamped");
        let keep = Arc::new(Snapshot {
            services: vec![svc("alpha", Scope::System)],
            ..(**s.snap.as_ref().unwrap()).clone()
        });
        apply(&mut s, Event::Snapshot(keep));
        assert_eq!(s.selected, None);
    }

    #[test]
    fn goto_service_screens_needs_a_selection_and_requests_data() {
        let mut s = state();
        assert!(s.goto(Screen::Details).is_empty());
        assert_eq!(s.screen, Screen::Services);
        assert!(s.toasts.iter().any(|t| t.text.contains("select a service")));
        s.move_selection(1);
        let a = id(&s, "alpha");
        assert!(matches!(&s.goto(Screen::Details)[..], [Request::Inspect(i)] if *i == a));
        assert!(matches!(
            &s.goto(Screen::Logs)[..],
            [Request::Logs { follow: true, .. }]
        ));
        // Leaving Logs stops the follow stream.
        assert!(matches!(
            &s.goto(Screen::Config)[..],
            [Request::StopLogs, Request::ListFiles(_)]
        ));
    }

    #[test]
    fn planned_ok_opens_confirm_and_unrequested_plans_are_ignored() {
        let mut s = state();
        s.move_selection(1);
        let a = id(&s, "alpha");
        let reqs = s.request_op(Operation::Restart);
        assert!(
            matches!(&reqs[..], [Request::Plan(r)] if r == &vec![(a.clone(), Operation::Restart)])
        );
        apply(&mut s, Event::Planned(Ok(plan_for(&a, Operation::Restart))));
        assert!(s.confirm.is_some() && s.blocked.is_none() && s.pending.is_none());
        s.cancel();
        assert!(s.confirm.is_none());
        apply(&mut s, Event::Planned(Ok(plan_for(&a, Operation::Stop))));
        assert!(s.confirm.is_none(), "nobody asked for this plan");
    }

    #[test]
    fn confirm_runs_a_direct_plan() {
        let mut s = state();
        s.move_selection(1);
        let a = id(&s, "alpha");
        s.request_op(Operation::Start);
        apply(&mut s, Event::Planned(Ok(plan_for(&a, Operation::Start))));
        let out = s.accept(Instant::now());
        assert!(matches!(&out[..], [Request::RunDirect(_)]));
        assert!(s.confirm.is_none());
    }

    #[test]
    fn a_service_that_is_not_enabled_offers_enable() {
        for op in [Operation::Start, Operation::Stop] {
            let mut s = state();
            s.move_selection(1);
            let a = id(&s, "alpha");
            s.request_op(op);
            let e = PlanError::NotSupervised("alpha".into());
            assert!(apply(&mut s, Event::Planned(Err(e))).is_empty());
            assert!(s.modal_open() && s.confirm.is_none());
            // the button does what `e` does
            let out = s.enable_refused();
            let want = vec![(a, Operation::Enable(Target::Default))];
            assert!(matches!(&out[..], [Request::Plan(r)] if *r == want));
            assert!(!s.modal_open());
        }
        // closing it asks for nothing
        let mut s = state();
        s.move_selection(1);
        s.request_op(Operation::Start);
        let e = PlanError::NotSupervised("alpha".into());
        apply(&mut s, Event::Planned(Err(e)));
        assert!(s.close_modal() && !s.modal_open());
        assert!(s.enable_refused().is_empty());
    }

    #[test]
    fn planned_with_script_is_refused_even_with_direct_steps() {
        let mut s = state();
        s.move_selection(1);
        let a = id(&s, "alpha");
        s.request_op(Operation::Stop);
        let out = apply(&mut s, Event::Planned(Ok(script_plan(&a))));
        assert!(out.is_empty(), "nothing is sent");
        assert!(s.confirm.is_none());
        let b = s.blocked.clone().expect("notice");
        assert_eq!((b.what.as_str(), b.key), ("stop alpha", Some('d')));
        assert!(
            s.accept(Instant::now()).is_empty(),
            "no dialog, nothing to run"
        );
        // A new plan click closes the notice.
        s.request_op(Operation::Start);
        assert!(s.blocked.is_none());
    }

    #[test]
    fn a_script_plan_that_reaches_accept_is_still_refused() {
        let mut s = state();
        let a = id(&s, "alpha");
        s.confirm = Some(Confirm {
            plan: script_plan(&a),
            typed: String::new(),
            opened: Instant::now(),
        });
        assert!(s.accept(Instant::now()).is_empty());
        assert!(s.blocked.is_some());
    }

    #[test]
    fn no_escalator_and_test_root_errors_show_the_notice() {
        for e in [PlanError::NoEscalator, PlanError::TestRoot] {
            let mut s = state();
            s.move_selection(1);
            s.request_op(Operation::Stop);
            apply(&mut s, Event::Planned(Err(e)));
            assert!(s.blocked.is_some() && s.confirm.is_none());
            assert!(
                s.messages.is_empty(),
                "not an error: the notice explains it"
            );
        }
        assert!(state().root_mode, "the test root is not /");
    }

    #[test]
    fn plan_errors_become_error_messages() {
        let mut s = state();
        s.move_selection(1);
        s.request_op(Operation::Stop);
        apply(&mut s, Event::Planned(Err(PlanError::Conflict("x".into()))));
        assert_eq!(s.messages.last().unwrap().level, Level::Error);
        assert!(s.messages.last().unwrap().text.starts_with("cannot plan: "));
        assert!(s.pending.is_none());
    }

    #[test]
    fn busy_state_refuses_a_second_plan() {
        let mut s = state();
        s.move_selection(1);
        assert_eq!(s.request_op(Operation::Stop).len(), 1);
        assert!(s.request_op(Operation::Start).is_empty());
    }

    #[test]
    fn protected_service_needs_the_typed_name() {
        let mut s = state();
        s.move_selection(1);
        let a = id(&s, "alpha");
        s.request_op(Operation::Stop);
        let mut p = plan_for(&a, Operation::Stop);
        p.needs_typed_confirm = Some("alpha".into());
        apply(&mut s, Event::Planned(Ok(p)));
        assert!(s.accept(Instant::now()).is_empty());
        assert!(s.confirm.is_some(), "refused without the name");
        s.confirm.as_mut().unwrap().typed = "alph".into();
        assert!(s.accept(Instant::now()).is_empty());
        s.confirm.as_mut().unwrap().typed = "alpha".into();
        assert!(matches!(
            &s.accept(Instant::now())[..],
            [Request::RunDirect(_)]
        ));
    }

    #[test]
    fn input_guard_ignores_an_early_confirm() {
        let mut s = state();
        s.confirm_guard = Duration::from_secs(60);
        s.move_selection(1);
        let a = id(&s, "alpha");
        s.request_op(Operation::Stop);
        apply(&mut s, Event::Planned(Ok(plan_for(&a, Operation::Stop))));
        assert!(s.accept(Instant::now()).is_empty());
        assert!(s.confirm.is_some(), "dialog stays open");
    }

    #[test]
    fn expired_plan_is_replanned_not_run() {
        let Some(old) = Instant::now().checked_sub(PLAN_TTL + Duration::from_secs(1)) else {
            return; // monotonic clock too young to build a stale plan
        };
        let mut s = state();
        s.move_selection(1);
        let a = id(&s, "alpha");
        s.request_op(Operation::Stop);
        let mut p = plan_for(&a, Operation::Stop);
        p.created_at = old;
        apply(&mut s, Event::Planned(Ok(p)));
        let out = s.accept(Instant::now());
        assert!(matches!(&out[..], [Request::Plan(r)] if r == &vec![(a.clone(), Operation::Stop)]));
        assert!(s.confirm.is_none());
        assert!(s.pending.is_some(), "re-armed: the new Planned is accepted");
        apply(&mut s, Event::Planned(Ok(plan_for(&a, Operation::Stop))));
        assert!(s.confirm.is_some());
    }

    #[test]
    fn direct_done_reports_failures_and_success() {
        let mut s = state();
        let a = id(&s, "alpha");
        apply(&mut s, Event::DirectDone(vec![(a.clone(), Ok(()))]));
        assert_eq!(s.messages.last().unwrap().level, Level::Info);
        apply(&mut s, Event::DirectDone(vec![(a, Err("boom".into()))]));
        let m = s.messages.last().unwrap();
        assert_eq!((m.level, m.text.as_str()), (Level::Error, "alpha: boom"));
    }

    #[test]
    fn inspected_files_and_logs_for_other_services_are_ignored() {
        let mut s = state();
        s.move_selection(1);
        s.goto(Screen::Logs);
        let a = id(&s, "alpha");
        let b = id(&s, "beta");
        apply(
            &mut s,
            Event::Files {
                id: b.clone(),
                entries: vec![],
            },
        );
        assert!(!s.files_listed);
        apply(
            &mut s,
            Event::LogLines {
                id: b,
                lines: vec!["x".into()],
                reset: false,
            },
        );
        assert!(s.logs.lines.is_empty());
        apply(
            &mut s,
            Event::LogLines {
                id: a.clone(),
                lines: vec!["1".into(), "2".into()],
                reset: false,
            },
        );
        apply(
            &mut s,
            Event::LogLines {
                id: a.clone(),
                lines: vec!["3".into()],
                reset: false,
            },
        );
        assert_eq!(s.logs.lines, ["1", "2", "3"]);
        apply(
            &mut s,
            Event::LogLines {
                id: a,
                lines: vec!["new".into()],
                reset: true,
            },
        );
        assert_eq!(s.logs.lines, ["new"]);
    }

    #[test]
    fn older_pages_replace_the_live_log_until_newer_returns_to_it() {
        let mut s = state();
        s.move_selection(1);
        s.goto(Screen::Logs);
        let id = s.logs.target.clone().unwrap();
        assert!(s.newer_logs().is_empty());
        assert!(matches!(
            &s.older_logs()[..],
            [Request::LogPage { before: None, .. }]
        ));
        assert!(!s.logs.following);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("@4000000000000001.s"), "long ago\n").unwrap();
        std::fs::write(dir.path().join("current"), "now\n").unwrap();
        let page = runkit_core::older_page(dir.path(), None).unwrap();
        apply(&mut s, Event::LogPage { id, page });
        assert_eq!(s.logs.lines, ["long ago"]);
        assert!(matches!(
            &s.newer_logs()[..],
            [Request::Logs { follow: true, .. }]
        ));
    }

    #[test]
    fn log_buffer_is_capped() {
        let mut s = state();
        s.move_selection(1);
        s.goto(Screen::Logs);
        let a = id(&s, "alpha");
        let lines = (0..LOG_LINES_MAX + 5).map(|i| i.to_string()).collect();
        apply(
            &mut s,
            Event::LogLines {
                id: a,
                lines,
                reset: false,
            },
        );
        assert_eq!(s.logs.lines.len(), LOG_LINES_MAX);
        assert_eq!(s.logs.lines[0], "5");
    }

    #[test]
    fn files_list_opens_the_first_file_and_caches_reads() {
        let mut s = state();
        s.move_selection(1);
        let a = id(&s, "alpha");
        let entry = |rel: &str, kind| FileEntry {
            rel: rel.into(),
            kind,
            size: 1,
            mode: 0o644,
            uid: 0,
            gid: 0,
        };
        let out = apply(
            &mut s,
            Event::Files {
                id: a.clone(),
                entries: vec![entry("conf", FileKind::Dir), entry("run", FileKind::File)],
            },
        );
        assert!(matches!(&out[..], [Request::ReadFile { rel, .. }] if rel == "run"));
        assert!(s.files_listed);
        apply(
            &mut s,
            Event::FileRead {
                id: a,
                rel: "run".into(),
                result: Err("too large".into()),
            },
        );
        assert!(s.open_file("run").is_empty(), "cached, not re-read");
        assert!(matches!(
            &s.open_file("conf")[..],
            [Request::ReadFile { .. }]
        ));
    }

    #[test]
    fn refresh_on_config_drops_the_file_cache() {
        let mut s = state();
        s.move_selection(1);
        s.goto(Screen::Config);
        s.files_listed = true;
        s.file_views.insert("run".into(), Err("x".into()));
        let out = s.refresh();
        assert!(matches!(
            &out[..],
            [Request::Refresh, Request::ListFiles(_)]
        ));
        assert!(s.file_views.is_empty() && !s.files_listed);
    }

    #[test]
    fn a_changed_selected_service_invalidates_the_file_cache() {
        let mut s = state();
        s.move_selection(1);
        s.goto(Screen::Config);
        s.files_listed = true;
        let snap = snapshot(vec![
            svc("alpha", Scope::System),
            svc("beta", Scope::System),
            svc("gamma", user_scope()),
        ]);
        let out = apply(&mut s, Event::Snapshot(snap));
        assert!(matches!(&out[..], [Request::ListFiles(_)]));
        assert!(!s.files_listed);
    }

    #[test]
    fn warnings_errors_and_stop_are_kept_as_messages() {
        let mut s = state();
        apply(&mut s, Event::Warning("w".into()));
        apply(&mut s, Event::Error("bad \x1b[2J".into()));
        assert_eq!(s.messages[0].level, Level::Warn);
        assert!(!s.messages[1].text.contains('\x1b'));
        s.move_selection(1);
        s.request_op(Operation::Stop);
        apply(&mut s, Event::Stopped);
        assert!(s.stopped && s.pending.is_none());
        assert_eq!(s.messages.last().unwrap().level, Level::Error);
        assert!(
            s.request_op(Operation::Stop).is_empty(),
            "no plan to a dead engine"
        );
    }

    #[test]
    fn messages_and_toasts_are_capped() {
        let mut s = state();
        for i in 0..MESSAGES_MAX + 10 {
            s.note(Level::Info, &i.to_string());
        }
        assert_eq!(s.messages.len(), MESSAGES_MAX);
        assert_eq!(s.toasts.len(), TOASTS_MAX);
        let id = s.toasts[0].id;
        s.dismiss_toast(id);
        assert_eq!(s.toasts.len(), TOASTS_MAX - 1);
    }

    #[test]
    fn settings_apply_validates_and_reconfigures() {
        let mut s = state();
        s.settings.poll = "50".into();
        assert!(s.settings_apply().is_empty());
        assert!(s.settings.error.is_some());
        s.settings.poll = "5000 ms".into();
        s.settings.user_svdirs = "~/svc, /srv/svc".into();
        let out = s.settings_apply();
        let [Request::Reconfigure(c)] = &out[..] else {
            panic!("expected Reconfigure")
        };
        assert_eq!(c.poll_ms, 5000);
        assert_eq!(
            c.user_svdirs,
            [PathBuf::from("/home/user/svc"), "/srv/svc".into()]
        );
        s.settings.user_svdirs = "relative".into();
        assert!(s.settings_apply().is_empty() && s.settings.error.is_some());
    }

    #[test]
    fn the_engine_never_gets_the_escalate_setting() {
        let mut s = state();
        s.cfg.escalate = Some(runkit_core::EscKind::Doas);
        let out = s.settings_apply();
        assert!(matches!(&out[..], [Request::Reconfigure(c)] if c.escalate.is_none()));
        assert_eq!(
            s.cfg.escalate,
            Some(runkit_core::EscKind::Doas),
            "kept for saving"
        );
    }

    #[test]
    fn settings_save_writes_the_file_unless_config_is_overridden() {
        let fx = runkit_core::testkit::FixtureRoot::new();
        let paths = fx.paths();
        let mut s = GuiState::new(Config::defaults(&paths.home), paths.clone(), false);
        s.settings.poll = "3000".into();
        let out = s.settings_save();
        assert!(
            matches!(&out[..], [Request::Reconfigure(c)] if c.poll_ms == 3000),
            "{:?}",
            s.settings.error
        );
        assert_eq!(Config::load(&paths).unwrap().poll_ms, 3000);
        s.config_override = true;
        assert!(s.settings_save().is_empty());
        assert!(s.settings.error.as_deref().unwrap().contains("--config"));
    }

    #[test]
    fn real_engine_on_a_fixture_root_never_runs_a_script() {
        use runkit_core::testkit::{FakeRunner, FixtureRoot};
        let mut fx = FixtureRoot::new();
        fx.available("alpha").link("alpha", "default");
        let (paths, cfg) = (fx.paths(), Config::defaults(&fx.paths().home));
        let runner = Arc::new(FakeRunner::new());
        let engine = runkit_core::spawn(cfg.clone(), paths.clone(), runner.clone());
        let mut s = GuiState::new(cfg, paths, false);
        let wait = Duration::from_secs(5);
        while s.snap.is_none() {
            apply(
                &mut s,
                engine.rx.recv_timeout(wait).expect("first snapshot"),
            );
        }
        assert_eq!(names(&s), ["alpha"]);
        s.move_selection(1);
        for r in s.request_op(Operation::Enable(Target::Default)) {
            engine.tx.send(r).unwrap();
        }
        // Planned is Ok (direct) or refused; either way no script reaches a runner.
        let ev = engine.rx.recv_timeout(wait).expect("planned");
        let out = apply(&mut s, ev);
        assert!(out.is_empty());
        assert!(s.confirm.is_some() || s.blocked.is_some() || !s.messages.is_empty());
        assert!(runner.calls().is_empty(), "nothing escalated");
        engine.tx.send(Request::Shutdown).unwrap();
    }

    #[test]
    fn theme_preview_apply_revert_reset() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gui.toml");
        let mut s = state();
        s.gui_prefs = Some(file.clone());
        s.config_override = true;
        s.goto(Screen::Appearance);
        s.perform(Action::ThemePreview(1));
        assert_eq!(s.theme().id, "foundry");
        assert_eq!(s.theme_active, theme::DEFAULT_ID);
        assert!(!file.exists());
        s.perform(Action::ThemeRevert);
        assert_eq!((s.theme().id, s.theme_cursor), (theme::DEFAULT_ID, 0));
        s.perform(Action::ThemePreview(2));
        s.perform(Action::ThemeApply);
        assert_eq!((s.theme_active, s.theme_preview), ("paper", None));
        assert_eq!(prefs::load(&file).theme, "paper", "saved despite --config");
        s.perform(Action::ThemePreview(1));
        s.goto(Screen::Dashboard);
        assert_eq!(
            (s.theme().id, s.theme_cursor),
            ("paper", 2),
            "auto-reverted"
        );
        s.perform(Action::ThemeReset);
        assert_eq!(s.theme_active, theme::DEFAULT_ID);
        assert_eq!(prefs::load(&file), Prefs::default());
    }

    #[test]
    fn mode_and_accent_follow_preview_apply_revert_reset() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gui.toml");
        let mut s = state();
        s.gui_prefs = Some(file.clone());
        s.goto(Screen::Appearance);
        let lumen = theme::THEMES.iter().position(|t| t.id == "lumen").unwrap();
        s.perform(Action::ThemePreview(lumen));
        s.perform(Action::ModePreview(Mode::Dark));
        s.perform(Action::AccentPreview(Accent::Green));
        assert_eq!((s.mode(), s.accent()), (Mode::Dark, Accent::Green));
        assert!(
            s.appearance_pending() && !file.exists(),
            "preview is not saved"
        );
        s.perform(Action::ThemeRevert);
        assert_eq!((s.mode(), s.accent()), (Mode::Auto, Accent::Blue));
        assert!(!s.appearance_pending());
        s.perform(Action::ModePreview(Mode::Light));
        assert!(s.appearance_pending(), "a mode alone is pending");
        s.perform(Action::ModePreview(Mode::Auto));
        assert!(!s.appearance_pending(), "back to the saved value");
        s.perform(Action::ThemePreview(lumen));
        s.perform(Action::ModePreview(Mode::Dark));
        s.perform(Action::AccentPreview(Accent::Pink));
        s.perform(Action::ThemeApply);
        let saved = prefs::load(&file);
        assert_eq!(
            (saved.theme, saved.mode, saved.accent),
            ("lumen", Mode::Dark, Accent::Pink)
        );
        s.perform(Action::AccentPreview(Accent::Orange));
        s.goto(Screen::Dashboard);
        assert_eq!(
            s.accent(),
            Accent::Pink,
            "leaving Appearance reverts the preview"
        );
        s.perform(Action::ThemeReset);
        assert_eq!(prefs::load(&file), Prefs::default());
        assert_eq!((s.mode(), s.accent()), (Mode::Auto, Accent::Blue));
    }

    #[test]
    fn theme_save_failure_keeps_the_theme_and_toasts() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("f");
        std::fs::write(&blocker, "x").unwrap();
        let mut s = state();
        s.gui_prefs = Some(blocker.join("gui.toml"));
        s.perform(Action::ThemePreview(1));
        s.perform(Action::ThemeApply);
        assert_eq!(s.theme_active, "foundry");
        assert!(s.toasts.iter().any(|t| t.level == Level::Error));
    }

    fn helper_plan(id: &ServiceId) -> Plan {
        let mut p = plan_for(id, Operation::Enable(Target::Default));
        p.script = Some(Script {
            text: "echo".into(),
            nonce: "0".repeat(32),
            steps: vec![
                "enable alpha (default runlevel)".into(),
                "start alpha".into(),
            ],
            actions: vec![
                Step::Enable {
                    name: "alpha".into(),
                    runlevel: "default".into(),
                },
                Step::Sv {
                    name: "alpha".into(),
                    cmd: runkit_core::helper::SvCmd::Start,
                    wait: true,
                },
            ],
        });
        p
    }

    /// A state with the helper installed and the confirm dialog open on `plan`.
    fn confirming(plan: impl FnOnce(&ServiceId) -> Plan) -> GuiState {
        let mut s = state();
        s.helper_ok = true;
        s.root_mode = false;
        s.move_selection(1);
        let a = id(&s, "alpha");
        s.request_op(Operation::Enable(Target::Default));
        apply(&mut s, Event::Planned(Ok(plan(&a))));
        assert!(s.confirm.is_some() && s.blocked.is_none());
        s
    }

    #[test]
    fn a_privileged_plan_becomes_a_helper_job_and_cannot_be_dismissed() {
        let mut s = confirming(helper_plan);
        assert!(s.accept(Instant::now()).is_empty(), "no direct steps");
        let job = s.job.take().expect("job");
        assert_eq!((job.steps.len(), job.ops.len()), (2, 1));
        assert!(s.modal_open() && s.close_modal() && s.running.is_some());
        assert!(
            s.request_op(Operation::Stop).is_empty(),
            "one run at a time"
        );
    }

    #[test]
    fn direct_steps_still_run_beside_the_helper() {
        let mut s = confirming(|id| {
            let mut p = helper_plan(id);
            p.direct = vec![(
                id.clone(),
                DirectStep::Unlink {
                    link: "/tmp/x".into(),
                },
            )];
            p
        });
        let out = s.accept(Instant::now());
        assert!(matches!(&out[..], [Request::RunDirect(p)] if p.script.is_none()));
        assert!(s.job.is_some());
    }

    #[test]
    fn the_report_is_honest_about_every_step() {
        use HelperOutcome::*;
        let table = [
            (Success, vec![1, 2], "Done", ["done", "done"]),
            (
                Failed { step: 2 },
                vec![1],
                "Partly done",
                ["done", "failed"],
            ),
            (Failed { step: 1 }, vec![], "Failed", ["failed", "not run"]),
            (Denied, vec![], "Not authorised", ["not run", "not run"]),
            (NotRun, vec![], "Not run", ["not run", "not run"]),
            (Unknown, vec![1], "Outcome unknown", ["done", "unknown"]),
        ];
        for (outcome, ok, title, states) in table {
            let mut s = confirming(helper_plan);
            s.accept(Instant::now());
            let mut r = HelperReport::new(outcome, "why");
            r.ok = ok;
            let out = s.helper_done(r);
            assert!(matches!(&out[..], [Request::Executed(ids, None)] if ids.len() == 1));
            let report = s.report.as_ref().expect("report");
            assert_eq!(report.title, title);
            assert!(report.summary.contains("why"));
            for (line, state) in report.lines.iter().zip(states) {
                assert!(line.ends_with(&format!(": {state}")), "{outcome:?}: {line}");
            }
            assert!(s.close_modal() && s.report.is_none() && !s.modal_open());
        }
    }

    #[test]
    fn without_a_usable_helper_the_plan_is_refused_as_before() {
        let cases: [fn(&mut GuiState, &mut Plan); 3] = [
            |s, _| s.helper_ok = false,
            |s, _| s.root_mode = true,
            |_, p| p.script.as_mut().unwrap().actions.clear(),
        ];
        for break_it in cases {
            let mut s = state();
            s.helper_ok = true;
            s.root_mode = false;
            s.move_selection(1);
            let mut p = helper_plan(&id(&s, "alpha"));
            break_it(&mut s, &mut p);
            s.request_op(Operation::Enable(Target::Default));
            apply(&mut s, Event::Planned(Ok(p)));
            assert!(s.blocked.is_some() && s.confirm.is_none() && s.job.is_none());
        }
    }

    #[test]
    fn sorting_by_column_and_reversing() {
        let mut s = state(); // alpha running, beta and gamma (user) down
        s.set_filter(Filter::All);
        let names = |s: &GuiState| -> String {
            s.visible()
                .iter()
                .map(|x| x.id.name.clone())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(names(&s), "alpha beta gamma");
        s.sort_by(SortKey::Name);
        assert!(s.sort_desc, "a second click reverses");
        assert_eq!(names(&s), "gamma beta alpha");
        s.sort_by(SortKey::Scope);
        assert!(!s.sort_desc, "another column starts ascending");
        assert_eq!(names(&s), "alpha beta gamma");
        s.perform(Action::ReverseSort);
        assert_eq!(names(&s), "gamma beta alpha");
        s.sort_by(SortKey::State);
        assert_eq!(names(&s), "alpha beta gamma", "running first");
        s.sort_by(SortKey::Enabled);
        assert_eq!(names(&s), "alpha beta gamma", "all enabled: by name");
    }

    #[test]
    fn uptime_sorts_longest_first_and_unknown_last() {
        let mut s = state();
        s.set_filter(Filter::All);
        let at = |secs| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        let mut snap = (**s.snap.as_ref().unwrap()).clone();
        snap.taken_at = at(1000);
        for x in &mut snap.services {
            x.run = match x.id.name.as_str() {
                "beta" => RunState::Down {
                    since: at(100),
                    want_up: false,
                },
                "gamma" => RunState::Down {
                    since: at(500),
                    want_up: false,
                },
                _ => RunState::Unsupervised,
            };
        }
        apply(&mut s, Event::Snapshot(Arc::new(snap)));
        s.sort_by(SortKey::Uptime);
        let names: Vec<_> = s.visible().iter().map(|x| x.id.name.clone()).collect();
        assert_eq!(names, ["beta", "gamma", "alpha"]);
        assert_eq!(SortKey::Uptime.aria(false), "descending");
        assert_eq!(SortKey::Name.aria(false), "ascending");
    }

    #[test]
    fn the_sort_keys_cycle_the_columns() {
        let mut s = state();
        let mut seen = vec![];
        for _ in SortKey::ALL {
            s.perform(Action::CycleSort);
            seen.push(s.sort);
        }
        assert_eq!(seen.last(), Some(&SortKey::Name), "wraps around");
        assert_eq!(seen.len(), 5);
        assert_eq!(seen[0], SortKey::Scope);
    }

    fn request(out: Vec<Request>) -> Vec<String> {
        match out.as_slice() {
            [Request::Plan(r)] => r.iter().map(|(id, _)| id.name.clone()).collect(),
            [] => vec![],
            _ => panic!("expected one Plan request"),
        }
    }

    #[test]
    fn actions_go_to_the_ticked_services_that_are_listed() {
        let mut s = state();
        s.set_filter(Filter::All);
        s.move_selection(1); // cursor on alpha
        let gamma = id(&s, "gamma");
        let beta = id(&s, "beta");
        s.toggle_mark(&gamma);
        s.toggle_mark(&beta);
        assert_eq!(request(s.request_op(Operation::Stop)), ["beta", "gamma"]);
        s.pending = None;
        s.set_filter(Filter::SystemEnabled);
        assert_eq!(request(s.request_op(Operation::Stop)), ["beta"]);
        s.pending = None;
        s.set_search("alpha".into());
        assert!(
            request(s.request_op(Operation::Stop)).is_empty(),
            "not alpha"
        );
        s.set_search(String::new());
        s.screen = Screen::Details;
        assert_eq!(request(s.request_op(Operation::Stop)), ["alpha"]);
    }

    #[test]
    fn protected_and_infrastructure_services_cannot_be_ticked() {
        let mut s = state();
        let mut snap = (**s.snap.as_ref().unwrap()).clone();
        snap.services[0].protected = true;
        snap.services[1].infra = true;
        apply(&mut s, Event::Snapshot(Arc::new(snap)));
        s.set_filter(Filter::All);
        let (alpha, beta) = (id(&s, "alpha"), id(&s, "beta"));
        s.toggle_mark(&alpha);
        s.toggle_mark(&beta);
        assert!(s.marked.is_empty());
        s.mark_all();
        assert_eq!(s.marked.len(), 1, "only gamma");
        s.mark_all();
        assert!(s.marked.is_empty(), "again: none");
    }

    #[test]
    fn a_snapshot_unticks_what_is_gone_or_protected_now() {
        let mut s = state();
        s.set_filter(Filter::All);
        s.mark_all();
        assert_eq!(s.marked.len(), 3);
        let mut snap = (**s.snap.as_ref().unwrap()).clone();
        snap.services.remove(0);
        snap.services[0].protected = true;
        apply(&mut s, Event::Snapshot(Arc::new(snap)));
        assert_eq!(s.marked.len(), 1);
    }

    #[test]
    fn escape_clears_the_search_then_the_ticks() {
        let mut s = state();
        s.mark_all();
        s.set_search("a".into());
        s.perform(Action::Back);
        assert!(s.search.is_empty() && !s.marked.is_empty());
        s.perform(Action::Back);
        assert!(s.marked.is_empty());
    }

    #[test]
    fn running_a_plan_unticks_its_services_only() {
        let mut s = state();
        s.mark_all();
        let alpha = id(&s, "alpha");
        s.request_op(Operation::Stop);
        apply(
            &mut s,
            Event::Planned(Ok(plan_for(&alpha, Operation::Stop))),
        );
        s.accept(Instant::now());
        assert!(!s.marked.contains(&alpha));
        assert_eq!(s.marked.len(), 1);
    }

    #[test]
    fn more_steps_than_the_helper_takes_are_refused_before_anything_runs() {
        let mut s = state();
        s.helper_ok = true;
        s.root_mode = false;
        let alpha = id(&s, "alpha");
        let mut p = script_plan(&alpha);
        let one = Step::AdminDown {
            name: "alpha".into(),
            on: true,
        };
        p.script.as_mut().unwrap().actions = vec![one.clone(); MAX_STEPS];
        s.select(Some(alpha.clone()));
        s.request_op(Operation::Stop);
        apply(&mut s, Event::Planned(Ok(p.clone())));
        assert!(s.confirm.is_some(), "the limit itself is fine");
        s.confirm = None;
        p.script.as_mut().unwrap().actions.push(one);
        s.select(Some(alpha.clone()));
        s.request_op(Operation::Stop);
        apply(&mut s, Event::Planned(Ok(p)));
        assert!(s.confirm.is_none());
        assert!(s.messages.last().unwrap().text.contains("fewer services"));
    }
}
