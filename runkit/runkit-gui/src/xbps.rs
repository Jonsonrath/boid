//! xbps-src section: plain state and pure message handling, like `state.rs`. Blocking work (git,
//! directory scans, builds) is queued as [`Job`]s in `XbpsState::jobs`; `Dispatch::run` hands them
//! to `bridge::run_job`, whose threads answer with [`XMsg`]s that [`apply_x`] folds back in.
//! xbps-src runs as the user only: nothing here goes near a privileged path.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use runkit_core::display_safe;
use runkit_core::xbps_src::{
    self as x, BuildEvent, BuildState, BuildStyle, Error, LogEntry, PkgInfo, Repo, RepoStatus,
    TemplateSpec,
};

use crate::prefs::{self, Prefs};
use crate::state::{GuiState, Level};

/// Build output lines kept in memory.
pub const BUILD_LINES_MAX: usize = 5_000;
/// Package rows rendered at once (void-packages has thousands).
pub const PKG_SHOWN_MAX: usize = 50;
/// Bytes read from the end of a build log to view it.
pub const LOG_VIEW_MAX: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Packages,
    Template,
    Build,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Overview, Tab::Packages, Tab::Template, Tab::Build];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Overview => "Repository",
            Tab::Packages => "Packages",
            Tab::Template => "New template",
            Tab::Build => "Builds",
        }
    }
}

/// Blocking work for a bridge thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    Load {
        repo: PathBuf,
        logs: PathBuf,
    },
    Info {
        repo: PathBuf,
        name: String,
    },
    Clone(PathBuf),
    /// `pkg: None` is the bootstrap.
    Build {
        repo: PathBuf,
        logs: PathBuf,
        pkg: Option<String>,
    },
    Cancel,
    ReadLog(PathBuf),
}

#[derive(Debug)]
pub struct Loaded {
    pub status: Result<RepoStatus, String>,
    pub missing: Vec<&'static str>,
    pub packages: Vec<String>,
    pub logs: Vec<LogEntry>,
}

#[derive(Debug)]
pub enum XMsg {
    Loaded(Box<Loaded>),
    Info(Box<InfoView>),
    Cloned(Result<(), String>),
    /// The build process started (its log path) or could not.
    Started(Result<PathBuf, String>),
    Build(BuildEvent),
    LogText {
        path: PathBuf,
        text: Result<String, String>,
    },
}

/// Dialogs of this section (rendered by `views::dialogs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XConfirm {
    Clone,
    Bootstrap,
    CancelBuild,
    /// The template of this package exists.
    Overwrite(String),
}

#[derive(Debug)]
pub struct InfoView {
    pub name: String,
    pub info: Result<PkgInfo, String>,
    pub binpkgs: Vec<PathBuf>,
}

#[derive(Debug)]
pub struct BuildView {
    pub title: String,
    pub pkg: Option<String>,
    pub state: BuildState,
    pub lines: Vec<String>,
    /// Lines received so far (the view's autoscroll key; `lines` stops growing when full).
    pub received: u64,
    pub started: Instant,
    pub running: bool,
    pub finished: Option<(Option<i32>, Duration)>,
    pub log: Option<PathBuf>,
}

/// Template form fields, in `TemplateForm::vals` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum F {
    Pkgname,
    Version,
    ShortDesc,
    License,
    Homepage,
    Maintainer,
    Distfiles,
    Checksum,
    Revision,
    Hostmakedepends,
    Makedepends,
    Depends,
    Checkdepends,
    ConfigureArgs,
    GoImportPath,
}

pub const STYLES: [BuildStyle; 9] = [
    BuildStyle::GnuConfigure,
    BuildStyle::Cmake,
    BuildStyle::Meson,
    BuildStyle::Cargo,
    BuildStyle::Go,
    BuildStyle::Python3,
    BuildStyle::Qmake,
    BuildStyle::GnuMakefile,
    BuildStyle::None,
];

pub fn style_label(b: BuildStyle) -> &'static str {
    b.name().unwrap_or("none (custom do_* functions)")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateForm {
    vals: [String; 15],
    pub build_style: BuildStyle,
    pub advanced: bool,
    /// The rendered text, editable before it is saved.
    pub preview: Option<String>,
    pub error: Option<String>,
    pub saved: Option<PathBuf>,
}

impl Default for TemplateForm {
    fn default() -> TemplateForm {
        let mut vals: [String; 15] = Default::default();
        vals[F::Revision as usize] = "1".into();
        TemplateForm {
            vals,
            build_style: BuildStyle::GnuConfigure,
            advanced: false,
            preview: None,
            error: None,
            saved: None,
        }
    }
}

impl TemplateForm {
    pub fn get(&self, f: F) -> &str {
        &self.vals[f as usize]
    }

    pub fn set(&mut self, f: F, v: String) {
        self.vals[f as usize] = v;
    }

    pub fn spec(&self) -> TemplateSpec {
        let words = |f| {
            self.get(f)
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let one = |f| {
            let t = self.get(f).trim();
            (!t.is_empty()).then(|| t.to_owned())
        };
        let t = |f| self.get(f).trim().to_owned();
        TemplateSpec {
            pkgname: t(F::Pkgname),
            version: t(F::Version),
            // 0 (not a number) is reported by `validate`
            revision: self.get(F::Revision).trim().parse().unwrap_or(0),
            short_desc: t(F::ShortDesc),
            homepage: t(F::Homepage),
            license: t(F::License),
            maintainer: t(F::Maintainer),
            distfiles: words(F::Distfiles),
            checksum: words(F::Checksum),
            build_style: self.build_style,
            hostmakedepends: words(F::Hostmakedepends),
            makedepends: words(F::Makedepends),
            depends: words(F::Depends),
            checkdepends: words(F::Checkdepends),
            configure_args: one(F::ConfigureArgs),
            go_import_path: one(F::GoImportPath),
        }
    }

    /// Live problems, straight from the core validator.
    pub fn problems(&self) -> Vec<String> {
        self.spec().validate()
    }
}

#[derive(Debug)]
pub struct XbpsState {
    pub tab: Tab,
    /// The editable path field; `repo` is the applied one.
    pub path: String,
    pub repo: PathBuf,
    /// The saved preference (`None` = the default).
    pub saved: Option<PathBuf>,
    pub loaded: Option<Loaded>,
    pub loading: bool,
    /// A long non-build job (the clone).
    pub busy: Option<&'static str>,
    pub filter: String,
    pub pkg: Option<String>,
    pub info: Option<InfoView>,
    /// Build history restricted to this package.
    pub history: Option<String>,
    pub template: TemplateForm,
    pub build: Option<BuildView>,
    pub log_view: Option<(PathBuf, Result<String, String>)>,
    pub confirm: Option<XConfirm>,
    /// Queued for `bridge::run_job`.
    pub jobs: Vec<Job>,
}

impl XbpsState {
    /// `saved` (the preference) beats `env` (`RUNKIT_VOID_PACKAGES`) beats `~/void-packages`.
    pub fn new(saved: Option<PathBuf>, env: Option<PathBuf>, home: &Path) -> XbpsState {
        let repo = saved.clone().unwrap_or_else(|| {
            let p = x::default_path(env.as_deref(), home);
            std::path::absolute(&p).unwrap_or(p)
        });
        XbpsState {
            tab: Tab::Overview,
            path: repo.display().to_string(),
            repo,
            saved,
            loaded: None,
            loading: false,
            busy: None,
            filter: String::new(),
            pkg: None,
            info: None,
            history: None,
            template: TemplateForm::default(),
            build: None,
            log_view: None,
            confirm: None,
            jobs: vec![],
        }
    }

    pub fn building(&self) -> bool {
        self.build.as_ref().is_some_and(|b| b.running)
    }

    /// Packages matching the filter (case-insensitive substring), at most `PKG_SHOWN_MAX`, and
    /// the total number of matches.
    pub fn matches(&self) -> (Vec<&str>, usize) {
        let q = self.filter.trim().to_lowercase();
        let all = self.loaded.iter().flat_map(|l| &l.packages);
        let mut hits = all.filter(|p| p.contains(&q)).map(String::as_str);
        let shown: Vec<_> = hits.by_ref().take(PKG_SHOWN_MAX).collect();
        let n = shown.len() + hits.count();
        (shown, n)
    }

    /// Newest log of `pkg`.
    pub fn last_log(&self, pkg: &str) -> Option<&LogEntry> {
        self.loaded.as_ref()?.logs.iter().find(|l| l.pkg == pkg)
    }
}

impl GuiState {
    pub fn xbps_load_once(&mut self) {
        if self.xbps.loaded.is_none() && !self.xbps.loading {
            self.xbps_reload();
        }
    }

    pub fn xbps_reload(&mut self) {
        self.xbps.loading = true;
        self.xbps.jobs.push(Job::Load {
            repo: self.xbps.repo.clone(),
            logs: x::log_dir(&self.paths),
        });
    }

    pub fn xbps_tab(&mut self, t: Tab) {
        self.xbps.tab = t;
        self.typing = false;
    }

    /// Applies the path field, saves it in `gui.toml` and re-reads the repository.
    pub fn xbps_set_path(&mut self) {
        let p = self.xbps.path.trim();
        let repo = if p.is_empty() {
            x::default_path(None, &self.paths.home)
        } else {
            PathBuf::from(p)
        };
        if !repo.is_absolute() {
            self.note(Level::Warn, "the repository path must be absolute");
            return;
        }
        self.xbps.path = repo.display().to_string();
        self.xbps.saved = (p_is_custom(&repo, &self.paths.home)).then(|| repo.clone());
        self.xbps.repo = repo;
        self.xbps.pkg = None;
        self.xbps.info = None;
        if let Some(path) = &self.gui_prefs
            && let Err(e) = prefs::save(
                path,
                &Prefs {
                    theme: self.theme_active,
                    mode: self.mode_active,
                    accent: self.accent_active,
                    xbps_repo: self.xbps.saved.clone(),
                },
            )
        {
            self.note(Level::Error, &format!("cannot save the path: {e}"));
        }
        self.xbps_reload();
    }

    pub fn xbps_ask(&mut self, c: XConfirm) {
        self.xbps.confirm = Some(c);
    }

    pub fn xbps_dismiss(&mut self) {
        self.xbps.confirm = None;
    }

    /// The confirm dialog's Confirm button.
    pub fn xbps_accept(&mut self) {
        let Some(c) = self.xbps.confirm.take() else {
            return;
        };
        match c {
            XConfirm::Clone => {
                self.xbps.busy = Some("Cloning void-packages (this can take a while)");
                self.xbps.jobs.push(Job::Clone(self.xbps.repo.clone()));
            }
            XConfirm::Bootstrap => self.xbps_build(None),
            XConfirm::CancelBuild => self.xbps.jobs.push(Job::Cancel),
            XConfirm::Overwrite(_) => self.xbps_template_save(true),
        }
    }

    pub fn xbps_select(&mut self, name: &str) {
        self.xbps.pkg = Some(name.to_owned());
        self.xbps.info = None;
        self.xbps.jobs.push(Job::Info {
            repo: self.xbps.repo.clone(),
            name: name.to_owned(),
        });
    }

    /// Opens the build history for one package.
    pub fn xbps_history(&mut self, name: &str) {
        self.xbps.history = Some(name.to_owned());
        self.xbps.tab = Tab::Build;
    }

    /// Starts `xbps-src pkg <name>` (or the bootstrap when `None`); one at a time.
    pub fn xbps_build(&mut self, pkg: Option<String>) {
        if self.xbps.building() || self.xbps.busy.is_some() {
            self.note(Level::Warn, "a build is already running: one at a time");
            return;
        }
        let title = pkg
            .as_ref()
            .map_or("bootstrap".into(), |p| format!("build {p}"));
        self.xbps.build = Some(BuildView {
            title,
            pkg: pkg.clone(),
            state: BuildState::Preparing,
            lines: vec![],
            received: 0,
            started: Instant::now(),
            running: true,
            finished: None,
            log: None,
        });
        self.xbps.tab = Tab::Build;
        self.xbps.log_view = None;
        self.xbps.jobs.push(Job::Build {
            repo: self.xbps.repo.clone(),
            logs: x::log_dir(&self.paths),
            pkg,
        });
    }

    pub fn xbps_view_log(&mut self, path: PathBuf) {
        self.xbps.log_view = None;
        self.xbps.jobs.push(Job::ReadLog(path));
    }

    pub fn xbps_template_set(&mut self, f: F, v: String) {
        self.xbps.template.set(f, v);
    }

    /// Renders the form into the editable text (replacing earlier manual edits).
    pub fn xbps_template_preview(&mut self) {
        let t = &mut self.xbps.template;
        match t.spec().render() {
            Ok(text) => {
                t.preview = Some(text);
                t.error = None;
            }
            Err(e) => t.error = Some(e.to_string()),
        }
    }

    /// Writes `srcpkgs/<pkgname>/template` from the preview text. An existing template asks for
    /// confirmation first (`overwrite` is only true after it).
    pub fn xbps_template_save(&mut self, overwrite: bool) {
        let Some(text) = self.xbps.template.preview.clone() else {
            self.xbps.template.error =
                Some("Press Preview first: that text is what gets saved.".into());
            return;
        };
        let name = self.xbps.template.get(F::Pkgname).trim().to_owned();
        let res = Repo::open(&self.xbps.repo)
            .and_then(|r| x::write_template(&r, &name, &text, overwrite));
        match res {
            Ok(path) => {
                self.xbps.template.error = None;
                self.note(Level::Info, &format!("saved {}", path.display()));
                self.xbps.template.saved = Some(path);
                self.xbps_reload();
            }
            Err(Error::TemplateExists(_)) if !overwrite => {
                self.xbps.template.error = None;
                self.xbps.confirm = Some(XConfirm::Overwrite(name));
            }
            Err(e) => self.xbps.template.error = Some(e.to_string()),
        }
    }
}

/// Whether `repo` differs from the default location (only then is it worth saving).
fn p_is_custom(repo: &Path, home: &Path) -> bool {
    repo != x::default_path(None, home)
}

/// Folds one bridge message into the state.
pub fn apply_x(s: &mut GuiState, m: XMsg) {
    match m {
        XMsg::Loaded(l) => {
            s.xbps.loading = false;
            s.xbps.loaded = Some(*l);
        }
        XMsg::Info(iv) => {
            if s.xbps.pkg.as_deref() == Some(iv.name.as_str()) {
                s.xbps.info = Some(*iv);
            }
        }
        XMsg::Cloned(r) => {
            s.xbps.busy = None;
            match r {
                Ok(()) => {
                    s.note(Level::Info, "cloned void-packages");
                    s.xbps_reload();
                }
                Err(e) => s.note(Level::Error, &format!("clone failed: {e}")),
            }
        }
        XMsg::Started(Ok(log)) => {
            if let Some(b) = s.xbps.build.as_mut() {
                b.log = Some(log);
            }
        }
        XMsg::Started(Err(e)) => {
            if let Some(b) = s.xbps.build.as_mut() {
                b.running = false;
                b.state = BuildState::Failed(e.clone());
            }
            s.note(Level::Error, &e);
        }
        XMsg::Build(ev) => build_event(s, ev),
        XMsg::LogText { path, text } => s.xbps.log_view = Some((path, text)),
    }
}

fn build_event(s: &mut GuiState, ev: BuildEvent) {
    let Some(b) = s.xbps.build.as_mut() else {
        return;
    };
    match ev {
        BuildEvent::Line(l) => {
            b.lines.push(display_safe(&l).into_owned());
            b.received += 1;
            let over = b.lines.len().saturating_sub(BUILD_LINES_MAX);
            b.lines.drain(..over);
        }
        BuildEvent::State(st) => b.state = st,
        BuildEvent::Finished { status, duration } => {
            b.running = false;
            b.finished = Some((status, duration));
            let (title, state, pkg) = (b.title.clone(), b.state.clone(), b.pkg.clone());
            let (level, text) = match state {
                BuildState::Completed => (Level::Info, format!("{title}: completed")),
                BuildState::Cancelled => (Level::Warn, format!("{title}: cancelled")),
                BuildState::Failed(why) => (Level::Error, format!("{title}: failed ({why})")),
                _ => (Level::Warn, format!("{title}: ended")),
            };
            s.note(level, &text);
            // History, repository status (bootstrap) and the built files changed.
            s.xbps_reload();
            if let Some(p) = pkg
                && s.xbps.pkg.as_deref() == Some(p.as_str())
            {
                s.xbps_select(&p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::state::testutil::state;

    fn fake_repo() -> (tempfile::TempDir, GuiState) {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("srcpkgs")).unwrap();
        let exe = d.path().join("xbps-src");
        fs::write(&exe, "#!/bin/false\n").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        let mut s = state();
        s.xbps.repo = d.path().into();
        (d, s)
    }

    fn fill(s: &mut GuiState) {
        for (f, v) in [
            (F::Pkgname, "hello"),
            (F::Version, "1.0"),
            (F::ShortDesc, "A greeter"),
            (F::License, "MIT"),
            (F::Homepage, "https://example.org"),
            (F::Maintainer, "A Dev <dev@example.org>"),
            (F::Distfiles, "https://example.org/hello-${version}.tar.gz"),
            (F::Checksum, &"ab".repeat(32)),
        ] {
            s.xbps_template_set(f, v.into());
        }
    }

    fn ev(s: &mut GuiState, e: BuildEvent) {
        apply_x(s, XMsg::Build(e));
    }

    #[test]
    fn repo_path_precedence() {
        let home = Path::new("/home/u");
        let env = Some(PathBuf::from("/env/vp"));
        let saved = Some(PathBuf::from("/saved/vp"));
        assert_eq!(
            XbpsState::new(None, None, home).repo,
            home.join("void-packages")
        );
        assert_eq!(
            XbpsState::new(None, env.clone(), home).repo,
            Path::new("/env/vp")
        );
        assert_eq!(
            XbpsState::new(saved, env, home).repo,
            Path::new("/saved/vp")
        );
    }

    #[test]
    fn a_build_runs_through_its_states_and_reloads_when_done() {
        let mut s = state();
        s.xbps_build(Some("foo".into()));
        assert_eq!(s.xbps.tab, Tab::Build);
        assert!(matches!(s.xbps.jobs.as_slice(), [Job::Build { pkg: Some(p), .. }] if p == "foo"));
        s.xbps.jobs.clear();
        // one at a time
        s.xbps_build(Some("bar".into()));
        assert!(s.xbps.jobs.is_empty());
        assert_eq!(s.messages.last().unwrap().level, Level::Warn);

        apply_x(&mut s, XMsg::Started(Ok("/l/foo-1.log".into())));
        ev(&mut s, BuildEvent::State(BuildState::Building));
        ev(&mut s, BuildEvent::Line("\x1b[31mred\x1b[0m".into()));
        let b = s.xbps.build.as_ref().unwrap();
        assert!(b.running && b.state == BuildState::Building && b.received == 1);
        assert!(
            !b.lines[0].contains('\x1b'),
            "escape codes never reach the view"
        );

        ev(&mut s, BuildEvent::State(BuildState::Completed));
        ev(
            &mut s,
            BuildEvent::Finished {
                status: Some(0),
                duration: Duration::from_secs(3),
            },
        );
        let b = s.xbps.build.as_ref().unwrap();
        assert!(!b.running);
        assert_eq!(b.finished, Some((Some(0), Duration::from_secs(3))));
        assert!(matches!(s.xbps.jobs.as_slice(), [Job::Load { .. }]));
        assert_eq!(s.messages.last().unwrap().level, Level::Info);
        s.xbps_build(Some("bar".into()));
        assert!(s.xbps.building(), "free again");
    }

    #[test]
    fn failed_and_unstartable_builds_are_errors() {
        let mut s = state();
        s.xbps_build(Some("foo".into()));
        ev(
            &mut s,
            BuildEvent::State(BuildState::Failed("exit 3".into())),
        );
        ev(
            &mut s,
            BuildEvent::Finished {
                status: Some(3),
                duration: Duration::ZERO,
            },
        );
        let m = s.messages.last().unwrap();
        assert!((m.level, m.text.contains("exit 3")) == (Level::Error, true));
        s.xbps_build(None);
        apply_x(&mut s, XMsg::Started(Err("not bootstrapped".into())));
        let b = s.xbps.build.as_ref().unwrap();
        assert!(!b.running && matches!(b.state, BuildState::Failed(_)));
    }

    #[test]
    fn output_buffer_is_bounded() {
        let mut s = state();
        s.xbps_build(Some("foo".into()));
        for i in 0..BUILD_LINES_MAX + 10 {
            ev(&mut s, BuildEvent::Line(format!("l{i}")));
        }
        let b = s.xbps.build.as_ref().unwrap();
        assert_eq!(b.lines.len(), BUILD_LINES_MAX);
        assert_eq!(b.lines[0], "l10");
        assert_eq!(b.received as usize, BUILD_LINES_MAX + 10);
    }

    #[test]
    fn cancel_and_clone_go_through_confirm() {
        let mut s = state();
        s.xbps_ask(XConfirm::CancelBuild);
        assert!(s.modal_open() && s.xbps.jobs.is_empty());
        s.xbps_dismiss();
        assert!(!s.modal_open());
        s.xbps_ask(XConfirm::CancelBuild);
        s.xbps_accept();
        assert_eq!(s.xbps.jobs, [Job::Cancel]);
        s.xbps.jobs.clear();
        s.xbps_ask(XConfirm::Clone);
        s.xbps_accept();
        assert!(s.xbps.busy.is_some());
        s.xbps_build(Some("foo".into()));
        assert!(!s.xbps.building(), "no build while cloning");
        apply_x(&mut s, XMsg::Cloned(Err("no network".into())));
        assert!(s.xbps.busy.is_none());
        assert_eq!(s.messages.last().unwrap().level, Level::Error);
    }

    #[test]
    fn form_problems_are_live_and_clear_when_fixed() {
        let mut s = state();
        let p = s.xbps.template.problems().join("|");
        assert!(p.contains("pkgname") && p.contains("maintainer") && p.contains("homepage"));
        fill(&mut s);
        assert!(s.xbps.template.problems().is_empty());
        s.xbps_template_set(F::ShortDesc, "$(rm -rf ~)".into());
        assert!(s.xbps.template.problems().join("|").contains("short_desc"));
        s.xbps_template_set(F::ShortDesc, "ok".into());
        s.xbps_template_set(F::Revision, "x".into());
        assert!(s.xbps.template.problems().join("|").contains("revision"));
    }

    #[test]
    fn preview_refuses_an_invalid_form_and_save_needs_a_preview() {
        let (_d, mut s) = fake_repo();
        s.xbps_template_preview();
        assert!(s.xbps.template.preview.is_none() && s.xbps.template.error.is_some());
        fill(&mut s);
        s.xbps_template_save(false);
        assert!(
            s.xbps
                .template
                .error
                .as_deref()
                .unwrap()
                .contains("Preview")
        );
        s.xbps_template_preview();
        let t = s.xbps.template.preview.clone().unwrap();
        assert!(t.contains("pkgname=\"hello\"") && s.xbps.template.error.is_none());
    }

    #[test]
    fn saving_over_an_existing_template_asks_first() {
        let (d, mut s) = fake_repo();
        fill(&mut s);
        s.xbps_template_preview();
        let file = d.path().join("srcpkgs/hello/template");
        s.xbps_template_save(false);
        assert_eq!(s.xbps.template.saved.as_deref(), Some(file.as_path()));
        assert!(fs::read_to_string(&file).unwrap().contains("hello"));

        // edited text, same name: the dialog comes first and nothing is written
        s.xbps.template.preview = Some("pkgname=\"hello\"\n# edited\n".into());
        s.xbps_template_save(false);
        assert_eq!(s.xbps.confirm, Some(XConfirm::Overwrite("hello".into())));
        assert!(!fs::read_to_string(&file).unwrap().contains("edited"));
        s.xbps_dismiss();
        assert!(!fs::read_to_string(&file).unwrap().contains("edited"));

        s.xbps_template_save(false);
        s.xbps_accept();
        assert!(fs::read_to_string(&file).unwrap().contains("# edited"));
        assert!(s.xbps.confirm.is_none() && s.xbps.template.error.is_none());
    }

    #[test]
    fn package_filter_is_capped_and_counts_everything() {
        let mut s = state();
        let packages = (0..200).map(|i| format!("pkg{i}")).collect();
        apply_x(
            &mut s,
            XMsg::Loaded(Box::new(Loaded {
                status: Err("x".into()),
                missing: vec![],
                packages,
                logs: vec![],
            })),
        );
        let (shown, n) = s.xbps.matches();
        assert_eq!((shown.len(), n), (PKG_SHOWN_MAX, 200));
        s.xbps.filter = "PKG19".into();
        let (shown, n) = s.xbps.matches();
        assert_eq!((shown.len(), n), (11, 11));
    }

    #[test]
    fn stale_package_info_is_dropped() {
        let mut s = state();
        s.xbps_select("a");
        s.xbps_select("b");
        let info = |n: &str| {
            XMsg::Info(Box::new(InfoView {
                name: n.into(),
                info: Ok(PkgInfo::default()),
                binpkgs: vec![],
            }))
        };
        apply_x(&mut s, info("a"));
        assert!(s.xbps.info.is_none());
        apply_x(&mut s, info("b"));
        assert_eq!(s.xbps.info.as_ref().unwrap().name, "b");
    }
}
