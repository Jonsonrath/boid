//! `Paths` (the single choke point for every filesystem location), the root-confined symlink
//! resolver, bounded untrusted reads, XDG resolution and `Config` (TOML).
//!
//! Void layout (from the runit and Void sources, not checked on a booted system): `/var/service` ->
//! `../run/runit/runsvdir/current` -> `/etc/runit/runsvdir/current` -> `default`. Nothing here
//! hard-codes that chain: the active runlevel is the basename of whatever `/var/service` resolves
//! to, and "default" is only the directory literally named `default`.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{FileType, Mode, OFlags, fstat, open};

use crate::exec::EscKind;

/// Maximum symlinks followed by [`Paths::resolve`] (the kernel's own limit is 40).
pub const MAX_HOPS: usize = 40;
/// Config files larger than this are rejected.
pub const CONFIG_MAX: usize = 64 * 1024;
/// Poll interval bounds (ms) applied to the config value.
pub const POLL_MS_RANGE: (u64, u64) = (100, 60_000);

/// Why [`Paths::resolve`] failed. All variants mean "treat the link as dangling".
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Dangling {
    #[error("path does not exist")]
    Missing,
    #[error("too many symbolic links")]
    Loop,
    #[error("path escapes the root")]
    Escapes,
    #[error("I/O error: {0}")]
    Io(io::ErrorKind),
}

/// Every well-known location, re-rooted under `root` (`/` in production, a tempdir in tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub root: PathBuf,
    /// The invoking user's home (never re-rooted).
    pub home: PathBuf,
    /// Owner required of files root will execute; 0 in production.
    pub trusted_uid: u32,
    /// `$XDG_CONFIG_HOME/runkit`
    pub config_dir: PathBuf,
    /// `$XDG_STATE_HOME/runkit`
    pub state_dir: PathBuf,
}

fn xdg(var: Option<&str>, home: &Path, default_rel: &str) -> PathBuf {
    match var {
        // The XDG spec says relative values are invalid and must be ignored.
        Some(v) if Path::new(v).is_absolute() => PathBuf::from(v),
        _ => home.join(default_rel),
    }
}

fn components(p: &Path) -> VecDeque<OsString> {
    p.components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_os_string()),
            Component::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect()
}

impl Paths {
    /// Reads `HOME`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME` from the environment.
    ///
    /// # Panics
    /// Under `cfg(test)` if `root` is `/`, so unit tests can never touch the host.
    pub fn new(root: &Path) -> Paths {
        let env = |k| std::env::var(k).ok();
        Paths::with_env(
            root,
            env("HOME").as_deref(),
            env("XDG_CONFIG_HOME").as_deref(),
            env("XDG_STATE_HOME").as_deref(),
        )
    }

    /// Like [`Paths::new`] with the environment values passed in (pure; used by tests).
    pub fn with_env(
        root: &Path,
        home: Option<&str>,
        xdg_config_home: Option<&str>,
        xdg_state_home: Option<&str>,
    ) -> Paths {
        #[cfg(test)]
        assert!(
            root != Path::new("/"),
            "Paths::new(\"/\") is forbidden under test"
        );
        // An absent or relative HOME gets a path that cannot exist rather than the cwd or `/`.
        let home = match home {
            Some(h) if Path::new(h).is_absolute() => PathBuf::from(h),
            _ => PathBuf::from("/nonexistent-home"),
        };
        Paths {
            root: root.to_path_buf(),
            config_dir: xdg(xdg_config_home, &home, ".config").join(crate::APP),
            state_dir: xdg(xdg_state_home, &home, ".local/state").join(crate::APP),
            home,
            trusted_uid: 0,
        }
    }

    /// `/abs/path` re-rooted under `root`.
    pub fn at(&self, abs: &str) -> PathBuf {
        self.root.join(abs.trim_start_matches('/'))
    }

    pub fn etc_sv(&self) -> PathBuf {
        self.at("/etc/sv")
    }
    /// `/etc/runit/runsvdir`, the directory holding runlevels.
    pub fn runsvdir_etc(&self) -> PathBuf {
        self.at("/etc/runit/runsvdir")
    }
    /// `/etc/runit/runsvdir/<runlevel>`; `rl` must already be a validated name.
    pub fn runlevel_dir(&self, rl: &str) -> PathBuf {
        self.runsvdir_etc().join(rl)
    }
    /// `/etc/runit/runsvdir/default`: the default runlevel (a directory literally named `default`).
    pub fn default_runlevel_dir(&self) -> PathBuf {
        self.runlevel_dir("default")
    }
    /// `/var/service`: a symlink to the *active* runsvdir; follow it with [`Paths::active_runlevel`].
    pub fn var_service(&self) -> PathBuf {
        self.at("/var/service")
    }
    /// `/run/runit`, holding `supervise.*` for runsv of log services.
    pub fn run_runit(&self) -> PathBuf {
        self.at("/run/runit")
    }
    pub fn proc(&self) -> PathBuf {
        self.at("/proc")
    }
    pub fn var_log(&self) -> PathBuf {
        self.at("/var/log")
    }
    /// `<root>/usr/bin/sv` (tests put a stub there).
    pub fn sv_bin(&self) -> PathBuf {
        self.at("/usr/bin/sv")
    }
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }
    pub fn audit_log(&self) -> PathBuf {
        self.state_dir.join("audit.log")
    }
    pub fn tracing_log(&self) -> PathBuf {
        self.state_dir.join("runkit.log")
    }

    /// Resolves `p`, a path under `root`, following symlinks inside the root only: absolute link
    /// targets are re-rooted, relative ones start at the link's directory, and `..` that would climb
    /// above `root` is [`Dangling::Escapes`]. The result has no symlink components and exists.
    /// At most [`MAX_HOPS`] links are followed. Never uses the OS `canonicalize`.
    pub fn resolve(&self, p: &Path) -> Result<PathBuf, Dangling> {
        let rel = p.strip_prefix(&self.root).map_err(|_| Dangling::Escapes)?;
        let mut pending = components(rel);
        let mut stack: Vec<OsString> = Vec::new();
        let mut hops = 0;
        while let Some(c) = pending.pop_front() {
            if c == ".." {
                stack.pop().ok_or(Dangling::Escapes)?;
                continue;
            }
            let cand = self.root.join(stack.iter().collect::<PathBuf>()).join(&c);
            let md = std::fs::symlink_metadata(&cand).map_err(|e| match e.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Dangling::Missing,
                k => Dangling::Io(k),
            })?;
            if md.file_type().is_symlink() {
                hops += 1;
                if hops > MAX_HOPS {
                    return Err(Dangling::Loop);
                }
                let target = std::fs::read_link(&cand).map_err(|e| Dangling::Io(e.kind()))?;
                if target.has_root() {
                    stack.clear();
                }
                for part in components(&target).into_iter().rev() {
                    pending.push_front(part);
                }
            } else {
                stack.push(c);
            }
        }
        Ok(self.root.join(stack.iter().collect::<PathBuf>()))
    }

    /// Name of the active runlevel: the basename of `/var/service` fully resolved
    /// (`None` if it does not resolve: runit is not init, e.g. a container).
    pub fn active_runlevel(&self) -> Option<String> {
        let real = self.resolve(&self.var_service()).ok()?;
        real.file_name()?.to_str().map(str::to_owned)
    }
}

/// Reads at most `max` bytes of a regular file, safely for untrusted locations: opened
/// `O_NONBLOCK|O_NOFOLLOW|O_NOCTTY|O_CLOEXEC`, then `fstat` must say regular file (a FIFO or device
/// would otherwise hang or lie), then up to `max + 1` bytes are read; more than `max` is an error.
pub fn read_bounded(p: &Path, max: usize) -> io::Result<Vec<u8>> {
    let buf = read_prefix(p, max + 1)?;
    if buf.len() > max {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file too long"));
    }
    Ok(buf)
}

/// Like [`read_bounded`], but a longer file is cut at `len` bytes instead of refused.
pub(crate) fn read_prefix(p: &Path, len: usize) -> io::Result<Vec<u8>> {
    let fd = open(
        p,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if FileType::from_raw_mode(fstat(&fd)?.st_mode) != FileType::RegularFile {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut buf = Vec::new();
    std::fs::File::from(fd)
        .take(len as u64)
        .read_to_end(&mut buf)?;
    Ok(buf)
}

/// User configuration, `$XDG_CONFIG_HOME/runkit/config.toml`. Unknown keys are ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Poll interval, clamped to [`POLL_MS_RANGE`]. Default 2000.
    pub poll_ms: u64,
    pub escalate: Option<EscKind>,
    /// Extra user svdirs to consider. A leading `~` is expanded.
    pub user_svdirs: Vec<PathBuf>,
    /// Where user "available" units live. Default `~/.config/sv`, `~/.local/share/sv` (UNVERIFIED convention).
    pub user_available: Vec<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read config: {0}")]
    Io(#[from] io::Error),
    /// The parser's message, which quotes the file: already safe to print.
    #[error("invalid config: {0}")]
    Toml(String),
    #[error("unknown escalator {0:?} (expected sudo, doas or pkexec)")]
    BadEscalator(String),
    #[error("path {0:?} is not absolute (use an absolute path or a leading ~/)")]
    NotAbsolute(String),
}

impl From<toml::de::Error> for ConfigError {
    fn from(e: toml::de::Error) -> Self {
        ConfigError::Toml(crate::model::display_safe_text(&e.to_string()).into_owned())
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct RawConfig {
    poll_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    escalate: Option<String>,
    user_svdirs: Option<Vec<String>>,
    user_available: Option<Vec<String>>,
}

fn expand(s: &str, home: &Path) -> Result<PathBuf, ConfigError> {
    let p = if s == "~" {
        home.to_path_buf()
    } else if let Some(rest) = s.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(s)
    };
    if p.is_absolute() {
        Ok(p)
    } else {
        Err(ConfigError::NotAbsolute(s.to_string()))
    }
}

impl Config {
    /// Defaults for a given home.
    pub fn defaults(home: &Path) -> Config {
        Config {
            poll_ms: 2000,
            escalate: None,
            user_svdirs: vec![],
            user_available: vec![home.join(".config/sv"), home.join(".local/share/sv")],
        }
    }

    /// Parses config text. `home` expands `~`.
    pub fn parse(text: &str, home: &Path) -> Result<Config, ConfigError> {
        let raw: RawConfig = toml::from_str(text)?;
        let mut c = Config::defaults(home);
        if let Some(ms) = raw.poll_ms {
            c.poll_ms = ms.clamp(POLL_MS_RANGE.0, POLL_MS_RANGE.1);
        }
        if let Some(e) = raw.escalate {
            c.escalate = Some(EscKind::parse(&e).ok_or(ConfigError::BadEscalator(e))?);
        }
        for (src, dst) in [
            (raw.user_svdirs, &mut c.user_svdirs),
            (raw.user_available, &mut c.user_available),
        ] {
            if let Some(list) = src {
                *dst = list
                    .iter()
                    .map(|s| expand(s, home))
                    .collect::<Result<_, _>>()?;
            }
        }
        Ok(c)
    }

    /// Loads `paths.config_file()`; a missing file means defaults. Does not apply the environment.
    pub fn load(paths: &Paths) -> Result<Config, ConfigError> {
        match read_bounded(&paths.config_file(), CONFIG_MAX) {
            Ok(b) => {
                let text = String::from_utf8(b)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                Config::parse(&text, &paths.home)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::defaults(&paths.home)),
            Err(e) => Err(e.into()),
        }
    }

    /// `RUNKIT_ESCALATE` wins over the file. An empty value is ignored; an invalid one is an error.
    pub fn apply_env(&mut self, runkit_escalate: Option<&str>) -> Result<(), ConfigError> {
        match runkit_escalate {
            None | Some("") => Ok(()),
            Some(v) => {
                self.escalate =
                    Some(EscKind::parse(v).ok_or_else(|| ConfigError::BadEscalator(v.into()))?);
                Ok(())
            }
        }
    }

    /// The config file text for `self`; paths under `home` are written as `~/...`.
    pub fn to_toml(&self, home: &Path) -> Result<String, ConfigError> {
        let paths = |v: &[PathBuf]| -> Result<Vec<String>, ConfigError> {
            v.iter()
                .map(|p| {
                    let s = match p.strip_prefix(home) {
                        Ok(r) if r.as_os_str().is_empty() => Some("~".to_owned()),
                        Ok(r) => r.to_str().map(|r| format!("~/{r}")),
                        Err(_) => p.to_str().map(str::to_owned),
                    };
                    s.ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "path is not UTF-8").into()
                    })
                })
                .collect()
        };
        let raw = RawConfig {
            poll_ms: Some(self.poll_ms),
            escalate: self.escalate.map(|e| e.name().to_owned()),
            user_svdirs: Some(paths(&self.user_svdirs)?),
            user_available: Some(paths(&self.user_available)?),
        };
        let text = toml::to_string(&raw)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        Config::parse(&text, home)?; // the file must load again with the same parser
        Ok(text)
    }

    /// Atomically writes `paths.config_file()`: a 0600 temp file in the same directory, fsync,
    /// rename, fsync of the directory. The directory is created 0700. A symlink at the destination
    /// is refused (never followed, never replaced). `RUNKIT_ESCALATE` is not persisted.
    pub fn save(&self, paths: &Paths) -> Result<(), ConfigError> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);

        let text = self.to_toml(&paths.home)?;
        let (dest, dir) = (paths.config_file(), &paths.config_dir);
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::DirBuilder::new().mode(0o700).create(dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        match std::fs::symlink_metadata(&dest) {
            Ok(m) if !m.is_file() => {
                return Err(io::Error::other(
                    "config.toml is not a regular file; refusing to replace it",
                )
                .into());
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        let tmp = dir.join(format!(
            ".config.toml.{}.{}.tmp",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let write = || -> io::Result<()> {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &dest)?;
            std::fs::File::open(dir)?.sync_all()
        };
        write().inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        Ok(())
    }
}

/// Validated `poll_ms` from the text box.
pub fn parse_poll(text: &str) -> Result<u64, String> {
    let ms: u64 = text
        .trim()
        .trim_end_matches("ms")
        .trim()
        .parse()
        .map_err(|_| "poll_ms must be a whole number of milliseconds".to_string())?;
    let (lo, hi) = POLL_MS_RANGE;
    if (lo..=hi).contains(&ms) {
        Ok(ms)
    } else {
        Err(format!("poll_ms must be between {lo} and {hi}"))
    }
}

/// Validated directory list: comma separated, `~/` expanded, everything absolute.
pub fn parse_dirs(text: &str, home: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<PathBuf> = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let p = match part.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(part),
        };
        if !p.is_absolute() {
            return Err(format!(
                "\"{}\" is not absolute (use /path or ~/path)",
                crate::model::display_safe(part)
            ));
        }
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_and_dir_parsing() {
        assert_eq!(parse_poll(" 500 ms "), Ok(500));
        assert!(parse_poll("50").is_err());
        assert!(parse_poll("70000").is_err());
        assert!(parse_poll("fast").is_err());
        let home = Path::new("/home/u");
        assert_eq!(
            parse_dirs("~/sv, /srv/sv ,,~/sv", home),
            Ok(vec!["/home/u/sv".into(), "/srv/sv".into()])
        );
        assert!(parse_dirs("rel/dir", home).is_err());
    }

    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    fn fixture() -> (TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::with_env(d.path(), Some("/home/u"), None, None);
        (d, p)
    }
    fn mk(p: &Paths, abs: &str) -> PathBuf {
        let d = p.at(abs);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn ln(p: &Paths, target: &str, link_abs: &str) {
        let l = p.at(link_abs);
        std::fs::create_dir_all(l.parent().unwrap()).unwrap();
        symlink(target, l).unwrap();
    }

    #[test]
    #[should_panic(expected = "forbidden under test")]
    fn new_panics_on_slash_under_test() {
        let _ = Paths::new(Path::new("/"));
    }

    #[test]
    fn new_accepts_a_fixture_root() {
        let (d, p) = fixture();
        assert_eq!(Paths::new(d.path()).root, p.root);
    }

    #[test]
    fn well_known_locations_are_rerooted() {
        let (d, p) = fixture();
        assert_eq!(p.etc_sv(), d.path().join("etc/sv"));
        assert_eq!(
            p.default_runlevel_dir(),
            d.path().join("etc/runit/runsvdir/default")
        );
        assert_eq!(
            p.runlevel_dir("single"),
            d.path().join("etc/runit/runsvdir/single")
        );
        assert_eq!(p.var_service(), d.path().join("var/service"));
        assert_eq!(p.sv_bin(), d.path().join("usr/bin/sv"));
        assert_eq!(p.at("//etc/x"), d.path().join("etc/x"));
    }

    #[test]
    fn xdg_resolution() {
        let r = Path::new("/tmp/fixture");
        let p = Paths::with_env(r, Some("/home/u"), None, None);
        assert_eq!(
            p.config_file(),
            Path::new("/home/u/.config/runkit/config.toml")
        );
        assert_eq!(
            p.audit_log(),
            Path::new("/home/u/.local/state/runkit/audit.log")
        );
        assert_eq!(
            p.tracing_log(),
            Path::new("/home/u/.local/state/runkit/runkit.log")
        );
        let p = Paths::with_env(r, Some("/home/u"), Some("/xc"), Some("/xs"));
        assert_eq!(p.config_file(), Path::new("/xc/runkit/config.toml"));
        assert_eq!(p.audit_log(), Path::new("/xs/runkit/audit.log"));
        // relative and empty values are ignored (XDG spec); bad HOME cannot become the cwd
        let p = Paths::with_env(r, Some("/home/u"), Some("rel"), Some(""));
        assert_eq!(p.config_dir, Path::new("/home/u/.config/runkit"));
        assert_eq!(p.state_dir, Path::new("/home/u/.local/state/runkit"));
        let p = Paths::with_env(r, Some("relative"), None, None);
        assert_eq!(p.home, Path::new("/nonexistent-home"));
        assert_eq!(
            Paths::with_env(r, None, None, None).home,
            Path::new("/nonexistent-home")
        );
    }

    #[test]
    fn resolve_plain_absolute_and_relative() {
        let (d, p) = fixture();
        mk(&p, "/etc/sv/foo");
        ln(&p, "/etc/sv/foo", "/etc/runit/runsvdir/default/foo"); // absolute target, re-rooted
        ln(&p, "../../../sv/foo", "/etc/runit/runsvdir/single/foo"); // relative target
        let want = d.path().join("etc/sv/foo");
        assert_eq!(
            p.resolve(&p.at("/etc/runit/runsvdir/default/foo")).unwrap(),
            want
        );
        assert_eq!(
            p.resolve(&p.at("/etc/runit/runsvdir/single/foo")).unwrap(),
            want
        );
        assert_eq!(p.resolve(&p.at("/etc/sv/foo")).unwrap(), want);
        assert_eq!(p.resolve(&p.at("/etc/sv/./foo/../foo")).unwrap(), want);
        assert_eq!(p.resolve(d.path()).unwrap(), d.path());
    }

    #[test]
    fn resolve_absolute_target_never_leaves_the_fixture() {
        let (d, p) = fixture();
        // A host file exists at the same absolute path outside the root; it must not be reached.
        ln(&p, "/etc/passwd", "/etc/runit/runsvdir/default/pw");
        assert_eq!(
            p.resolve(&p.at("/etc/runit/runsvdir/default/pw")),
            Err(Dangling::Missing)
        );
        mk(&p, "/etc");
        std::fs::write(p.at("/etc/passwd"), "x").unwrap();
        assert_eq!(
            p.resolve(&p.at("/etc/runit/runsvdir/default/pw")).unwrap(),
            d.path().join("etc/passwd")
        );
    }

    #[test]
    fn resolve_void_chain() {
        let (d, p) = fixture();
        mk(&p, "/etc/runit/runsvdir/default");
        mk(&p, "/etc/runit/runsvdir/single");
        mk(&p, "/run/runit/runsvdir");
        ln(&p, "default", "/etc/runit/runsvdir/current");
        ln(
            &p,
            "/etc/runit/runsvdir/current",
            "/run/runit/runsvdir/current",
        );
        ln(&p, "../run/runit/runsvdir/current", "/var/service");
        assert_eq!(
            p.resolve(&p.var_service()).unwrap(),
            d.path().join("etc/runit/runsvdir/default")
        );
        assert_eq!(p.active_runlevel().as_deref(), Some("default"));
        // Switching the runlevel changes the active one; "default" stays the literal default dir.
        std::fs::remove_file(p.at("/etc/runit/runsvdir/current")).unwrap();
        ln(&p, "single", "/etc/runit/runsvdir/current");
        assert_eq!(p.active_runlevel().as_deref(), Some("single"));
        assert_eq!(
            p.default_runlevel_dir(),
            d.path().join("etc/runit/runsvdir/default")
        );
        // Not runit-as-init: /var/service missing.
        std::fs::remove_file(p.var_service()).unwrap();
        assert_eq!(p.active_runlevel(), None);
    }

    #[test]
    fn resolve_dot_dot_through_a_symlinked_dir() {
        let (d, p) = fixture();
        mk(&p, "/a/b/c");
        mk(&p, "/x");
        ln(&p, "/a/b/c", "/x/l"); // x/l/.. must mean a/b, not x
        assert_eq!(p.resolve(&p.at("/x/l/..")).unwrap(), d.path().join("a/b"));
    }

    #[test]
    fn resolve_loops() {
        let (_d, p) = fixture();
        ln(&p, "b", "/a");
        ln(&p, "a", "/b");
        assert_eq!(p.resolve(&p.at("/a")), Err(Dangling::Loop));
        ln(&p, "self", "/self");
        assert_eq!(p.resolve(&p.at("/self")), Err(Dangling::Loop));
    }

    #[test]
    fn resolve_hop_limit_is_forty() {
        let (d, p) = fixture();
        mk(&p, "/t");
        ln(&p, "/t", "/l1");
        for i in 2..=45 {
            ln(&p, &format!("/l{}", i - 1), &format!("/l{i}"));
        }
        assert_eq!(p.resolve(&p.at("/l40")).unwrap(), d.path().join("t"));
        assert_eq!(p.resolve(&p.at("/l41")), Err(Dangling::Loop));
    }

    #[test]
    fn resolve_escaping_root_is_dangling() {
        let (d, p) = fixture();
        mk(&p, "/etc/sv");
        ln(&p, "../../../../../../etc/passwd", "/etc/sv/up"); // climbs above the root
        assert_eq!(p.resolve(&p.at("/etc/sv/up")), Err(Dangling::Escapes));
        ln(&p, "..", "/top"); // exactly at root, then one more
        assert_eq!(p.resolve(&p.at("/top")), Err(Dangling::Escapes));
        assert_eq!(p.resolve(&p.at("/etc/../../x")), Err(Dangling::Escapes));
        // inputs outside the root are rejected outright (also a sibling with a common string prefix)
        assert_eq!(p.resolve(Path::new("/etc/passwd")), Err(Dangling::Escapes));
        let sibling = PathBuf::from(format!("{}-evil/x", d.path().display()));
        assert_eq!(p.resolve(&sibling), Err(Dangling::Escapes));
        // `..` that stays inside the root is fine
        assert!(p.resolve(&p.at("/etc/sv/../sv")).is_ok());
    }

    #[test]
    fn resolve_missing_and_dangling() {
        let (_d, p) = fixture();
        mk(&p, "/etc/sv");
        ln(&p, "/etc/sv/gone", "/etc/sv/dangling");
        assert_eq!(p.resolve(&p.at("/etc/sv/nope")), Err(Dangling::Missing));
        assert_eq!(p.resolve(&p.at("/etc/sv/dangling")), Err(Dangling::Missing));
        std::fs::write(p.at("/etc/file"), "").unwrap();
        assert_eq!(p.resolve(&p.at("/etc/file/below")), Err(Dangling::Missing));
    }

    #[test]
    fn a_config_error_quotes_the_file_without_control_characters() {
        let e = Config::parse("poll_ms = \u{1b}]0;x\u{7}\r", Path::new("/h")).unwrap_err();
        let shown = e.to_string();
        assert!(
            !shown
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t'),
            "{shown:?}"
        );
        assert!(
            std::error::Error::source(&e).is_none(),
            "no raw text behind it"
        );
    }

    #[test]
    fn read_bounded_reads_and_limits() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        std::fs::write(&f, b"hello").unwrap();
        assert_eq!(read_bounded(&f, 5).unwrap(), b"hello");
        assert_eq!(read_bounded(&f, 100).unwrap(), b"hello");
        assert_eq!(
            read_bounded(&f, 4).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        std::fs::write(&f, b"").unwrap();
        assert!(read_bounded(&f, 0).unwrap().is_empty());
        assert_eq!(
            read_bounded(&d.path().join("none"), 5).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn read_bounded_rejects_fifo_without_blocking() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("fifo");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &f,
            FileType::Fifo,
            Mode::from_bits_truncate(0o600),
            0,
        )
        .unwrap();
        // No writer exists; a blocking open would hang this test.
        assert_eq!(
            read_bounded(&f, 20).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn read_bounded_rejects_devices_dirs_and_symlinks() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(
            read_bounded(Path::new("/dev/zero"), 20).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(read_bounded(d.path(), 20).is_err());
        let f = d.path().join("f");
        std::fs::write(&f, b"x").unwrap();
        let l = d.path().join("l");
        symlink(&f, &l).unwrap();
        assert!(read_bounded(&l, 20).is_err(), "O_NOFOLLOW");
    }

    #[test]
    fn config_defaults_and_parse() {
        let home = Path::new("/home/u");
        let d = Config::defaults(home);
        assert_eq!(d.poll_ms, 2000);
        assert_eq!(d.escalate, None);
        assert_eq!(
            d.user_available,
            [
                PathBuf::from("/home/u/.config/sv"),
                PathBuf::from("/home/u/.local/share/sv")
            ]
        );
        assert_eq!(Config::parse("", home).unwrap(), d);
        let c = Config::parse(
            "poll_ms = 500\nescalate = \"doas\"\nuser_svdirs = [\"~/svc\", \"/srv/x\", \"~\"]\nuser_available = [\"~/units\"]\nfuture_key = 1\n",
            home,
        )
        .unwrap();
        assert_eq!(c.poll_ms, 500);
        assert_eq!(c.escalate, Some(EscKind::Doas));
        assert_eq!(
            c.user_svdirs,
            [
                PathBuf::from("/home/u/svc"),
                PathBuf::from("/srv/x"),
                PathBuf::from("/home/u")
            ]
        );
        assert_eq!(c.user_available, [PathBuf::from("/home/u/units")]);
    }

    #[test]
    fn config_clamps_and_rejects() {
        let home = Path::new("/h");
        assert_eq!(Config::parse("poll_ms = 1", home).unwrap().poll_ms, 100);
        assert_eq!(
            Config::parse("poll_ms = 99999999", home).unwrap().poll_ms,
            60_000
        );
        assert!(matches!(
            Config::parse("escalate = \"su\"", home),
            Err(ConfigError::BadEscalator(_))
        ));
        assert!(matches!(
            Config::parse("user_svdirs = [\"rel/dir\"]", home),
            Err(ConfigError::NotAbsolute(_))
        ));
        assert!(matches!(
            Config::parse("poll_ms = \"fast\"", home),
            Err(ConfigError::Toml(_))
        ));
        assert!(matches!(
            Config::parse("poll_ms = -5", home),
            Err(ConfigError::Toml(_))
        ));
        assert!(matches!(
            Config::parse("= broken", home),
            Err(ConfigError::Toml(_))
        ));
    }

    #[test]
    fn config_env_overrides_file() {
        let mut c = Config::parse("escalate = \"sudo\"", Path::new("/h")).unwrap();
        c.apply_env(None).unwrap();
        assert_eq!(c.escalate, Some(EscKind::Sudo));
        c.apply_env(Some("")).unwrap();
        assert_eq!(c.escalate, Some(EscKind::Sudo));
        c.apply_env(Some("pkexec")).unwrap();
        assert_eq!(c.escalate, Some(EscKind::Pkexec));
        assert!(c.apply_env(Some("rm")).is_err());
        assert_eq!(c.escalate, Some(EscKind::Pkexec));
    }

    #[test]
    fn config_load_from_file_missing_and_oversized() {
        let (_d, mut p) = fixture();
        let cd = tempfile::tempdir().unwrap();
        p.config_dir = cd.path().to_path_buf();
        p.home = PathBuf::from("/home/u");
        assert_eq!(Config::load(&p).unwrap(), Config::defaults(&p.home)); // missing file
        std::fs::write(p.config_file(), "poll_ms = 750\n").unwrap();
        assert_eq!(Config::load(&p).unwrap().poll_ms, 750);
        std::fs::write(p.config_file(), vec![b'#'; CONFIG_MAX + 1]).unwrap();
        assert!(matches!(Config::load(&p), Err(ConfigError::Io(_))));
        std::fs::write(p.config_file(), [0xff, 0xfe]).unwrap();
        assert!(matches!(Config::load(&p), Err(ConfigError::Io(_))));
    }

    #[test]
    fn config_save_roundtrip_and_safety() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, mut p) = fixture();
        let root = tempfile::tempdir().unwrap();
        p.home = PathBuf::from("/home/u");
        p.config_dir = root.path().join("cfg/runkit");
        let mut c = Config::defaults(&p.home);
        c.poll_ms = 750;
        c.escalate = Some(EscKind::Doas);
        c.user_svdirs = vec![PathBuf::from("/home/u/svc"), PathBuf::from("/srv/sv")];
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap(), c);
        let text = std::fs::read_to_string(p.config_file()).unwrap();
        assert!(
            text.contains("\"~/svc\"") && text.contains("\"/srv/sv\""),
            "{text}"
        );
        let mode = |f: &Path| std::fs::metadata(f).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&p.config_dir), 0o700);
        assert_eq!(mode(&p.config_file()), 0o600);
        // No temp files are left behind.
        assert_eq!(std::fs::read_dir(&p.config_dir).unwrap().count(), 1);
        // Overwrite works; a symlink destination is refused and its target untouched.
        c.poll_ms = 900;
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap().poll_ms, 900);
        let victim = root.path().join("victim");
        std::fs::write(&victim, "keep").unwrap();
        std::fs::remove_file(p.config_file()).unwrap();
        symlink(&victim, p.config_file()).unwrap();
        assert!(matches!(c.save(&p), Err(ConfigError::Io(_))));
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
        // Relative paths cannot round-trip and are rejected before anything is written.
        c.user_svdirs = vec![PathBuf::from("rel")];
        assert!(matches!(
            c.to_toml(&p.home),
            Err(ConfigError::NotAbsolute(_))
        ));
    }
}
