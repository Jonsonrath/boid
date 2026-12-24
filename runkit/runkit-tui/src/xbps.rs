//! State and key handling of the xbps-src screen (repository, packages, template generator,
//! build manager). No terminal I/O: the screen is `ui/xbps.rs`, the editor suspend is in
//! `privileged.rs`, and the main loop only runs the [`EditJob`] this state asks for.
//!
//! xbps-src never runs as root and nothing here escalates. Builds stream through a `Receiver`
//! that [`XbpsState::poll`] drains every loop turn; at most one runs at a time and it is
//! cancelled when the state is dropped (quit, signal, error).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use runkit_core::xbps_src::{
    self as xs, Build, BuildEvent, BuildState, BuildStyle, Error, LogEntry, PkgInfo, Repo,
    RepoStatus, TemplateSpec, VOID_PACKAGES_URL,
};
use runkit_core::{Paths, RealRunner, display_safe, read_bounded};

use crate::app::Level;

const LOG_MAX: usize = 10_000;
const LOG_FILE_MAX: usize = 4 * 1024 * 1024;
const TEMPLATE_MAX: usize = 1024 * 1024;
const PAGE: usize = 10;
/// Upper bound for waiting on a cancelled build at exit (the core kills it after 5 s).
const EXIT_WAIT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Packages,
    Generator,
    Builds,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Overview, Tab::Packages, Tab::Generator, Tab::Builds];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Packages => "Packages",
            Tab::Generator => "Generator",
            Tab::Builds => "Builds",
        }
    }

    fn step(self, by: usize) -> Tab {
        let at = Tab::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Tab::ALL[(at + by) % Tab::ALL.len()]
    }
}

/// A scrollable log. `scroll` counts lines up from the end; following keeps it at 0.
#[derive(Debug, Clone)]
pub struct LogView {
    pub lines: Vec<String>,
    pub scroll: usize,
    pub follow: bool,
}

impl LogView {
    pub fn new(lines: Vec<String>) -> LogView {
        LogView {
            lines,
            scroll: 0,
            follow: true,
        }
    }

    pub fn push(&mut self, line: String) {
        self.lines.push(line);
        if self.lines.len() > LOG_MAX {
            self.lines.remove(0);
        }
        // A scrolled view stays on the same lines while new ones arrive.
        if !self.follow {
            self.scroll = (self.scroll + 1).min(self.lines.len().saturating_sub(1));
        }
    }

    pub fn up(&mut self, n: usize) {
        self.scroll = (self.scroll + n).min(self.lines.len().saturating_sub(1));
        self.follow = false;
    }

    pub fn down(&mut self, n: usize) {
        self.scroll = self.scroll.saturating_sub(n);
        self.follow = self.scroll == 0;
    }

    pub fn end(&mut self) {
        self.scroll = 0;
        self.follow = true;
    }

    pub fn top(&mut self) {
        self.up(usize::MAX / 2);
    }

    /// The `rows` lines shown at the current scroll.
    pub fn window(&self, rows: usize) -> &[String] {
        // Never scrolls past the first page: the window always holds `rows` lines if there are that many.
        let end =
            (self.lines.len() - self.scroll.min(self.lines.len())).max(rows.min(self.lines.len()));
        &self.lines[end.saturating_sub(rows)..end]
    }

    fn key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up | KeyCode::Char('k') => self.up(1),
            KeyCode::Down | KeyCode::Char('j') => self.down(1),
            KeyCode::PageUp => self.up(PAGE),
            KeyCode::PageDown => self.down(PAGE),
            KeyCode::Home | KeyCode::Char('g') => self.top(),
            KeyCode::End | KeyCode::Char('G') => self.end(),
            _ => {}
        }
    }
}

/// The build shown on the Builds tab: running or the last one that finished.
#[derive(Debug, Clone)]
pub struct BuildView {
    /// Package name, or `binary-bootstrap`.
    pub pkg: String,
    pub state: BuildState,
    pub elapsed: Duration,
    pub log: LogView,
    pub log_path: PathBuf,
    /// Exit status (`None`: killed by a signal) and duration, once finished.
    pub finished: Option<(Option<i32>, Duration)>,
    pub binpkgs: Vec<PathBuf>,
}

/// Form fields: `(key, advanced)`. Required fields first.
pub const FIELDS: [(&str, bool); 16] = [
    ("pkgname", false),
    ("version", false),
    ("short_desc", false),
    ("license", false),
    ("homepage", false),
    ("maintainer", false),
    ("build_style", false),
    ("distfiles", false),
    ("checksum", false),
    ("hostmakedepends", true),
    ("makedepends", true),
    ("depends", true),
    ("checkdepends", true),
    ("configure_args", true),
    ("go_import_path", true),
    ("revision", true),
];
const STYLE_ROW: usize = 6;
const REQUIRED: usize = 9;
const STYLES: [BuildStyle; 9] = [
    BuildStyle::None,
    BuildStyle::GnuConfigure,
    BuildStyle::Cmake,
    BuildStyle::Meson,
    BuildStyle::Cargo,
    BuildStyle::Go,
    BuildStyle::Python3,
    BuildStyle::Qmake,
    BuildStyle::GnuMakefile,
];

#[derive(Debug, Clone)]
pub struct Form {
    pub vals: [String; FIELDS.len()],
    pub style: usize,
    pub advanced: bool,
    pub cursor: usize,
    pub editing: bool,
}

impl Form {
    pub fn new() -> Form {
        let mut vals: [String; FIELDS.len()] = Default::default();
        vals[FIELDS.len() - 1] = "1".into();
        Form {
            vals,
            style: 0,
            advanced: false,
            cursor: 0,
            editing: false,
        }
    }

    /// Rows shown: the required ones, or all with the advanced section toggled on.
    pub fn rows(&self) -> usize {
        if self.advanced {
            FIELDS.len()
        } else {
            REQUIRED
        }
    }

    pub fn style_name(&self) -> &'static str {
        STYLES[self.style].name().unwrap_or("(none)")
    }

    fn val(&self, key: &str) -> &str {
        let i = FIELDS.iter().position(|f| f.0 == key).unwrap_or(0);
        self.vals[i].trim()
    }

    pub fn spec(&self) -> TemplateSpec {
        let list = |k| self.val(k).split_whitespace().map(String::from).collect();
        let opt = |k| Some(self.val(k).to_owned()).filter(|v| !v.is_empty());
        let s = |k| self.val(k).to_owned();
        TemplateSpec {
            pkgname: s("pkgname"),
            version: s("version"),
            revision: self.val("revision").parse().unwrap_or(0),
            short_desc: s("short_desc"),
            homepage: s("homepage"),
            license: s("license"),
            maintainer: s("maintainer"),
            distfiles: list("distfiles"),
            checksum: list("checksum"),
            build_style: STYLES[self.style],
            hostmakedepends: list("hostmakedepends"),
            makedepends: list("makedepends"),
            depends: list("depends"),
            checkdepends: list("checkdepends"),
            configure_args: opt("configure_args"),
            go_import_path: opt("go_import_path"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Clone,
    Bootstrap,
    Build(String),
    CancelBuild,
    Overwrite { pkg: String, text: String },
}

/// A confirmation prompt; keys are ignored for a moment after it opens.
#[derive(Debug, Clone)]
pub struct Ask {
    pub action: Action,
    pub text: String,
    opened: Instant,
}

/// Work the main loop does with the terminal suspended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditJob {
    Template(PathBuf),
    New { tmp: PathBuf, pkg: String },
}

impl EditJob {
    pub fn path(&self) -> &Path {
        match self {
            EditJob::Template(p) | EditJob::New { tmp: p, .. } => p,
        }
    }
}

pub struct XbpsState {
    pub tab: Tab,
    pub path: PathBuf,
    home: PathBuf,
    pub log_dir: PathBuf,
    /// `$EDITOR`; without it the generator writes the rendered text as is.
    pub editor: Option<String>,
    pub path_edit: Option<String>,
    pub loaded: bool,
    pub repo: Option<Repo>,
    pub error: Option<String>,
    pub status: Option<RepoStatus>,
    pub missing: Vec<&'static str>,
    pub history: Vec<LogEntry>,
    pub pkgs: Vec<String>,
    pub filter: String,
    pub filtering: bool,
    pub cursor: usize,
    pub info: Option<Result<PkgInfo, String>>,
    pub binpkgs: Vec<PathBuf>,
    pub form: Form,
    pub build: Option<BuildView>,
    handle: Option<(Build, Receiver<BuildEvent>)>,
    started: Option<Instant>,
    pub show_history: bool,
    pub hist_cursor: usize,
    pub hist_view: Option<(String, LogView)>,
    pub ask: Option<Ask>,
    pub cloning: Option<Receiver<Result<(), String>>>,
    edit: Option<EditJob>,
    /// A message for the status line; `App` drains it.
    pub notice: Option<(Level, String)>,
}

impl XbpsState {
    pub fn new(paths: &Paths) -> XbpsState {
        XbpsState {
            tab: Tab::Overview,
            path: xs::default_path(None, &paths.home),
            home: paths.home.clone(),
            log_dir: xs::log_dir(paths),
            editor: None,
            path_edit: None,
            loaded: false,
            repo: None,
            error: None,
            status: None,
            missing: Vec::new(),
            history: Vec::new(),
            pkgs: Vec::new(),
            filter: String::new(),
            filtering: false,
            cursor: 0,
            info: None,
            binpkgs: Vec::new(),
            form: Form::new(),
            build: None,
            handle: None,
            started: None,
            show_history: false,
            hist_cursor: 0,
            hist_view: None,
            ask: None,
            cloning: None,
            edit: None,
            notice: None,
        }
    }

    pub fn running(&self) -> bool {
        self.handle.is_some()
    }

    /// A text box has focus (or a prompt is open): the screen must consume every key.
    pub fn typing(&self) -> bool {
        self.ask.is_some() || self.path_edit.is_some() || self.filtering || self.form.editing
    }

    fn say(&mut self, level: Level, text: impl Into<String>) {
        self.notice = Some((level, text.into()));
    }

    pub fn take_edit(&mut self) -> Option<EditJob> {
        self.edit.take()
    }

    // ---- data --------------------------------------------------------------------------------

    /// Re-reads the checkout, the logs and the selected package. Synchronous: a few `git` calls
    /// (10 s timeout each) and one `readdir`.
    pub fn refresh(&mut self) {
        self.loaded = true;
        self.missing = xs::missing_tools();
        self.history = xs::list_logs(&self.log_dir);
        match Repo::open(&self.path) {
            Ok(repo) => {
                self.status = Some(repo.status(&RealRunner));
                self.pkgs = xs::list_packages(&repo);
                self.repo = Some(repo);
                self.error = None;
            }
            Err(e) => {
                self.repo = None;
                self.status = None;
                self.pkgs.clear();
                self.error = Some(e.to_string());
            }
        }
        self.cursor = self.cursor.min(self.visible().len().saturating_sub(1));
        self.load_info();
    }

    /// Package names matching the filter (case-insensitive substring).
    pub fn visible(&self) -> Vec<&str> {
        let q = self.filter.to_ascii_lowercase();
        self.pkgs
            .iter()
            .map(String::as_str)
            .filter(|p| p.contains(&q))
            .collect()
    }

    pub fn selected(&self) -> Option<String> {
        self.visible().get(self.cursor).map(|p| (*p).to_owned())
    }

    /// The newest build log of `pkg`.
    pub fn last_build(&self, pkg: &str) -> Option<&LogEntry> {
        self.history.iter().find(|l| l.pkg == pkg)
    }

    fn load_info(&mut self) {
        self.info = None;
        self.binpkgs.clear();
        let (Some(repo), Some(name)) = (&self.repo, self.selected()) else {
            return;
        };
        match xs::read_info(repo, &name) {
            Ok(i) => {
                self.binpkgs = xs::find_binpkgs(repo, &name, &i.version, &i.revision);
                self.info = Some(Ok(i));
            }
            Err(e) => self.info = Some(Err(e.to_string())),
        }
    }

    fn move_cursor(&mut self, by: isize) {
        let last = self.visible().len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(by).min(last);
        self.load_info();
    }

    // ---- builds ------------------------------------------------------------------------------

    fn ask(&mut self, action: Action) {
        let path = display_safe(&self.path.to_string_lossy()).into_owned();
        let text = match &action {
            Action::Clone => format!(
                "Clone {VOID_PACKAGES_URL} into {path}? (git clone --depth 1, needs the network)"
            ),
            Action::Bootstrap => format!(
                "Run ./xbps-src binary-bootstrap in {path}? It downloads packages and can take minutes."
            ),
            Action::Build(p) => format!(
                "Build {p}? Runs ./xbps-src pkg {p} as your user. Templates are shell code: build only templates you trust."
            ),
            Action::CancelBuild => "Cancel the running build? (SIGINT, SIGKILL after 5 s)".into(),
            Action::Overwrite { pkg, .. } => format!(
                "srcpkgs/{pkg}/template already exists. Overwrite it with the generated text?"
            ),
        };
        self.ask = Some(Ask {
            action,
            text,
            opened: Instant::now(),
        });
    }

    fn accept(&mut self) {
        let Some(a) = self.ask.take() else { return };
        match a.action {
            Action::Clone => {
                let (tx, rx) = channel();
                let dest = self.path.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(xs::clone(&RealRunner, &dest).map_err(|e| e.to_string()));
                });
                self.cloning = Some(rx);
            }
            Action::Bootstrap => self.start(true, "binary-bootstrap"),
            Action::Build(p) => self.start(false, &p),
            Action::CancelBuild => {
                if let Some((b, _)) = &self.handle {
                    b.cancel();
                }
            }
            Action::Overwrite { pkg, text } => self.store(&pkg, &text, true),
        }
    }

    fn start(&mut self, bootstrap: bool, pkg: &str) {
        if self.handle.is_some() {
            return self.say(Level::Warn, "a build is already running");
        }
        let Some(repo) = &self.repo else {
            return self.say(Level::Error, "no void-packages checkout");
        };
        let r = if bootstrap {
            repo.bootstrap(&self.log_dir)
        } else {
            repo.build(pkg, &self.log_dir)
        };
        match r {
            Ok((b, rx)) => {
                self.build = Some(BuildView {
                    pkg: pkg.to_owned(),
                    state: BuildState::Preparing,
                    elapsed: Duration::ZERO,
                    log: LogView::new(Vec::new()),
                    log_path: b.log.clone(),
                    finished: None,
                    binpkgs: Vec::new(),
                });
                self.handle = Some((b, rx));
                self.started = Some(Instant::now());
                self.tab = Tab::Builds;
                self.show_history = false;
            }
            Err(e) => self.say(Level::Error, e.to_string()),
        }
    }

    /// Drains build and clone events; called every loop turn.
    pub fn poll(&mut self) {
        if let Some(rx) = &self.cloning {
            match rx.try_recv() {
                Ok(r) => {
                    self.cloning = None;
                    match r {
                        Ok(()) => self.say(Level::Info, "cloned void-packages"),
                        Err(e) => self.say(Level::Error, format!("clone failed: {e}")),
                    }
                    self.refresh();
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.cloning = None,
            }
        }
        let Some((_, rx)) = &self.handle else { return };
        let events: Vec<_> = rx.try_iter().collect();
        if let (Some(v), Some(t)) = (&mut self.build, self.started) {
            v.elapsed = t.elapsed();
        }
        for ev in events {
            let Some(v) = &mut self.build else { return };
            match ev {
                BuildEvent::Line(l) => v.log.push(display_safe(&l).into_owned()),
                BuildEvent::State(s) => v.state = s,
                BuildEvent::Finished { status, duration } => {
                    v.finished = Some((status, duration));
                    v.elapsed = duration;
                    self.finish();
                }
            }
        }
    }

    fn finish(&mut self) {
        self.handle = None;
        self.started = None;
        self.history = xs::list_logs(&self.log_dir);
        let Some(v) = &mut self.build else { return };
        let ok = v.state == BuildState::Completed;
        if let (true, Some(repo)) = (ok, &self.repo)
            && let Ok(i) = xs::read_info(repo, &v.pkg)
        {
            v.binpkgs = xs::find_binpkgs(repo, &v.pkg, &i.version, &i.revision);
        }
        let (level, word) = match &v.state {
            BuildState::Completed => (Level::Info, "build completed".to_owned()),
            BuildState::Cancelled => (Level::Warn, "build cancelled".to_owned()),
            BuildState::Failed(why) => (Level::Error, format!("build failed: {why}")),
            _ => (Level::Warn, "build ended".to_owned()),
        };
        let msg = format!("{}: {word}", v.pkg);
        self.say(level, msg);
        self.load_info();
    }

    // ---- generator ---------------------------------------------------------------------------

    /// Renders the form; with `$EDITOR` set the text goes through the editor first.
    fn save(&mut self) {
        let spec = self.form.spec();
        let text = match spec.render() {
            Ok(t) => t,
            Err(e) => return self.say(Level::Error, e.to_string()),
        };
        if self.repo.is_none() {
            return self.say(Level::Error, "no void-packages checkout");
        }
        if self.editor.is_none() {
            return self.store(&spec.pkgname, &text, false);
        }
        match self.write_tmp(&spec.pkgname, &text) {
            Ok(tmp) => {
                self.edit = Some(EditJob::New {
                    tmp,
                    pkg: spec.pkgname,
                })
            }
            Err(e) => self.say(
                Level::Error,
                format!("cannot write the temporary file: {e}"),
            ),
        }
    }

    /// A private file in runkit's own state dir (not a predictable name in /tmp).
    fn write_tmp(&self, pkg: &str, text: &str) -> std::io::Result<PathBuf> {
        let dir = self.log_dir.parent().unwrap_or(&self.log_dir);
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("new-{pkg}.template"));
        let _ = fs::remove_file(&tmp);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?
            .write_all(text.as_bytes())?;
        Ok(tmp)
    }

    fn store(&mut self, pkg: &str, text: &str, overwrite: bool) {
        let Some(repo) = &self.repo else {
            return self.say(Level::Error, "no void-packages checkout");
        };
        match xs::write_template(repo, pkg, text, overwrite) {
            Ok(p) => {
                self.say(Level::Info, format!("wrote {}", p.display()));
                self.refresh();
                self.filter.clear();
                self.cursor = self.visible().iter().position(|n| *n == pkg).unwrap_or(0);
                self.load_info();
            }
            Err(Error::TemplateExists(_)) => self.ask(Action::Overwrite {
                pkg: pkg.to_owned(),
                text: text.to_owned(),
            }),
            Err(e) => self.say(Level::Error, e.to_string()),
        }
    }

    /// The main loop ran the editor on `job`'s file.
    pub fn edit_done(&mut self, job: EditJob, result: std::io::Result<bool>) {
        let ok = match result {
            Ok(true) => true,
            Ok(false) => false,
            Err(e) => return self.edit_failed(&job, &format!("cannot run the editor: {e}")),
        };
        if !ok {
            return self.edit_failed(&job, "the editor exited with an error");
        }
        match job {
            EditJob::Template(_) => {
                self.say(Level::Info, "template saved");
                self.load_info();
            }
            EditJob::New { tmp, pkg } => {
                let text = read_bounded(&tmp, TEMPLATE_MAX)
                    .map(|b| String::from_utf8_lossy(&b).into_owned());
                let _ = fs::remove_file(&tmp);
                match text {
                    Ok(t) => self.store(&pkg, &t, false),
                    Err(e) => self.say(Level::Error, format!("cannot read the edited text: {e}")),
                }
            }
        }
    }

    fn edit_failed(&mut self, job: &EditJob, why: &str) {
        // Nothing was stored: keep the form so the user can save again.
        if let EditJob::New { tmp, .. } = job {
            let _ = fs::remove_file(tmp);
        }
        self.say(Level::Error, why);
    }

    // ---- keys --------------------------------------------------------------------------------

    /// Returns whether the key was used; unused keys fall through to the global map.
    pub fn key(&mut self, key: KeyEvent, guard: Duration) -> bool {
        use KeyCode::{Backspace, Char, Enter, Esc, Left, Right};
        if let Some(a) = &self.ask {
            if a.opened.elapsed() >= guard {
                match key.code {
                    Enter | Char('y') => self.accept(),
                    Esc | Char('n') => self.ask = None,
                    _ => {}
                }
            }
            return true;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(buf) = &mut self.path_edit {
            match key.code {
                Enter => {
                    let t = std::mem::take(buf);
                    self.path_edit = None;
                    self.set_path(t.trim());
                }
                Esc => self.path_edit = None,
                Backspace => drop(buf.pop()),
                Char('u') if ctrl => buf.clear(),
                Char(c) if !ctrl => buf.push(c),
                _ => {}
            }
            return true;
        }
        if self.filtering {
            match key.code {
                Enter => self.filtering = false,
                Esc => {
                    self.filtering = false;
                    self.filter.clear();
                }
                Backspace => drop(self.filter.pop()),
                Char('u') if ctrl => self.filter.clear(),
                Char(c) if !ctrl => self.filter.push(c),
                _ => return true,
            }
            self.cursor = 0;
            self.load_info();
            return true;
        }
        if self.form.editing {
            let f = &mut self.form;
            let v = &mut f.vals[f.cursor];
            match key.code {
                Enter | Esc => f.editing = false,
                Backspace => drop(v.pop()),
                Char('u') if ctrl => v.clear(),
                Char(c) if !ctrl => v.push(c),
                _ => {}
            }
            return true;
        }
        match key.code {
            Left => self.tab = self.tab.step(Tab::ALL.len() - 1),
            Right => self.tab = self.tab.step(1),
            Char('r') => {
                self.refresh();
                self.say(Level::Info, "refreshed");
            }
            _ => return self.tab_key(key),
        }
        true
    }

    fn set_path(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.path = match text.strip_prefix("~/") {
            Some(rest) => self.home.join(rest),
            None => std::path::absolute(text).unwrap_or_else(|_| text.into()),
        };
        self.refresh();
    }

    fn tab_key(&mut self, key: KeyEvent) -> bool {
        match self.tab {
            Tab::Overview => self.overview_key(key.code),
            Tab::Packages => self.packages_key(key.code),
            Tab::Generator => self.generator_key(key.code),
            Tab::Builds => self.builds_key(key.code),
        }
    }

    fn overview_key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('p') => self.path_edit = Some(self.path.to_string_lossy().into_owned()),
            KeyCode::Char('c') if self.cloning.is_some() => {
                self.say(Level::Warn, "a clone is already running")
            }
            KeyCode::Char('c') if self.repo.is_none() && !self.path.exists() => {
                self.ask(Action::Clone)
            }
            KeyCode::Char('c') => self.say(Level::Warn, "clone needs a path that does not exist"),
            KeyCode::Char('b') if self.repo.is_none() => {
                self.say(Level::Warn, "no void-packages checkout")
            }
            KeyCode::Char('b') if self.running() => {
                self.say(Level::Warn, "a build is already running")
            }
            KeyCode::Char('b') => self.ask(Action::Bootstrap),
            _ => return false,
        }
        true
    }

    fn packages_key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Up | KeyCode::Char('k') => self.move_cursor(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_cursor(1),
            KeyCode::PageUp => self.move_cursor(-(PAGE as isize)),
            KeyCode::PageDown => self.move_cursor(PAGE as isize),
            KeyCode::Home | KeyCode::Char('g') => self.move_cursor(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.move_cursor(isize::MAX / 2),
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Char('b') | KeyCode::Enter => match self.selected() {
                None => self.say(Level::Warn, "no package selected"),
                Some(_) if self.running() => self.say(Level::Warn, "a build is already running"),
                Some(_) if !self.status.as_ref().is_some_and(|s| s.bootstrapped) => self.say(
                    Level::Warn,
                    "not bootstrapped: bootstrap on the Overview tab first",
                ),
                Some(p) => self.ask(Action::Build(p)),
            },
            KeyCode::Char('E') | KeyCode::Char('e') => self.edit_selected(),
            _ => return false,
        }
        true
    }

    fn edit_selected(&mut self) {
        let (Some(repo), Some(name)) = (&self.repo, self.selected()) else {
            return self.say(Level::Warn, "no package selected");
        };
        if self.editor.is_none() {
            return self.say(Level::Warn, "set $EDITOR to edit templates");
        }
        self.edit = Some(EditJob::Template(
            repo.path.join("srcpkgs").join(name).join("template"),
        ));
    }

    fn generator_key(&mut self, code: KeyCode) -> bool {
        let f = &mut self.form;
        match code {
            KeyCode::Up | KeyCode::Char('k') => f.cursor = f.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => f.cursor = (f.cursor + 1).min(f.rows() - 1),
            KeyCode::Enter | KeyCode::Char('e') | KeyCode::Char(' ') if f.cursor == STYLE_ROW => {
                f.style = (f.style + 1) % STYLES.len()
            }
            KeyCode::Enter | KeyCode::Char('e') => f.editing = true,
            KeyCode::Char('a') => {
                f.advanced = !f.advanced;
                f.cursor = f.cursor.min(f.rows() - 1);
            }
            KeyCode::Char('s') => self.save(),
            _ => return false,
        }
        true
    }

    fn builds_key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('h') => self.show_history = !self.show_history,
            KeyCode::Char('x') if self.running() => self.ask(Action::CancelBuild),
            KeyCode::Char('x') => self.say(Level::Warn, "no build is running"),
            KeyCode::Enter if self.show_history => self.open_log(),
            KeyCode::Up | KeyCode::Down | KeyCode::Char('k' | 'j') if self.show_history => {
                let last = self.history.len().saturating_sub(1);
                let up = matches!(code, KeyCode::Up | KeyCode::Char('k'));
                self.hist_cursor = if up {
                    self.hist_cursor.saturating_sub(1)
                } else {
                    (self.hist_cursor + 1).min(last)
                };
            }
            KeyCode::Esc if self.show_history => self.show_history = false,
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::Char('k' | 'j' | 'g' | 'G') => {
                let view = if self.show_history {
                    self.hist_view.as_mut().map(|(_, v)| v)
                } else {
                    self.build.as_mut().map(|b| &mut b.log)
                };
                if let Some(v) = view {
                    v.key(code);
                }
            }
            _ => return false,
        }
        true
    }

    /// Loads the log under the history cursor (an untrusted file: bounded read, escaped).
    fn open_log(&mut self) {
        let Some(e) = self.history.get(self.hist_cursor) else {
            return;
        };
        let name = display_safe(&e.pkg).into_owned();
        match read_bounded(&e.path, LOG_FILE_MAX) {
            Ok(b) => {
                let all: Vec<_> = String::from_utf8_lossy(&b)
                    .lines()
                    .map(|l| display_safe(l).into_owned())
                    .collect();
                let skip = all.len().saturating_sub(LOG_MAX);
                self.hist_view = Some((name, LogView::new(all[skip..].to_vec())));
            }
            Err(err) => self.say(Level::Error, format!("cannot read the log: {err}")),
        }
    }
}

impl Drop for XbpsState {
    /// A build never outlives the TUI: cancel it and wait (bounded) for it to end.
    fn drop(&mut self) {
        let Some((b, rx)) = &self.handle else { return };
        b.cancel();
        let end = Instant::now() + EXIT_WAIT;
        while Instant::now() < end {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(BuildEvent::Finished { .. })
                | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    break;
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::fs::PermissionsExt;

    use tempfile::TempDir;

    use super::*;

    pub(crate) fn fixture() -> (TempDir, PathBuf) {
        let root = TempDir::new().unwrap();
        let repo = root.path().join("void-packages");
        for p in ["foo", "bar-baz"] {
            fs::create_dir_all(repo.join("srcpkgs").join(p)).unwrap();
        }
        fs::write(
            repo.join("srcpkgs/foo/template"),
            "pkgname=foo\nversion=1.2.3\nrevision=2\nbuild_style=cargo\nshort_desc=\"Foo tool\"\ndepends=\"libc zlib\"\n",
        )
        .unwrap();
        fs::write(repo.join("srcpkgs/bar-baz/template"), "pkgname=bar-baz\n").unwrap();
        let x = repo.join("xbps-src");
        fs::write(
            &x,
            "#!/bin/sh\necho \"=> $1: running do-build\"\necho done\n",
        )
        .unwrap();
        fs::set_permissions(&x, fs::Permissions::from_mode(0o755)).unwrap();
        (root, repo)
    }

    pub(crate) fn state(repo: &Path, state_dir: &Path) -> XbpsState {
        let paths = Paths::with_env(
            state_dir,
            Some("/home/user"),
            None,
            Some(state_dir.to_str().unwrap()),
        );
        let mut x = XbpsState::new(&paths);
        x.path = repo.into();
        x.refresh();
        x.missing = vec![];
        x
    }

    fn press(x: &mut XbpsState, keys: &str) {
        for c in keys.chars() {
            x.key(KeyEvent::from(KeyCode::Char(c)), Duration::ZERO);
        }
    }

    #[test]
    fn log_view_scrolls_and_follows() {
        let mut v = LogView::new((0..20).map(|i| i.to_string()).collect());
        assert_eq!(v.window(3), ["17", "18", "19"]);
        v.up(5);
        assert!(!v.follow);
        assert_eq!(v.window(3), ["12", "13", "14"]);
        v.push("20".into());
        assert_eq!(v.window(3), ["12", "13", "14"], "a scrolled view stays put");
        v.down(100);
        assert!(v.follow && v.scroll == 0);
        v.top();
        assert_eq!(v.window(2), ["0", "1"]);
        v.end();
        assert_eq!(v.window(1), ["20"]);
    }

    #[test]
    fn packages_filter_and_info() {
        let (root, repo) = fixture();
        let mut x = state(&repo, root.path());
        assert_eq!(x.pkgs, ["bar-baz", "foo"]);
        x.tab = Tab::Packages;
        press(&mut x, "/fo");
        assert!(x.filtering);
        assert_eq!(x.visible(), ["foo"]);
        x.key(KeyEvent::from(KeyCode::Enter), Duration::ZERO);
        assert!(!x.filtering);
        let Some(Ok(i)) = &x.info else {
            panic!("no info")
        };
        assert_eq!((i.version.as_str(), i.revision.as_str()), ("1.2.3", "2"));
        // Not bootstrapped: no prompt.
        press(&mut x, "b");
        assert!(x.ask.is_none());
        assert!(x.notice.is_some());
    }

    #[test]
    fn generator_edits_cycles_and_validates() {
        let (root, repo) = fixture();
        let mut x = state(&repo, root.path());
        x.tab = Tab::Generator;
        press(&mut x, "e");
        assert!(x.typing());
        press(&mut x, "q"); // consumed by the box, not a quit
        assert_eq!(x.form.vals[0], "q");
        x.key(KeyEvent::from(KeyCode::Esc), Duration::ZERO);
        assert!(!x.typing());
        press(&mut x, "jjjjjj"); // build_style row
        assert_eq!(x.form.cursor, STYLE_ROW);
        press(&mut x, "e");
        assert_eq!(x.form.style_name(), "gnu-configure");
        assert!(!x.form.editing);
        press(&mut x, "a");
        assert_eq!(x.form.rows(), FIELDS.len());
        let probs = x.form.spec().validate();
        assert!(probs.iter().any(|p| p.starts_with("version")), "{probs:?}");
        // An invalid form is not saved.
        press(&mut x, "s");
        assert!(x.edit.is_none() && x.ask.is_none());
        assert!(!repo.join("srcpkgs/q").exists());
    }

    #[test]
    fn save_never_overwrites_silently() {
        let (root, repo) = fixture();
        let mut x = state(&repo, root.path());
        let v = &mut x.form.vals;
        let sum = "0123456789abcdef".repeat(4);
        for (i, t) in [
            "foo",
            "1.0",
            "A tool",
            "MIT",
            "https://example.org",
            "Me <me@example.org>",
            "",
            "https://example.org/foo-1.0.tar.gz",
            &sum,
        ]
        .iter()
        .enumerate()
        {
            v[i] = (*t).to_owned();
        }
        x.tab = Tab::Generator;
        press(&mut x, "s"); // no $EDITOR: stored directly, and foo exists
        let Some(Ask {
            action: Action::Overwrite { pkg, .. },
            ..
        }) = &x.ask
        else {
            panic!("expected the overwrite prompt")
        };
        assert_eq!(pkg, "foo");
        assert!(
            fs::read_to_string(repo.join("srcpkgs/foo/template"))
                .unwrap()
                .contains("Foo tool")
        );
        press(&mut x, "n");
        assert!(
            fs::read_to_string(repo.join("srcpkgs/foo/template"))
                .unwrap()
                .contains("Foo tool")
        );
        press(&mut x, "s");
        press(&mut x, "y");
        assert!(
            fs::read_to_string(repo.join("srcpkgs/foo/template"))
                .unwrap()
                .contains("A tool")
        );
    }

    #[test]
    fn a_build_streams_and_finishes() {
        if rustix::process::geteuid().is_root() {
            return; // xbps-src refuses root
        }
        let (root, repo) = fixture();
        fs::create_dir_all(repo.join("masterdir/usr")).unwrap();
        let mut x = state(&repo, root.path());
        x.tab = Tab::Packages;
        x.cursor = 1; // foo
        press(&mut x, "b");
        press(&mut x, "y");
        assert!(x.running());
        assert_eq!(x.tab, Tab::Builds);
        // Only one build at a time.
        x.start(false, "foo");
        assert!(matches!(&x.notice, Some((Level::Warn, _))));
        for _ in 0..100 {
            x.poll();
            if !x.running() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let b = x.build.as_ref().unwrap();
        assert_eq!(b.state, BuildState::Completed);
        assert_eq!(b.finished.map(|f| f.0), Some(Some(0)));
        assert!(b.log.lines.iter().any(|l| l == "done"));
        assert_eq!(x.history.len(), 1);
        assert_eq!(x.last_build("foo").map(|l| l.pkg.as_str()), Some("foo"));
    }

    #[test]
    fn dropping_the_state_cancels_the_build() {
        if rustix::process::geteuid().is_root() {
            return;
        }
        let (root, repo) = fixture();
        fs::create_dir_all(repo.join("masterdir/usr")).unwrap();
        fs::write(repo.join("xbps-src"), "#!/bin/sh\nexec sleep 30\n").unwrap();
        let mut x = state(&repo, root.path());
        x.start(false, "foo");
        assert!(x.running());
        let t = Instant::now();
        drop(x);
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "cancel was not prompt"
        );
    }
}
