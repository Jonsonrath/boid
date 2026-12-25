//! xbps-src integration: void-packages checkout detection, template generation and parsing,
//! streaming builds with logs. Unprivileged only: xbps-src refuses root and nothing here escalates.
//!
//! Limitations: `etc/conf` is read line by line for `XBPS_MASTERDIR`/`XBPS_HOSTDIR` and only
//! literal values (no `$var`, no `~`) are honoured; builds inherit the caller's environment
//! (xbps-src needs HOME, PATH, proxies, ...) instead of the `CommandRunner` env allowlist.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group};

use crate::exec::{Cmd, CommandRunner};
use crate::paths::{Paths, read_bounded};

pub const VOID_PACKAGES_URL: &str = "https://github.com/void-linux/void-packages";
/// Seconds between SIGINT and SIGKILL on cancel.
const CANCEL_GRACE: Duration = Duration::from_secs(5);
/// When SIGINT is sent a second time: dash loses one that arrives while it forks (the new child
/// never gets it and the shell keeps waiting for that child).
const CANCEL_AGAIN: Duration = Duration::from_secs(2);
const TEMPLATE_MAX: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is not a void-packages checkout (needs an executable xbps-src and srcpkgs/)")]
    NotARepo(PathBuf),
    #[error(
        "xbps-src is not bootstrapped yet: run the bootstrap (./xbps-src binary-bootstrap) first"
    )]
    NotBootstrapped,
    #[error("required tool not found on PATH: {0}")]
    MissingTool(&'static str),
    #[error("{0} already exists and is not empty; refusing to touch it")]
    DestNotEmpty(PathBuf),
    #[error("{0} already exists; confirm before overwriting")]
    TemplateExists(PathBuf),
    #[error("invalid template: {}", .0.join("; "))]
    InvalidSpec(Vec<String>),
    #[error("xbps-src refuses to run as root; run runkit as your normal user")]
    RunningAsRoot,
    #[error("{}", io_text(.0))]
    Io(#[from] io::Error),
    #[error("could not start xbps-src: {}", io_text(.0))]
    Spawn(io::Error),
    #[error("git failed: {0}")]
    Git(String),
}

fn io_text(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(n) if n == Errno::NOSPC.raw_os_error() => {
            "no space left on device: free some disk space and retry".into()
        }
        Some(n) if n == Errno::ACCESS.raw_os_error() => {
            "permission denied: check the ownership of the void-packages checkout".into()
        }
        _ => e.to_string(),
    }
}

type Result<T> = std::result::Result<T, Error>;

// ---------------------------------------------------------------- repository

/// A validated void-packages checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub dirty: Option<bool>,
    pub bootstrapped: bool,
    pub masterdir: Option<PathBuf>,
    pub templates: usize,
    /// Existing `binpkgs` dir and its immediate subdirs (nonfree, multilib, ...).
    pub binpkgs: Vec<PathBuf>,
}

/// `configured` if given, else `~/void-packages`.
pub fn default_path(configured: Option<&Path>, home: &Path) -> PathBuf {
    configured.map_or_else(|| home.join("void-packages"), Path::to_path_buf)
}

fn on_path(tool: &str, path: &std::ffi::OsStr) -> bool {
    std::env::split_paths(path).any(|d| {
        fs::metadata(d.join(tool)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

/// [`clone`] with the real process runner, for frontends that must not name `exec`.
pub fn clone_local(dest: &Path) -> Result<()> {
    clone(&crate::exec::RealRunner, dest)
}

/// Tools missing from `path` (a PATH value). xbps-src's binary-bootstrap needs the xbps tools.
pub fn missing_tools_in(path: &std::ffi::OsStr) -> Vec<&'static str> {
    ["git", "xbps-install", "xbps-uhelper"]
        .into_iter()
        .filter(|t| !on_path(t, path))
        .collect()
}

pub fn missing_tools() -> Vec<&'static str> {
    missing_tools_in(&std::env::var_os("PATH").unwrap_or_default())
}

fn git(runner: &dyn CommandRunner, dir: &Path, args: &[&str]) -> Option<String> {
    let mut argv = vec!["git".into(), "-C".into(), dir.into()];
    argv.extend(args.iter().map(Into::into));
    let env = ["PATH", "HOME"]
        .iter()
        .filter_map(|k| std::env::var_os(k).map(|v| ((*k).into(), v)))
        .chain([("LC_ALL".into(), "C".into())])
        .collect();
    let cmd = Cmd {
        argv,
        env,
        stdin: None,
        timeout: Some(Duration::from_secs(10)),
    };
    let out = runner.run(&cmd).ok()?;
    (out.status == Some(0)).then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// `git clone --depth 1` into `dest`; never touches a non-empty `dest`.
pub fn clone(runner: &dyn CommandRunner, dest: &Path) -> Result<()> {
    if fs::read_dir(dest).is_ok_and(|mut d| d.next().is_some()) || dest.is_file() {
        return Err(Error::DestNotEmpty(dest.into()));
    }
    let argv = ["git", "clone", "--depth", "1", "--", VOID_PACKAGES_URL].map(Into::into);
    let mut argv = argv.to_vec();
    argv.push(dest.into());
    let env = std::env::var_os("PATH")
        .map(|p| ("PATH".into(), p))
        .into_iter()
        .collect();
    let cmd = Cmd {
        argv,
        env,
        stdin: None,
        timeout: Some(Duration::from_secs(30 * 60)),
    };
    let out = runner.run(&cmd)?;
    if out.status == Some(0) {
        Ok(())
    } else {
        Err(Error::Git(
            String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        ))
    }
}

impl Repo {
    pub fn open(path: &Path) -> Result<Repo> {
        let exe = fs::metadata(path.join("xbps-src"))
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
        if !exe || !path.join("srcpkgs").is_dir() {
            return Err(Error::NotARepo(path.into()));
        }
        Ok(Repo { path: path.into() })
    }

    /// Last literal assignment of `key` in `etc/conf` (Limitation: no variable expansion).
    fn conf_dir(&self, key: &str) -> Option<PathBuf> {
        let text = fs::read_to_string(self.path.join("etc/conf")).ok()?;
        let v = text
            .lines()
            .filter_map(|l| {
                l.trim()
                    .trim_start_matches("export ")
                    .strip_prefix(key)?
                    .strip_prefix('=')
            })
            .map(|v| {
                v.split(" #")
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['"', '\''])
            })
            .rfind(|v| !v.is_empty() && !v.contains(['$', '`', '~']))?;
        Some(self.path.join(v)) // join keeps an absolute value as is
    }

    pub fn hostdir(&self) -> PathBuf {
        self.conf_dir("XBPS_HOSTDIR")
            .unwrap_or_else(|| self.path.join("hostdir"))
    }

    /// The bootstrapped masterdir, if any. Without a configured one, `masterdir-<arch>`,
    /// `masterdir-<arch>-musl` and `masterdir` are tried.
    pub fn masterdir(&self) -> Option<PathBuf> {
        let arch = std::env::consts::ARCH;
        let cands = self.conf_dir("XBPS_MASTERDIR").map_or_else(
            || {
                [
                    "masterdir-".to_owned() + arch,
                    format!("masterdir-{arch}-musl"),
                    "masterdir".into(),
                ]
                .map(|n| self.path.join(n))
                .to_vec()
            },
            |d| vec![d],
        );
        // A bootstrapped masterdir is a chroot root.
        cands
            .into_iter()
            .find(|d| d.join("usr").is_dir() || d.join(".xbps_chroot_init").exists())
    }

    pub fn binpkg_dirs(&self) -> Vec<PathBuf> {
        let root = self.hostdir().join("binpkgs");
        if !root.is_dir() {
            return vec![];
        }
        let mut dirs: Vec<_> = fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        dirs.insert(0, root);
        dirs
    }

    pub fn status(&self, runner: &dyn CommandRunner) -> RepoStatus {
        let masterdir = self.masterdir();
        RepoStatus {
            path: self.path.clone(),
            branch: git(runner, &self.path, &["rev-parse", "--abbrev-ref", "HEAD"]),
            dirty: git(runner, &self.path, &["status", "--porcelain"]).map(|s| !s.is_empty()),
            bootstrapped: masterdir.is_some(),
            masterdir,
            templates: list_packages(self).len(),
            binpkgs: self.binpkg_dirs(),
        }
    }

    /// [`Repo::status`] with the real process runner.
    pub fn local_status(&self) -> RepoStatus {
        self.status(&crate::exec::RealRunner)
    }

    /// Spawns `./xbps-src binary-bootstrap`.
    pub fn bootstrap(&self, log_dir: &Path) -> Result<(Build, Receiver<BuildEvent>)> {
        Build::spawn(self, &["binary-bootstrap"], log_dir)
    }

    /// Spawns `./xbps-src pkg <name>`; refuses when not bootstrapped.
    pub fn build(&self, name: &str, log_dir: &Path) -> Result<(Build, Receiver<BuildEvent>)> {
        valid_name(name)?;
        if self.masterdir().is_none() {
            return Err(Error::NotBootstrapped);
        }
        Build::spawn(self, &["pkg", name], log_dir)
    }
}

/// `<state dir>/xbps-src/logs`.
pub fn log_dir(paths: &Paths) -> PathBuf {
    paths.state_dir.join("xbps-src/logs")
}

// ---------------------------------------------------------------- templates

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildStyle {
    GnuConfigure,
    Cmake,
    Meson,
    Cargo,
    Go,
    /// `python3-pep517` (the current Void style; the older `python3-module` is not offered).
    Python3,
    Qmake,
    /// `gnu-makefile` (plain `make`).
    GnuMakefile,
    /// No `build_style` line (custom `do_*` functions or a meta package).
    None,
}

impl BuildStyle {
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Self::GnuConfigure => "gnu-configure",
            Self::Cmake => "cmake",
            Self::Meson => "meson",
            Self::Cargo => "cargo",
            Self::Go => "go",
            Self::Python3 => "python3-pep517",
            Self::Qmake => "qmake",
            Self::GnuMakefile => "gnu-makefile",
            Self::None => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSpec {
    pub pkgname: String,
    pub version: String,
    pub revision: u32,
    pub short_desc: String,
    pub homepage: String,
    pub license: String,
    pub maintainer: String,
    pub distfiles: Vec<String>,
    pub checksum: Vec<String>,
    pub build_style: BuildStyle,
    pub hostmakedepends: Vec<String>,
    pub makedepends: Vec<String>,
    pub depends: Vec<String>,
    pub checkdepends: Vec<String>,
    pub configure_args: Option<String>,
    /// Required for [`BuildStyle::Go`].
    pub go_import_path: Option<String>,
}

impl Default for TemplateSpec {
    fn default() -> Self {
        TemplateSpec {
            pkgname: String::new(),
            version: String::new(),
            revision: 1,
            short_desc: String::new(),
            homepage: String::new(),
            license: String::new(),
            maintainer: String::new(),
            distfiles: vec![],
            checksum: vec![],
            build_style: BuildStyle::None,
            hostmakedepends: vec![],
            makedepends: vec![],
            depends: vec![],
            checkdepends: vec![],
            configure_args: None,
            go_import_path: None,
        }
    }
}

fn valid_name(n: &str) -> Result<()> {
    let ok = n
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && n.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+._-".contains(c));
    if ok {
        Ok(())
    } else {
        Err(Error::InvalidSpec(vec![format!(
            "pkgname {n:?}: use [a-z0-9][a-z0-9+._-]*"
        )]))
    }
}

/// Values land inside double quotes of a file that xbps-src sources as shell: reject anything
/// that could break out. `${version}`/`${pkgname}` are allowed where `interp` is set.
fn unsafe_text(v: &str, interp: bool) -> Option<&'static str> {
    let mut s = v.to_owned();
    if interp {
        s = s.replace("${version}", "").replace("${pkgname}", "");
    }
    if s.contains(['"', '\\', '`', '$']) {
        Some("contains \" \\ ` or $ (shell metacharacters)")
    } else if s.contains(|c: char| c.is_control()) {
        Some("contains a control character or newline")
    } else {
        None
    }
}

impl TemplateSpec {
    /// Every problem found, not just the first.
    pub fn validate(&self) -> Vec<String> {
        let mut e = vec![];
        if let Err(Error::InvalidSpec(p)) = valid_name(&self.pkgname) {
            e.extend(p);
        }
        let v = &self.version;
        if v.is_empty() || v.contains(|c: char| c == '-' || c == '_' || c.is_whitespace()) {
            e.push("version: must be non-empty without '-', '_' or whitespace".into());
        }
        if self.revision == 0 {
            e.push("revision: must be 1 or more".into());
        }
        let d = &self.short_desc;
        if d.is_empty() || d.ends_with('.') || d.chars().count() >= 72 {
            e.push("short_desc: non-empty, under 72 characters, no trailing period".into());
        }
        if !(self.homepage.starts_with("http://") || self.homepage.starts_with("https://")) {
            e.push("homepage: must start with http:// or https://".into());
        }
        if self.license.trim().is_empty() {
            e.push("license: required".into());
        }
        let m = &self.maintainer;
        let mail_ok = m
            .strip_suffix('>')
            .and_then(|r| r.split_once(" <"))
            .is_some_and(|(n, a)| {
                !n.trim().is_empty() && a.contains('@') && !a.contains(char::is_whitespace)
            });
        if !mail_ok {
            e.push("maintainer: use 'Name <email>'".into());
        }
        if self.distfiles.is_empty() {
            e.push("distfiles: at least one distfile (with its checksum) is required".into());
        }
        for u in &self.distfiles {
            if !(u.starts_with("http://") || u.starts_with("https://") || u.starts_with("ftp://"))
                || u.contains(char::is_whitespace)
            {
                e.push(format!(
                    "distfiles: {u:?} must be an http(s)/ftp URL without spaces"
                ));
            }
        }
        if self.checksum.len() != self.distfiles.len() {
            e.push(format!(
                "checksum: {} checksums for {} distfiles (one sha256 each, none may be skipped)",
                self.checksum.len(),
                self.distfiles.len()
            ));
        }
        for c in &self.checksum {
            if c.len() != 64 || !c.chars().all(|c| c.is_ascii_hexdigit()) {
                e.push(format!("checksum: {c:?} is not a 64 character hex sha256"));
            }
        }
        if self.build_style == BuildStyle::Go
            && self.go_import_path.as_deref().is_none_or(str::is_empty)
        {
            e.push("go_import_path: required for the go build style".into());
        }
        let deps = [
            ("hostmakedepends", &self.hostmakedepends),
            ("makedepends", &self.makedepends),
            ("depends", &self.depends),
            ("checkdepends", &self.checkdepends),
        ];
        for (k, list) in deps {
            if list
                .iter()
                .any(|d| d.is_empty() || d.contains(char::is_whitespace))
            {
                e.push(format!("{k}: entries must be non-empty without whitespace"));
            }
        }
        let texts = [
            ("pkgname", Some(&self.pkgname), false),
            ("version", Some(&self.version), false),
            ("short_desc", Some(&self.short_desc), false),
            ("homepage", Some(&self.homepage), false),
            ("license", Some(&self.license), false),
            ("maintainer", Some(&self.maintainer), false),
            ("configure_args", self.configure_args.as_ref(), false),
            ("go_import_path", self.go_import_path.as_ref(), false),
        ];
        let lists = deps
            .iter()
            .map(|(k, l)| (*k, l.iter().collect::<Vec<_>>(), false))
            .chain([
                ("distfiles", self.distfiles.iter().collect(), true),
                ("checksum", self.checksum.iter().collect(), false),
            ]);
        let all = texts
            .into_iter()
            .map(|(k, v, i)| (k, v.into_iter().collect::<Vec<_>>(), i))
            .chain(lists);
        for (k, vals, interp) in all {
            for v in vals {
                if let Some(why) = unsafe_text(v, interp) {
                    e.push(format!("{k}: {why}"));
                }
            }
        }
        e
    }

    /// The template text; refuses an invalid spec.
    pub fn render(&self) -> Result<String> {
        let p = self.validate();
        if !p.is_empty() {
            return Err(Error::InvalidSpec(p));
        }
        let mut o = format!("# Template file for '{}'\n", self.pkgname);
        let mut kv = |k: &str, v: &str| o.push_str(&format!("{k}=\"{v}\"\n"));
        kv("pkgname", &self.pkgname);
        kv("version", &self.version);
        kv("revision", &self.revision.to_string());
        if let Some(s) = self.build_style.name() {
            kv("build_style", s);
        }
        if let (BuildStyle::Go, Some(g)) = (self.build_style, &self.go_import_path) {
            kv("go_import_path", g);
        }
        if let Some(a) = &self.configure_args {
            kv("configure_args", a);
        }
        for (k, l) in [
            ("hostmakedepends", &self.hostmakedepends),
            ("makedepends", &self.makedepends),
            ("checkdepends", &self.checkdepends),
            ("depends", &self.depends),
        ] {
            if !l.is_empty() {
                kv(k, &l.join(" "));
            }
        }
        kv("short_desc", &self.short_desc);
        kv("maintainer", &self.maintainer);
        kv("license", &self.license);
        kv("homepage", &self.homepage);
        if !self.distfiles.is_empty() {
            kv("distfiles", &self.distfiles.join(" "));
            kv("checksum", &self.checksum.join(" "));
        }
        Ok(o)
    }
}

/// Writes `srcpkgs/<pkgname>/template`. `text` is what the user finally approved (it may have
/// been edited after `render`, so it is not re-validated). Existing templates need `overwrite`.
pub fn write_template(repo: &Repo, pkgname: &str, text: &str, overwrite: bool) -> Result<PathBuf> {
    valid_name(pkgname)?;
    let dir = repo.path.join("srcpkgs").join(pkgname);
    let file = dir.join("template");
    // A symlink here is a subpackage alias: never write through it.
    if fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::TemplateExists(dir));
    }
    if fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::TemplateExists(file));
    }
    fs::create_dir_all(&dir)?;
    let mut o = fs::OpenOptions::new();
    o.write(true).mode(0o644);
    if overwrite {
        o.create(true).truncate(true);
    } else {
        o.create_new(true);
    }
    match o.open(&file) {
        Ok(mut f) => f.write_all(text.as_bytes())?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            return Err(Error::TemplateExists(file));
        }
        Err(e) => return Err(e.into()),
    }
    Ok(file)
}

// ---------------------------------------------------------------- package info

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PkgInfo {
    pub pkgname: String,
    pub version: String,
    pub revision: String,
    pub short_desc: String,
    pub build_style: String,
    pub depends: String,
    pub makedepends: String,
    pub hostmakedepends: String,
    pub homepage: String,
    pub license: String,
}

/// Limitation: best-effort reader of top-level `key=value` lines (quotes, multi-line quoted
/// values); never sources the template, so values using `$var`/functions stay literal.
pub fn parse_template(text: &str) -> PkgInfo {
    let mut info = PkgInfo::default();
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let mut v = v.trim().to_owned();
        let q = v.chars().next().filter(|c| *c == '"' || *c == '\'');
        if let Some(q) = q {
            while !v[1..].contains(q) {
                let Some(n) = lines.next() else { break };
                v.push(' ');
                v.push_str(n.trim());
            }
            v = v[1..].split(q).next().unwrap_or("").to_owned();
        } else if let Some(i) = v.find(" #") {
            v.truncate(i);
        }
        let v = v.split_whitespace().collect::<Vec<_>>().join(" ");
        let slot = match k {
            "pkgname" => &mut info.pkgname,
            "version" => &mut info.version,
            "revision" => &mut info.revision,
            "short_desc" => &mut info.short_desc,
            "build_style" => &mut info.build_style,
            "depends" => &mut info.depends,
            "makedepends" => &mut info.makedepends,
            "hostmakedepends" => &mut info.hostmakedepends,
            "homepage" => &mut info.homepage,
            "license" => &mut info.license,
            _ => continue,
        };
        *slot = v;
    }
    info
}

pub fn read_info(repo: &Repo, name: &str) -> Result<PkgInfo> {
    valid_name(name)?;
    let p = repo.path.join("srcpkgs").join(name).join("template");
    Ok(parse_template(&String::from_utf8_lossy(&read_bounded(
        &p,
        TEMPLATE_MAX,
    )?)))
}

/// Sorted package names under `srcpkgs/`; symlinks (subpackage aliases) are skipped.
pub fn list_packages(repo: &Repo) -> Vec<String> {
    let mut v: Vec<_> = fs::read_dir(repo.path.join("srcpkgs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    v.sort();
    v
}

/// Built `<pkgname>-<version>_<revision>.*.xbps` files in the binpkgs dirs.
pub fn find_binpkgs(repo: &Repo, pkgname: &str, version: &str, revision: &str) -> Vec<PathBuf> {
    let prefix = format!("{pkgname}-{version}_{revision}.");
    let mut v: Vec<_> = repo
        .binpkg_dirs()
        .iter()
        .flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten())
        .filter(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.starts_with(&prefix) && n.ends_with(".xbps")
        })
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

// ---------------------------------------------------------------- builds

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildState {
    Idle,
    Preparing,
    ResolvingDependencies,
    Building,
    Packaging,
    Completed,
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildEvent {
    Line(String),
    State(BuildState),
    /// `status` is `None` when killed by a signal. Always preceded by the final `State`.
    Finished {
        status: Option<i32>,
        duration: Duration,
    },
}

/// Maps an xbps-src output line to the phase it announces (loose and order-independent).
pub fn classify(line: &str) -> Option<BuildState> {
    // xbps-src writes "running do-fetch hook" for hooks and "running do_build" for functions.
    let l = line.to_ascii_lowercase().replace('_', "-");
    let has = |ps: &[&str]| ps.iter().any(|p| l.contains(p));
    if has(&["running do-install", "running post-install", "registering "])
        || (l.contains("creating ") && l.contains(".xbps"))
    {
        Some(BuildState::Packaging)
    } else if has(&[
        "running do-configure",
        "running do-build",
        "running pre-configure",
        "running pre-build",
        "running pre-install",
        "running do-check",
    ]) {
        Some(BuildState::Building)
    } else if has(&[
        "installing host dependencies",
        "installing target dependencies",
        "installing dependencies",
    ]) {
        Some(BuildState::ResolvingDependencies)
    } else if has(&[
        "running do-fetch",
        "running do-extract",
        "running pre-fetch",
        "running pre-extract",
        "running pre-patch",
        "running do-patch",
        "verifying checksum",
    ]) {
        Some(BuildState::Preparing)
    } else {
        None
    }
}

/// A running xbps-src process. Events arrive on the receiver returned by [`Build::spawn`].
pub struct Build {
    pid: Pid,
    cancelled: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    pub log: PathBuf,
}

impl Build {
    /// Runs `./xbps-src <args>` in the repo, output streamed and teed to a log in `log_dir`.
    pub fn spawn(
        repo: &Repo,
        args: &[&str],
        log_dir: &Path,
    ) -> Result<(Build, Receiver<BuildEvent>)> {
        if rustix::process::geteuid().is_root() {
            return Err(Error::RunningAsRoot);
        }
        fs::create_dir_all(log_dir)?;
        let tag: String = args
            .last()
            .unwrap_or(&"xbps-src")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "+._-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let mut ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        // Same package twice in one second: bump the stamp until the name is free.
        let (log, mut logf) = loop {
            let log = log_dir.join(format!("{tag}-{ts}.log"));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&log)
            {
                Ok(f) => break (log, f),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => ts += 1,
                Err(e) => return Err(e.into()),
            }
        };
        let spawned = Command::new(repo.path.join("xbps-src"))
            .args(args)
            .current_dir(&repo.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                let _ = fs::remove_file(&log); // no result line would ever be written
                return Err(Error::Spawn(e));
            }
        };
        let Some(pid) = Pid::from_raw(i32::try_from(child.id()).unwrap_or(0)) else {
            let _ = child.kill();
            let _ = fs::remove_file(&log);
            return Err(Error::Spawn(io::Error::other("child has no pid")));
        };
        let (tx, rx) = mpsc::channel();
        let (ltx, lrx) = mpsc::channel::<String>();
        let readers = [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ];
        for r in readers.into_iter().flatten() {
            let ltx = ltx.clone();
            std::thread::spawn(move || {
                for l in BufReader::new(r).split(b'\n').map_while(|l| l.ok()) {
                    if ltx
                        .send(
                            String::from_utf8_lossy(&l)
                                .trim_end_matches('\r')
                                .to_owned(),
                        )
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        drop(ltx);
        let cancelled = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let (c2, d2) = (cancelled.clone(), done.clone());
        let start = Instant::now();
        // Reap in its own thread so a grandchild holding the pipes open cannot delay Finished.
        let (etx, erx) = mpsc::channel();
        std::thread::spawn(move || {
            let st = child.wait();
            let was_cancelled = c2.load(Ordering::SeqCst);
            d2.store(true, Ordering::SeqCst);
            let _ = etx.send((st, was_cancelled, start.elapsed()));
        });
        std::thread::spawn(move || {
            let send = |e| tx.send(e).is_ok();
            let mut state = BuildState::Preparing;
            send(BuildEvent::State(state.clone()));
            let (mut exit, mut deadline) = (None, None);
            loop {
                match lrx.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => {
                        let _ = writeln!(logf, "{line}");
                        if let Some(s) = classify(&line).filter(|s| *s != state) {
                            state = s;
                            send(BuildEvent::State(state.clone()));
                        }
                        send(BuildEvent::Line(line));
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if exit.is_none()
                    && let Ok(x) = erx.try_recv()
                {
                    exit = Some(x);
                    deadline = Some(Instant::now() + Duration::from_secs(2));
                }
                if deadline.is_some_and(|d| Instant::now() > d) {
                    break;
                }
            }
            let (st, was_cancelled, duration) = exit
                .or_else(|| erx.recv().ok())
                .unwrap_or_else(|| (Err(io::Error::other("lost child")), false, start.elapsed()));
            let status = st.as_ref().ok().and_then(|s| s.code());
            let (fin, word) = if was_cancelled && status != Some(0) {
                (BuildState::Cancelled, "cancelled".to_owned())
            } else if status == Some(0) {
                (BuildState::Completed, "completed".to_owned())
            } else {
                let why = match (&st, status) {
                    (_, Some(c)) => c.to_string(),
                    (Ok(s), None) => format!("signal-{}", s.signal().unwrap_or(0)),
                    (Err(_), None) => "wait-error".to_owned(),
                };
                (
                    BuildState::Failed(format!("exit {why}")),
                    format!("failed {why}"),
                )
            };
            let _ = writeln!(logf, "# result: {word} duration={}", duration.as_secs());
            send(BuildEvent::State(fin));
            send(BuildEvent::Finished { status, duration });
        });
        Ok((
            Build {
                pid,
                cancelled,
                done,
                log,
            },
            rx,
        ))
    }

    /// SIGINT to the process group, once more after 2 s, SIGKILL after a grace period if it is still alive.
    pub fn cancel(&self) {
        if self.done.load(Ordering::SeqCst) {
            return;
        }
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = kill_process_group(self.pid, Signal::INT);
        let (pid, done) = (self.pid, self.done.clone());
        std::thread::spawn(move || {
            let t = Instant::now();
            let mut again = false;
            while t.elapsed() < CANCEL_GRACE {
                if done.load(Ordering::SeqCst) {
                    return;
                }
                if !again && t.elapsed() >= CANCEL_AGAIN {
                    again = true;
                    let _ = kill_process_group(pid, Signal::INT);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = kill_process_group(pid, Signal::KILL);
        });
    }
}

// ---------------------------------------------------------------- build history

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildOutcome {
    Completed,
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub pkg: String,
    pub timestamp: u64,
    pub path: PathBuf,
    /// `None` while running or when the process died before writing its result line.
    pub outcome: Option<BuildOutcome>,
}

fn outcome_of(path: &Path) -> Option<BuildOutcome> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(256))).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let tail = String::from_utf8_lossy(&buf);
    let r = tail.lines().last()?.strip_prefix("# result: ")?;
    let mut w = r.split_whitespace();
    match w.next()? {
        "completed" => Some(BuildOutcome::Completed),
        "cancelled" => Some(BuildOutcome::Cancelled),
        "failed" => Some(BuildOutcome::Failed(w.next().unwrap_or("?").to_owned())),
        _ => None,
    }
}

/// Logs in `dir`, newest first.
pub fn list_logs(dir: &Path) -> Vec<LogEntry> {
    let mut v: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let (pkg, ts) = name.strip_suffix(".log")?.rsplit_once('-')?;
            let path = e.path();
            Some(LogEntry {
                pkg: pkg.to_owned(),
                timestamp: ts.parse().ok()?,
                outcome: outcome_of(&path),
                path,
            })
        })
        .collect();
    v.sort_by(|a, b| {
        b.timestamp
            .cmp(&a.timestamp)
            .then_with(|| a.pkg.cmp(&b.pkg))
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tempfile::TempDir;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn spec() -> TemplateSpec {
        TemplateSpec {
            pkgname: "ripgrep".into(),
            version: "14.1.0".into(),
            short_desc: "Line-oriented search tool".into(),
            homepage: "https://github.com/BurntSushi/ripgrep".into(),
            license: "MIT".into(),
            maintainer: "A Dev <dev@example.org>".into(),
            distfiles: vec!["https://example.org/${pkgname}-${version}.tar.gz".into()],
            checksum: vec![SUM.into()],
            build_style: BuildStyle::Cargo,
            ..Default::default()
        }
    }

    #[test]
    fn render_cargo_golden() {
        let want = format!(
            "# Template file for 'ripgrep'\npkgname=\"ripgrep\"\nversion=\"14.1.0\"\nrevision=\"1\"\n\
             build_style=\"cargo\"\nshort_desc=\"Line-oriented search tool\"\n\
             maintainer=\"A Dev <dev@example.org>\"\nlicense=\"MIT\"\n\
             homepage=\"https://github.com/BurntSushi/ripgrep\"\n\
             distfiles=\"https://example.org/${{pkgname}}-${{version}}.tar.gz\"\nchecksum=\"{SUM}\"\n"
        );
        assert_eq!(spec().render().unwrap(), want);
    }

    #[test]
    fn render_gnu_configure_with_deps() {
        let mut s = spec();
        s.build_style = BuildStyle::GnuConfigure;
        s.configure_args = Some("--disable-nls --with-foo".into());
        s.hostmakedepends = vec!["pkg-config".into(), "automake".into()];
        s.makedepends = vec!["zlib-devel".into()];
        s.depends = vec!["bash".into()];
        let t = s.render().unwrap();
        let lines: Vec<_> = t.lines().collect();
        assert_eq!(lines[4], "build_style=\"gnu-configure\"");
        assert_eq!(lines[5], "configure_args=\"--disable-nls --with-foo\"");
        assert_eq!(lines[6], "hostmakedepends=\"pkg-config automake\"");
        assert_eq!(lines[7], "makedepends=\"zlib-devel\"");
        assert_eq!(lines[8], "depends=\"bash\"");
    }

    fn problems(f: impl FnOnce(&mut TemplateSpec)) -> String {
        let mut s = spec();
        f(&mut s);
        s.validate().join("|")
    }

    #[test]
    fn validation_rules() {
        assert!(spec().validate().is_empty());
        assert!(problems(|s| s.pkgname = "Bad Name".into()).contains("pkgname"));
        assert!(problems(|s| s.version = "1.0-rc1".into()).contains("version"));
        assert!(problems(|s| s.version = "1_0".into()).contains("version"));
        assert!(problems(|s| s.short_desc = "Ends with dot.".into()).contains("short_desc"));
        assert!(problems(|s| s.short_desc = "x".repeat(72)).contains("short_desc"));
        assert!(problems(|s| s.maintainer = "nobody".into()).contains("maintainer"));
        assert!(problems(|s| s.homepage = "ftp://x".into()).contains("homepage"));
        assert!(problems(|s| s.checksum.clear()).contains("checksum"));
        assert!(
            problems(|s| {
                s.distfiles.clear();
                s.checksum.clear();
            })
            .contains("distfiles")
        );
        assert!(problems(|s| s.checksum = vec!["abc".into()]).contains("64"));
        assert!(problems(|s| s.build_style = BuildStyle::Go).contains("go_import_path"));
        // all problems at once
        let all = problems(|s| {
            s.pkgname.clear();
            s.version.clear();
            s.license.clear();
        });
        assert!(all.contains("pkgname") && all.contains("version") && all.contains("license"));
    }

    #[test]
    fn injection_is_rejected() {
        for bad in ["$(rm -rf ~)", "`id`", "a\"b", "a\\b", "${HOME}", "a\nb"] {
            assert!(
                problems(|s| s.short_desc = bad.into()).contains("short_desc"),
                "{bad}"
            );
            assert!(
                problems(|s| s.distfiles = vec![format!("https://x/{bad}")]).contains("distfiles"),
                "{bad}"
            );
            assert!(
                problems(|s| s.depends = vec![bad.into()]).contains("depends"),
                "{bad}"
            );
            assert!(spec().render().is_ok());
            let mut s = spec();
            s.configure_args = Some(bad.into());
            assert!(matches!(s.render(), Err(Error::InvalidSpec(_))), "{bad}");
        }
    }

    #[test]
    fn write_never_overwrites_without_consent() {
        let (_d, repo) = fake_repo("#!/bin/sh\n");
        let p = write_template(&repo, "foo", "a\n", false).unwrap();
        assert!(matches!(
            write_template(&repo, "foo", "b\n", false),
            Err(Error::TemplateExists(_))
        ));
        assert_eq!(fs::read_to_string(&p).unwrap(), "a\n");
        write_template(&repo, "foo", "b\n", true).unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "b\n");
        assert!(write_template(&repo, "../x", "z", false).is_err());
    }

    #[test]
    fn parses_templates() {
        let t = "# c\npkgname=foo\nversion=1.2\nrevision=3\nshort_desc=\"A tool\"\n\
                 build_style=cmake\nmakedepends=\"a\n b  c\"\ndepends='x y' # note\n\
                 \tindented=\"no\"\nlicense=MIT\nhomepage=\"https://h\"\n\
                 do_build() {\n\tversion=9\n}\n";
        let i = parse_template(t);
        assert_eq!(
            (i.pkgname.as_str(), i.version.as_str(), i.revision.as_str()),
            ("foo", "1.2", "3")
        );
        assert_eq!(i.short_desc, "A tool");
        assert_eq!(i.build_style, "cmake");
        assert_eq!(i.makedepends, "a b c");
        assert_eq!(i.depends, "x y");
        assert_eq!(i.license, "MIT");
    }

    fn fake_repo(script: &str) -> (TempDir, Repo) {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("srcpkgs")).unwrap();
        let x = d.path().join("xbps-src");
        fs::write(&x, script).unwrap();
        fs::set_permissions(&x, fs::Permissions::from_mode(0o755)).unwrap();
        let r = Repo::open(d.path()).unwrap();
        (d, r)
    }

    #[test]
    fn repo_detection_and_binpkgs() {
        let d = tempfile::tempdir().unwrap();
        assert!(matches!(Repo::open(d.path()), Err(Error::NotARepo(_))));
        let (d, r) = fake_repo("#!/bin/sh\n");
        assert!(r.masterdir().is_none());
        assert!(matches!(
            r.build("foo", d.path()),
            Err(Error::NotBootstrapped)
        ));
        fs::create_dir_all(
            d.path()
                .join(format!("masterdir-{}/usr", std::env::consts::ARCH)),
        )
        .unwrap();
        assert!(r.masterdir().is_some());
        fs::create_dir_all(d.path().join("srcpkgs/foo")).unwrap();
        std::os::unix::fs::symlink("foo", d.path().join("srcpkgs/foo-devel")).unwrap();
        assert_eq!(list_packages(&r), ["foo"]);
        // etc/conf overrides
        fs::create_dir(d.path().join("etc")).unwrap();
        fs::write(
            d.path().join("etc/conf"),
            "export XBPS_HOSTDIR=/h\nXBPS_MASTERDIR=$X/m\n",
        )
        .unwrap();
        assert_eq!(r.hostdir(), Path::new("/h"));
        assert!(r.masterdir().is_some(), "$-values are ignored");
        fs::write(d.path().join("etc/conf"), "").unwrap();
        let bp = d.path().join("hostdir/binpkgs/nonfree");
        fs::create_dir_all(&bp).unwrap();
        fs::write(bp.join("foo-1.0_1.x86_64.xbps"), "").unwrap();
        fs::write(bp.join("foo-1.0_10.x86_64.xbps"), "").unwrap();
        fs::write(bp.join("foo-devel-1.0_1.x86_64.xbps"), "").unwrap();
        assert_eq!(find_binpkgs(&r, "foo", "1.0", "1").len(), 1);
    }

    #[test]
    fn tools_and_clone_guard() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(missing_tools_in(d.path().as_os_str()).len(), 3);
        for t in ["git", "xbps-install", "xbps-uhelper"] {
            let p = d.path().join(t);
            fs::write(&p, "").unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(missing_tools_in(d.path().as_os_str()).is_empty());
        fs::write(d.path().join("keep"), "").unwrap();
        assert!(matches!(
            clone(&Never, d.path()),
            Err(Error::DestNotEmpty(_))
        ));
    }

    struct Never;
    impl CommandRunner for Never {
        fn run(&self, _: &Cmd) -> io::Result<crate::exec::Output> {
            panic!("must not run")
        }
    }

    #[test]
    fn classify_phases() {
        use BuildState::*;
        let c = classify;
        assert_eq!(
            c("=> foo-1.0_1: installing host dependencies: pkg-config"),
            Some(ResolvingDependencies)
        );
        assert_eq!(c("=> foo-1.0_1: running do-fetch hook"), Some(Preparing));
        assert_eq!(c("=> foo-1.0_1: running do-configure ..."), Some(Building));
        assert_eq!(c("=> foo-1.0_1: running do-build ..."), Some(Building));
        assert_eq!(c("=> foo-1.0_1: running do-install ..."), Some(Packaging));
        assert_eq!(
            c("=> foo-1.0_1: creating foo-1.0_1.x86_64.xbps"),
            Some(Packaging)
        );
        assert_eq!(c("=> foo-1.0_1: running pre-fetch hook"), Some(Preparing));
        assert_eq!(c("=> foo-1.0_1: running pre-extract hook"), Some(Preparing));
        assert_eq!(c("=> foo-1.0_1: running pre-build hook"), Some(Building));
        assert_eq!(c("=> foo-1.0_1: registering package"), Some(Packaging));
        assert_eq!(c("creating directory /x"), None);
        assert_eq!(c("checking for gcc... yes"), None);
    }

    /// Lines as xbps-src writes them (void-packages 88d3cec, 2026-12): the functions of a
    /// template or build style are named with underscores, only the hooks with dashes.
    #[test]
    fn classify_real_output() {
        use BuildState::*;
        let states: Vec<_> = [
            "=> boidok-2.3.2_1: installing target dependencies: zlib-devel-1.4_1 ...",
            "=> boidok-2.3.2_1: running do-fetch hook: 00-distfiles ...",
            "=> tree-2.3.2_1: verifying checksum for distfile 'tree-2.3.2.tgz'... OK.",
            "=> boidfail-2.3.2_1: running do_configure ...",
            "=> boidsleep-2.3.2_1: running pre_build ...",
            "=> tree-2.3.2_1: running do_build ...",
            "=> tree-2.3.2_1: running pre-install hook: 98-fixup-gir-path ...",
            "=> tree-2.3.2_1: running do_install ...",
            "=> tree-2.3.2_1: running post-install hook: 99-pkglint-warn-cross-cruft ...",
            "=> Creating tree-2.3.2_1.x86_64.xbps for repository /host/binpkgs ...",
            "=> Registering new packages to /host/binpkgs",
        ]
        .into_iter()
        .map(classify)
        .collect();
        let want = [
            ResolvingDependencies,
            Preparing,
            Preparing,
            Building,
            Building,
            Building,
            Building,
            Packaging,
            Packaging,
            Packaging,
            Packaging,
        ];
        assert_eq!(states, want.map(Some));
        assert_eq!(
            classify("=> ERROR: boidfail-2.3.2_1: do_build: 'false' exited with 1"),
            None
        );
    }

    fn collect(rx: Receiver<BuildEvent>) -> Vec<BuildEvent> {
        let mut v = vec![];
        while let Ok(e) = rx.recv_timeout(Duration::from_secs(20)) {
            let end = matches!(e, BuildEvent::Finished { .. });
            v.push(e);
            if end {
                break;
            }
        }
        v
    }

    #[test]
    fn build_streams_fails_and_logs() {
        let (d, r) =
            fake_repo("#!/bin/sh\necho \"=> $2: running do-build\"\necho oops >&2\nexit 3\n");
        let logs = d.path().join("logs");
        let (_b, rx) = Build::spawn(&r, &["pkg", "foo"], &logs).unwrap();
        let ev = collect(rx);
        assert!(ev.contains(&BuildEvent::Line("=> foo: running do-build".into())));
        assert!(ev.contains(&BuildEvent::Line("oops".into())));
        assert!(ev.contains(&BuildEvent::State(BuildState::Building)));
        assert!(ev.contains(&BuildEvent::State(BuildState::Failed("exit 3".into()))));
        assert!(matches!(
            ev.last(),
            Some(BuildEvent::Finished {
                status: Some(3),
                ..
            })
        ));
        let l = list_logs(&logs);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].pkg, "foo");
        assert_eq!(l[0].outcome, Some(BuildOutcome::Failed("3".into())));
        assert!(
            fs::read_to_string(&l[0].path)
                .unwrap()
                .contains("running do-build")
        );
    }

    #[test]
    fn build_completes() {
        let (d, r) = fake_repo("#!/bin/sh\necho hi\n");
        let (_b, rx) = Build::spawn(&r, &["pkg", "foo"], &d.path().join("l")).unwrap();
        assert!(collect(rx).contains(&BuildEvent::State(BuildState::Completed)));
        assert_eq!(
            list_logs(&d.path().join("l"))[0].outcome,
            Some(BuildOutcome::Completed)
        );
    }

    #[test]
    fn cancel_is_quick() {
        let (d, r) = fake_repo("#!/bin/sh\necho start\nsleep 30\n");
        let (b, rx) = Build::spawn(&r, &["pkg", "foo"], &d.path().join("l")).unwrap();
        loop {
            if rx.recv_timeout(Duration::from_secs(10)).unwrap() == BuildEvent::Line("start".into())
            {
                break;
            }
        }
        let t = Instant::now();
        b.cancel();
        let ev = collect(rx);
        assert!(t.elapsed() < Duration::from_secs(4));
        assert!(ev.contains(&BuildEvent::State(BuildState::Cancelled)));
        assert_eq!(
            list_logs(&d.path().join("l"))[0].outcome,
            Some(BuildOutcome::Cancelled)
        );
    }

    #[test]
    fn symlinked_template_conf_comment_log_tail_and_failed_spawn() {
        use std::os::unix::fs::symlink;
        let (d, r) = fake_repo("#!/bin/sh\n");
        // a symlinked template file is not written through
        fs::create_dir_all(d.path().join("srcpkgs/foo")).unwrap();
        let victim = d.path().join("victim");
        fs::write(&victim, "keep").unwrap();
        symlink(&victim, d.path().join("srcpkgs/foo/template")).unwrap();
        assert!(write_template(&r, "foo", "x", true).is_err());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
        // an inline comment in etc/conf
        fs::create_dir(d.path().join("etc")).unwrap();
        fs::write(d.path().join("etc/conf"), "XBPS_HOSTDIR=hd # c\n").unwrap();
        assert_eq!(r.hostdir(), d.path().join("hd"));
        // a split multibyte char at the tail boundary
        let l = d.path().join("a-1.log");
        let mut body = "\u{e9}".repeat(300).into_bytes();
        body.extend(b"\n# result: completed duration=1\n");
        fs::write(&l, body).unwrap();
        assert_eq!(outcome_of(&l), Some(BuildOutcome::Completed));
        // a failed spawn leaves no log
        let bad = d.path().join("empty");
        fs::create_dir(&bad).unwrap();
        fs::remove_file(d.path().join("xbps-src")).unwrap();
        assert!(Build::spawn(&r, &["pkg", "x"], &bad).is_err());
        assert_eq!(fs::read_dir(&bad).unwrap().count(), 0);
    }

    #[test]
    fn log_names_keep_dashes_and_never_collide() {
        let (d, r) = fake_repo("#!/bin/sh\necho hi\n");
        let ld = d.path().join("l");
        for _ in 0..2 {
            let (_b, rx) = Build::spawn(&r, &["pkg", "my-pkg"], &ld).unwrap();
            collect(rx);
        }
        let l = list_logs(&ld);
        assert_eq!(l.len(), 2);
        assert!(l.iter().all(|e| e.pkg == "my-pkg"));
    }

    #[test]
    fn finished_despite_lingering_grandchild() {
        let (d, r) = fake_repo("#!/bin/sh\nsleep 8 &\necho hi\nexit 0\n");
        let (_b, rx) = Build::spawn(&r, &["pkg", "foo"], &d.path().join("l")).unwrap();
        let t = Instant::now();
        let ev = collect(rx);
        assert!(t.elapsed() < Duration::from_secs(6));
        assert!(ev.contains(&BuildEvent::State(BuildState::Completed)));
    }

    #[test]
    fn late_cancel_keeps_success() {
        let (d, r) = fake_repo("#!/bin/sh\nexit 0\n");
        let (b, rx) = Build::spawn(&r, &["pkg", "foo"], &d.path().join("l")).unwrap();
        let ev = collect(rx);
        b.cancel();
        assert!(ev.contains(&BuildEvent::State(BuildState::Completed)));
    }

    #[cfg(feature = "testkit")]
    #[test]
    fn git_status_via_runner() {
        use crate::testkit::FakeRunner;
        let (_d, r) = fake_repo("#!/bin/sh\n");
        let f = FakeRunner::new();
        f.push_exit(0, "master\n", "")
            .push_exit(0, " M srcpkgs/foo/template\n", "");
        let s = r.status(&f);
        assert_eq!(
            (s.branch.as_deref(), s.dirty, s.bootstrapped),
            (Some("master"), Some(true), false)
        );
        let c = f.calls();
        assert_eq!(c[0].argv[0], "git");
        assert_eq!(c[0].argv[3], "rev-parse");
        // not a repo: git fails, status degrades to None
        f.push_exit(128, "", "fatal").push_exit(128, "", "fatal");
        let s = r.status(&f);
        assert_eq!((s.branch, s.dirty), (None, None));
    }

    /// `RUNKIT_VOID_PACKAGES=/path/to/void-packages cargo test -- --ignored`
    #[test]
    #[ignore]
    fn real_checkout() {
        let Ok(p) = std::env::var("RUNKIT_VOID_PACKAGES") else {
            return;
        };
        let r = Repo::open(Path::new(&p)).unwrap();
        let s = r.status(&crate::exec::RealRunner);
        assert!(s.templates > 100, "{s:?}");
        for n in list_packages(&r).iter().take(20) {
            let i = read_info(&r, n).unwrap();
            assert!(!i.version.is_empty() || !i.pkgname.is_empty(), "{n}");
        }
    }
}
