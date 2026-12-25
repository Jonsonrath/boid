//! Validation, pure planning and script rendering.
//!
//! Script text is built only from fixed templates plus allowlist-validated names and paths, so
//! nothing is ever quoted (SECURITY.md §0, §3.4, §4.1). Every precondition checked here is checked
//! again inside the script, immediately before acting.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::helper::{Action, SvCmd};
use crate::model::{
    Link, RunState, STATUS_BLOCK_LINES, Scope, Service, ServiceId, Snapshot, display_safe,
    is_valid_nonce, validate_name,
};
use crate::paths::Paths;

/// Which runlevel an enable/disable addresses. Ignored for user scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Default,
    Active,
    Both,
    /// Must name an entry of `Snapshot.runlevels`.
    Runlevel(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    Start,
    Stop,
    Restart,
    Reload,
    Once,
    Pause,
    Cont,
    Kill,
    Enable(Target),
    Disable(Target),
    SetAdminDown(bool),
}

/// A step the user can do directly (run on the engine worker, no escalation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectStep {
    /// `args` are everything after the `sv` binary: `["-w", "7", <cmd>, <control_path>]`.
    Sv {
        args: Vec<OsString>,
        svdir_env: Option<PathBuf>,
    },
    Symlink {
        target: PathBuf,
        link: PathBuf,
    },
    Unlink {
        link: PathBuf,
    },
    DownFile {
        dir: PathBuf,
        present: bool,
    },
}

/// The reviewed privileged script: the exact bytes sent on stdin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub text: String,
    /// 32 lowercase hex characters.
    pub nonce: String,
    /// Human descriptions; index = step number - 1.
    pub steps: Vec<String>,
    /// The same steps for `runkit-helper`, one per entry of `steps`; empty when the helper cannot
    /// express one of them (it only acts on names under its own fixed directories).
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub request: Vec<(ServiceId, Operation)>,
    pub direct: Vec<(ServiceId, DirectStep)>,
    pub script: Option<Script>,
    pub warnings: Vec<String>,
    /// Protected service name the user must type to confirm.
    pub needs_typed_confirm: Option<String>,
    pub generation: u64,
    pub created_at: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("invalid service name: {0}")]
    InvalidName(String),
    #[error("unacceptable path: {}", .0.display())]
    BadPath(PathBuf),
    #[error("untrusted files or directories: {0:?}")]
    Untrusted(Vec<PathBuf>),
    #[error("conflicting operations: {0}")]
    Conflict(String),
    #[error("not available: {0}")]
    NotAvailable(String),
    #[error("already enabled: {0}")]
    AlreadyEnabled(String),
    #[error("not enabled: {0}")]
    NotEnabled(String),
    /// An `sv` action on a system service that nothing supervises: `sv` can only fail.
    #[error(
        "{0} is not enabled: enable it (e), then runit supervises it. Enabling also starts it, unless it has a `down` file."
    )]
    NotSupervised(String),
    /// Like `NotSupervised`, for a service that another runlevel does have.
    #[error(
        "{name} is not in the active runlevel ({active}): runit does not supervise it now. It is enabled in another runlevel."
    )]
    NotInRunlevel { name: String, active: String },
    #[error("{0} is a real directory and cannot be disabled by unlinking")]
    DirNotDisablable(String),
    #[error("{0} is protected and cannot be part of a bulk request")]
    ProtectedInBulk(String),
    #[error("no privilege escalator available")]
    NoEscalator,
    #[error("escalation is disabled when --root is not /")]
    TestRoot,
}

// ---- Script text -----------------------------------------------------------------------------

/// Preamble shared by every script (SECURITY.md §3.4). `{N}` and `{SV}` are substituted; both come
/// from validated values (a 32-hex nonce and an allowlist-checked path).
const PREAMBLE: &str = r#"#!/bin/sh
set -u
PATH=/usr/bin:/bin
umask 022
cd / || exit 9
N={N}
fail() { echo "@@runkit $N fail $1 $2"; exit 10; }
warn() { echo "@@runkit $N warn $1 $2"; }
# owned by the script's euid (root) and not group/world-writable; follows symlinks
trusted() { [ -O "$1" ] && [ -z "$(find -L "$1" -prune \( -perm -020 -o -perm -002 \) -print)" ]; }
tdir() { [ -d "$1" ] && [ ! -L "$1" ] && trusted "$1"; }
waitsup() { i=0; while ! {SV} status "$1" >/dev/null 2>&1 </dev/null; do i=$((i+1)); [ "$i" -ge 15 ] && return 1; sleep 1; done; }
svrun() { out=$({SV} -w 7 "$2" "$3" </dev/null 2>&1); rc=$?; echo "$out"
  [ "$rc" -eq 0 ] && return 0
  case "$out" in timeout:*) warn "$1" timeout; return 0;; esac
  fail "$1" "$rc"; }
"#;

/// Seconds a direct or scripted `sv` call may wait (`sv -w`).
const SV_WAIT: &str = "7";

fn is_safe_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '+' | '-' | '/')
}

/// Text that may be written bare into a script: allowlist characters, no empty components, and
/// `..` only when `allow_dotdot` (a link target compared with `readlink`, never a path acted on).
fn safe_text(s: &str, allow_dotdot: bool) -> bool {
    let body = s.strip_prefix('/').unwrap_or(s);
    s.chars().all(is_safe_char)
        && body
            .split('/')
            .all(|c| !c.is_empty() && c != "." && (allow_dotdot || c != ".."))
}

/// An absolute path safe to write bare into a script.
fn script_path(p: &Path) -> Result<String, PlanError> {
    p.to_str()
        .filter(|s| s.starts_with('/') && safe_text(s, false))
        .map(str::to_owned)
        .ok_or_else(|| PlanError::BadPath(p.to_path_buf()))
}

/// 16 random bytes as 32 lowercase hex characters. `/dev/urandom`, with std's OS-seeded hasher as
/// a fallback if it cannot be read, so a plan never fails over this.
pub(crate) fn random_nonce() -> String {
    let mut b = [0u8; 16];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .is_ok();
    if !ok {
        use std::hash::{BuildHasher, Hasher, RandomState};
        for half in b.chunks_mut(8) {
            half.copy_from_slice(&RandomState::new().build_hasher().finish().to_be_bytes());
        }
    }
    b.iter().fold(String::with_capacity(32), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

pub(crate) fn preamble(nonce: &str, paths: &Paths) -> Result<String, PlanError> {
    debug_assert!(is_valid_nonce(nonce));
    let sv = script_path(&paths.sv_bin())?;
    Ok(PREAMBLE.replace("{N}", nonce).replace("{SV}", &sv))
}

/// `svc NAME` block: marker, first line of `sv status`, hex of `supervise/status`
/// ([`STATUS_BLOCK_LINES`] lines). `l=$(...)` guarantees exactly one status line.
fn status_block(name: &str, cp: &Path, paths: &Paths) -> Result<String, PlanError> {
    let cp = script_path(cp)?;
    let sv = script_path(&paths.sv_bin())?;
    debug_assert_eq!(STATUS_BLOCK_LINES, 2);
    Ok(format!(
        "echo \"@@runkit $N svc {name}\"\n\
         l=$({sv} status {cp} </dev/null 2>&1 | head -n1); echo \"$l\"\n\
         S={cp}/supervise/status\n\
         [ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \\n'; echo\n"
    ))
}

/// Incrementally renders the numbered steps of one batch script.
struct Sb<'a> {
    paths: &'a Paths,
    body: String,
    steps: Vec<String>,
    actions: Vec<Action>,
    /// Services the batch touched, for the appended status block.
    touched: Vec<(String, PathBuf)>,
}

impl<'a> Sb<'a> {
    fn new(paths: &'a Paths) -> Sb<'a> {
        Sb {
            paths,
            body: String::new(),
            steps: vec![],
            actions: vec![],
            touched: vec![],
        }
    }

    /// Starts step `k` and returns it. `desc` is built from validated names and fixed words.
    fn step(&mut self, desc: String) -> usize {
        debug_assert!(desc.chars().all(|c| is_safe_char(c)
            || c == ' '
            || c == '('
            || c == ')'
            || c == ','));
        self.steps.push(desc.clone());
        let k = self.steps.len();
        let _ = writeln!(self.body, "\necho \"@@runkit $N step {k} {desc}\"");
        k
    }

    fn tdirs<'p>(
        &mut self,
        k: usize,
        dirs: impl IntoIterator<Item = &'p Path>,
    ) -> Result<(), PlanError> {
        for d in dirs {
            let _ = writeln!(self.body, "tdir {} || fail {k} untrusted", script_path(d)?);
        }
        Ok(())
    }

    fn trusted_files(&mut self, k: usize, files: &[PathBuf]) -> Result<(), PlanError> {
        if files.is_empty() {
            return Ok(());
        }
        let list: Result<Vec<String>, _> = files.iter().map(|f| script_path(f)).collect();
        let _ = writeln!(
            self.body,
            "for f in {}; do trusted \"$f\" || fail {k} untrusted; done",
            list?.join(" ")
        );
        Ok(())
    }

    /// Checks every directory and file root will execute or source for service `s`
    /// (`exec_files`, plus the unit, `log/` and `control/` dirs).
    fn trust_service(
        &mut self,
        k: usize,
        s: &Service,
        dir: &Path,
        with_parent: bool,
    ) -> Result<(), PlanError> {
        let mut dirs: Vec<PathBuf> = vec![];
        if with_parent {
            dirs.extend(dir.parent().map(Path::to_path_buf));
        }
        dirs.push(dir.to_path_buf());
        if s.files.log {
            dirs.push(dir.join("log"));
        }
        if s.files.control {
            dirs.push(dir.join("control"));
        }
        self.tdirs(k, dirs.iter().map(PathBuf::as_path))?;
        self.trusted_files(k, &s.exec_files)
    }

    fn line(&mut self, l: String) {
        self.body.push_str(&l);
        self.body.push('\n');
    }

    fn svrun(&mut self, k: usize, cmd: &str, cp: &Path) -> Result<(), PlanError> {
        let cp = script_path(cp)?;
        self.line(format!("svrun {k} {cmd} {cp}"));
        Ok(())
    }

    fn finish(self, nonce: &str) -> Result<Script, PlanError> {
        let mut text = preamble(nonce, self.paths)?;
        text.push_str(&self.body);
        text.push_str("\necho \"@@runkit $N done\"\n");
        for (name, cp) in &self.touched {
            text.push_str(&status_block(name, cp, self.paths)?);
        }
        let complete = self.actions.len() == self.steps.len();
        Ok(Script {
            text,
            nonce: nonce.to_owned(),
            actions: if complete { self.actions } else { vec![] },
            steps: self.steps,
        })
    }
}

// ---- Planning --------------------------------------------------------------------------------

/// One requested operation per service after collapsing.
struct Item {
    id: ServiceId,
    op: Operation,
    /// Enable + Start: start after enabling if the unit is admin-down.
    start_after: bool,
}

fn collapse(req: &[(ServiceId, Operation)]) -> Result<Vec<Item>, PlanError> {
    let mut out: Vec<Item> = vec![];
    for (id, op) in req {
        let Some(i) = out.iter_mut().find(|i| i.id == *id) else {
            out.push(Item {
                id: id.clone(),
                op: op.clone(),
                start_after: false,
            });
            continue;
        };
        match (&i.op, op) {
            (a, b) if a == b => {}
            (Operation::Enable(_), Operation::Start) => i.start_after = true,
            (Operation::Start, Operation::Enable(t)) => {
                i.op = Operation::Enable(t.clone());
                i.start_after = true;
            }
            (Operation::Disable(_), Operation::Stop) => {}
            (Operation::Stop, Operation::Disable(t)) => i.op = Operation::Disable(t.clone()),
            (a, b) => {
                return Err(PlanError::Conflict(format!(
                    "{}: {a:?} with {b:?}",
                    display_safe(&id.name)
                )));
            }
        }
    }
    Ok(out)
}

fn is_default(rl: &str) -> bool {
    rl == "default"
}

/// Runlevels an enable/disable addresses.
fn target_runlevels(t: &Target, snap: &Snapshot) -> Result<Vec<String>, PlanError> {
    let active = || {
        snap.active_runlevel
            .clone()
            .ok_or_else(|| PlanError::NotAvailable("no active runlevel (runit is not init)".into()))
    };
    Ok(match t {
        Target::Default => vec!["default".into()],
        Target::Active => vec![active()?],
        Target::Both => {
            let mut v = vec!["default".to_owned()];
            if let Some(a) = &snap.active_runlevel
                && !is_default(a)
            {
                v.push(a.clone());
            }
            v
        }
        Target::Runlevel(r) => {
            if !validate_name(r) {
                return Err(PlanError::InvalidName(display_safe(r).into_owned()));
            }
            if !snap.runlevels.iter().any(|x| x == r) {
                return Err(PlanError::NotAvailable(format!(
                    "runlevel {}",
                    display_safe(r)
                )));
            }
            vec![r.clone()]
        }
    })
}

/// The link `s` has in runlevel `rl`. Other runlevels only record presence, so their target is
/// assumed to be the unit dir; the script's `readlink` check refuses it if that is wrong.
fn link_in(s: &Service, snap: &Snapshot, rl: &str) -> Link {
    if is_default(rl) {
        s.enabled.default_rl.clone()
    } else if snap.active_runlevel.as_deref() == Some(rl) {
        s.enabled.active.clone()
    } else if s.enabled.other.iter().any(|o| o == rl) {
        Link::Symlink {
            target: s.dir.clone().unwrap_or_default(),
            dangling: false,
        }
    } else {
        Link::Absent
    }
}

/// `/abs/path` of `p` relative to the root: what a link target says in the real filesystem.
fn rooted(paths: &Paths, p: &Path) -> Result<PathBuf, PlanError> {
    let rel = p
        .strip_prefix(&paths.root)
        .map_err(|_| PlanError::BadPath(p.to_path_buf()))?;
    Ok(Path::new("/").join(rel))
}

fn sv_word(op: &Operation) -> Option<&'static str> {
    Some(match op {
        Operation::Start => "start",
        Operation::Stop => "stop",
        Operation::Restart => "restart",
        Operation::Reload => "reload",
        Operation::Once => "once",
        Operation::Pause => "pause",
        Operation::Cont => "cont",
        _ => return None,
    })
}

fn helper_cmd(op: &Operation) -> Option<SvCmd> {
    Some(match op {
        Operation::Start => SvCmd::Start,
        Operation::Stop => SvCmd::Stop,
        Operation::Restart => SvCmd::Restart,
        Operation::Reload => SvCmd::Reload,
        Operation::Once => SvCmd::Once,
        Operation::Pause => SvCmd::Pause,
        Operation::Cont => SvCmd::Cont,
        Operation::Kill => SvCmd::Kill,
        _ => return None,
    })
}

pub(crate) fn needs_trust(op: &Operation) -> bool {
    matches!(
        op,
        Operation::Enable(_) | Operation::Start | Operation::Restart | Operation::Once
    )
}

fn needs_typed_confirm(op: &Operation) -> bool {
    matches!(
        op,
        Operation::Stop
            | Operation::Disable(_)
            | Operation::Kill
            | Operation::Pause
            | Operation::SetAdminDown(true)
    )
}

struct Build<'a> {
    paths: &'a Paths,
    sb: Sb<'a>,
    direct: Vec<(ServiceId, DirectStep)>,
    warnings: Vec<String>,
    sv_steps: usize,
    active: Option<String>,
}

impl Build<'_> {
    fn warn(&mut self, w: &str) {
        if !self.warnings.iter().any(|x| x == w) {
            self.warnings.push(w.to_owned());
        }
    }
}

fn plan_item(b: &mut Build<'_>, it: &Item, s: &Service, snap: &Snapshot) -> Result<(), PlanError> {
    let name = &it.id.name;
    let svdir = match &it.id.scope {
        Scope::User { svdir } => Some(svdir.clone()),
        Scope::System => None,
    };
    if needs_trust(&it.op) && svdir.is_none() && !s.untrusted.is_empty() {
        return Err(PlanError::Untrusted(s.untrusted.clone()));
    }
    let not_avail = || PlanError::NotAvailable(name.clone());
    match &it.op {
        Operation::Enable(t) => {
            let dir = s
                .dir
                .clone()
                .filter(|_| s.available)
                .ok_or_else(not_avail)?;
            match &svdir {
                Some(svdir) => {
                    if !matches!(s.enabled.user, Link::Absent) {
                        return Err(PlanError::AlreadyEnabled(name.clone()));
                    }
                    b.warn("Re-enabling before the old runsv exits does nothing: the second runsv dies on supervise/lock and the orphan keeps running.");
                    b.direct.push((
                        it.id.clone(),
                        DirectStep::Symlink {
                            target: dir,
                            link: svdir.join(name),
                        },
                    ));
                    if it.start_after && s.admin_down {
                        b.warn("The unit is admin-down: start it once runsvdir has picked it up (about 5 s).");
                    }
                }
                None => enable_system(b, it, s, snap, t, &dir)?,
            }
        }
        Operation::Disable(t) => {
            b.warn(
                "Disable stops the service; a TERM-ignoring service becomes an orphan (use Kill).",
            );
            match &svdir {
                Some(svdir) => match &s.enabled.user {
                    Link::Absent => return Err(PlanError::NotEnabled(name.clone())),
                    Link::Dir => return Err(PlanError::DirNotDisablable(name.clone())),
                    Link::Symlink { .. } => b.direct.push((
                        it.id.clone(),
                        DirectStep::Unlink {
                            link: svdir.join(name),
                        },
                    )),
                },
                None => disable_system(b, it, s, snap, t)?,
            }
        }
        Operation::SetAdminDown(on) => {
            let dir = s.dir.clone().ok_or_else(not_avail)?;
            if *on == s.admin_down {
                return Err(PlanError::Conflict(format!(
                    "{}: already {}",
                    display_safe(name),
                    if *on { "admin-down" } else { "not admin-down" }
                )));
            }
            b.warn("Creating `down` does not stop a running service; removing it does not start one. If the package ships `down` itself, removing it is reverted on upgrade.");
            if svdir.is_some() {
                b.direct
                    .push((it.id.clone(), DirectStep::DownFile { dir, present: *on }));
            } else {
                let down = script_path(&dir.join("down"))?;
                let k = b.sb.step(format!(
                    "admin-down {} {name}",
                    if *on { "on" } else { "off" }
                ));
                b.sb.tdirs(k, [dir.as_path()])?;
                if *on {
                    b.sb.line(format!(
                        "[ ! -e {down} ] && [ ! -L {down} ] || fail {k} exists"
                    ));
                    b.sb.line(format!("touch {down} </dev/null || fail {k} $?"));
                } else {
                    b.sb.line(format!(
                        "[ -f {down} ] && [ ! -L {down} ] || fail {k} notfile"
                    ));
                    b.sb.line(format!("rm -- {down} </dev/null || fail {k} $?"));
                }
                if dir == b.paths.etc_sv().join(name) {
                    b.sb.actions.push(Action::AdminDown {
                        name: name.clone(),
                        on: *on,
                    });
                }
                b.sb.touched
                    .push((name.clone(), s.control_path.clone().unwrap_or(dir)));
            }
        }
        Operation::Kill => {
            let cp = s.control_path.clone().ok_or_else(not_avail)?;
            b.warn("Kill leaves the service down (`sv down` runs first, because a bare `sv kill` makes runsv restart a want-up service); start it again to bring it back.");
            sv_steps(
                b,
                it,
                s,
                &cp,
                &["down", "kill"],
                svdir.as_ref(),
                format!("kill {name} (down, then kill)"),
            )?;
        }
        op => {
            let word = sv_word(op).expect("remaining operations map to an sv command");
            let cp = s.control_path.clone().ok_or_else(not_avail)?;
            sv_steps(
                b,
                it,
                s,
                &cp,
                &[word],
                svdir.as_ref(),
                format!("{word} {name}"),
            )?;
        }
    }
    Ok(())
}

/// Plans `sv` calls on `cp`: direct when the user can do it, otherwise one script step.
fn sv_steps(
    b: &mut Build<'_>,
    it: &Item,
    s: &Service,
    cp: &Path,
    words: &[&str],
    svdir: Option<&PathBuf>,
    desc: String,
) -> Result<(), PlanError> {
    // `sv` needs a `runsv`; only an enabled system service is sure to get one. An orphan or a
    // state that cannot be read may have one, so those go ahead.
    if svdir.is_none()
        && s.enabled.active == Link::Absent
        && s.run == RunState::Unsupervised
        && !s.supervisor_hint
    {
        let name = it.id.name.clone();
        let elsewhere = s.enabled.default_rl != Link::Absent || !s.enabled.other.is_empty();
        return Err(match &b.active {
            Some(a) if elsewhere => PlanError::NotInRunlevel {
                name,
                active: display_safe(a).into_owned(),
            },
            _ => PlanError::NotSupervised(name),
        });
    }
    b.sv_steps += words.len();
    if svdir.is_some() || !s.needs_root {
        for w in words {
            b.direct.push((
                it.id.clone(),
                DirectStep::Sv {
                    args: vec!["-w".into(), SV_WAIT.into(), (*w).into(), cp.into()],
                    svdir_env: svdir.cloned(),
                },
            ));
        }
        return Ok(());
    }
    let k = b.sb.step(desc);
    if needs_trust(&it.op) {
        let dir = s
            .dir
            .clone()
            .ok_or_else(|| PlanError::NotAvailable(it.id.name.clone()))?;
        b.sb.trust_service(k, s, &dir, false)?;
    }
    for w in words {
        b.sb.svrun(k, w, cp)?;
    }
    // The helper finds the service itself: through the active runlevel, else in /etc/sv.
    let name = &it.id.name;
    let reachable = *cp == b.paths.etc_sv().join(name)
        || b.active
            .as_ref()
            .is_some_and(|a| *cp == b.paths.runlevel_dir(a).join(name));
    if let (true, Some(cmd)) = (reachable, helper_cmd(&it.op)) {
        b.sb.actions.push(Action::Sv {
            name: name.clone(),
            cmd,
            wait: false,
        });
    }
    b.sb.touched.push((it.id.name.clone(), cp.to_path_buf()));
    Ok(())
}

fn enable_system(
    b: &mut Build<'_>,
    it: &Item,
    s: &Service,
    snap: &Snapshot,
    t: &Target,
    dir: &Path,
) -> Result<(), PlanError> {
    let name = &it.id.name;
    let rls = target_runlevels(t, snap)?;
    let todo: Vec<&String> = rls
        .iter()
        .filter(|rl| matches!(link_in(s, snap, rl), Link::Absent))
        .collect();
    if todo.is_empty() {
        return Err(PlanError::AlreadyEnabled(name.clone()));
    }
    let target = script_path(&rooted(b.paths, dir)?)?;
    if !todo.iter().any(|rl| is_default(rl)) {
        b.warn("An enable that skips the default runlevel does not survive a reboot into default.");
    }
    if !matches!(s.run, crate::model::RunState::Unsupervised) {
        b.warn("Re-enabling before the old runsv exits does nothing: the second runsv dies on supervise/lock and the orphan keeps running.");
    }
    for rl in &todo {
        let rl_dir = b.paths.runlevel_dir(rl);
        let link = script_path(&rl_dir.join(name))?;
        let k = b.sb.step(format!("enable {name} ({rl} runlevel)"));
        b.sb.tdirs(k, dir.parent())?;
        b.sb.tdirs(k, [rl_dir.as_path()])?;
        b.sb.trust_service(k, s, dir, false)?;
        b.sb.line(format!(
            "[ ! -e {link} ] && [ ! -L {link} ] || fail {k} exists"
        ));
        b.sb.line(format!("ln -s {target} {link} </dev/null || fail {k} $?"));
        if dir == b.paths.etc_sv().join(name) {
            b.sb.actions.push(Action::Enable {
                name: name.clone(),
                runlevel: (*rl).clone(),
            });
        }
    }
    let active_link = snap
        .active_runlevel
        .as_ref()
        .filter(|a| todo.contains(a))
        .map(|a| b.paths.runlevel_dir(a).join(name));
    if let Some(cp) = &active_link {
        b.sb.touched.push((name.clone(), cp.clone()));
    }
    if it.start_after && s.admin_down {
        match active_link {
            Some(cp) => {
                let k = b.sb.step(format!("start {name} (waits for supervisor)"));
                let cp_text = script_path(&cp)?;
                b.sb.line(format!("waitsup {cp_text} || fail {k} nosupervisor"));
                b.sb.svrun(k, "start", &cp)?;
                b.sb.actions.push(Action::Sv {
                    name: name.clone(),
                    cmd: SvCmd::Start,
                    wait: true,
                });
                b.sv_steps += 1;
            }
            None => b.warn("The unit is admin-down and was not enabled in the active runlevel: start was skipped."),
        }
    }
    Ok(())
}

fn disable_system(
    b: &mut Build<'_>,
    it: &Item,
    s: &Service,
    snap: &Snapshot,
    t: &Target,
) -> Result<(), PlanError> {
    let name = &it.id.name;
    let rls = target_runlevels(t, snap)?;
    let mut any = false;
    for rl in &rls {
        match link_in(s, snap, rl) {
            Link::Absent => {}
            Link::Dir => return Err(PlanError::DirNotDisablable(name.clone())),
            Link::Symlink { target, .. } => {
                any = true;
                let rl_dir = b.paths.runlevel_dir(rl);
                let link = script_path(&rl_dir.join(name))?;
                let expect = target
                    .to_str()
                    .filter(|t| safe_text(t, true))
                    .ok_or_else(|| PlanError::BadPath(target.clone()))?
                    .to_owned();
                let k = b.sb.step(format!("disable {name} ({rl} runlevel)"));
                b.sb.tdirs(k, [rl_dir.as_path()])?;
                b.sb.line(format!("[ -L {link} ] || fail {k} notlink"));
                b.sb.line(format!(
                    "[ \"$(readlink {link})\" = \"{expect}\" ] || fail {k} changed"
                ));
                b.sb.line(format!("rm -- {link} </dev/null || fail {k} $?"));
                b.sb.actions.push(Action::Disable {
                    name: name.clone(),
                    runlevel: rl.clone(),
                    target: expect,
                });
            }
        }
    }
    if any {
        Ok(())
    } else {
        Err(PlanError::NotEnabled(name.clone()))
    }
}

/// Pure: builds a [`Plan`] from the snapshot and `paths` only (rules: docs/ARCHITECTURE.md, "Planning").
pub fn plan(
    req: &[(ServiceId, Operation)],
    snap: &Snapshot,
    paths: &Paths,
) -> Result<Plan, PlanError> {
    plan_with(req, snap, paths, &random_nonce(), false)
}

/// [`plan`] with a caller-chosen nonce. `test_root` lets tests render scripts for a fixture root
/// (and skips the escalator check); production code always passes `false`.
pub(crate) fn plan_with(
    req: &[(ServiceId, Operation)],
    snap: &Snapshot,
    paths: &Paths,
    nonce: &str,
    test_root: bool,
) -> Result<Plan, PlanError> {
    for (id, _) in req {
        if !validate_name(&id.name) {
            return Err(PlanError::InvalidName(display_safe(&id.name).into_owned()));
        }
    }
    let items = collapse(req)?;
    let find = |id: &ServiceId| {
        snap.services
            .iter()
            .find(|s| s.id == *id)
            .ok_or_else(|| PlanError::NotAvailable(id.name.clone()))
    };
    if items.len() > 1 {
        for it in &items {
            if find(&it.id)?.protected {
                return Err(PlanError::ProtectedInBulk(it.id.name.clone()));
            }
        }
    }
    let nonce = if is_valid_nonce(nonce) {
        nonce.to_owned()
    } else {
        random_nonce()
    };
    let mut b = Build {
        paths,
        sb: Sb::new(paths),
        direct: vec![],
        warnings: vec![],
        sv_steps: 0,
        active: snap.active_runlevel.clone(),
    };
    let mut confirm = None;
    for it in &items {
        let s = find(&it.id)?;
        plan_item(&mut b, it, s, snap)?;
        if s.protected && needs_typed_confirm(&it.op) && confirm.is_none() {
            confirm = Some(it.id.name.clone());
        }
    }
    if b.sv_steps > 3 {
        b.warn("More than 3 sv steps: each may wait up to 7 s.");
    }
    let script = if b.sb.steps.is_empty() {
        None
    } else {
        if !test_root {
            if paths.root != Path::new("/") {
                return Err(PlanError::TestRoot);
            }
            if snap.escalator.is_none() {
                return Err(PlanError::NoEscalator);
            }
        }
        Some(b.sb.finish(&nonce)?)
    };
    Ok(Plan {
        request: req.to_vec(),
        direct: b.direct,
        script,
        warnings: b.warnings,
        needs_typed_confirm: confirm,
        generation: snap.generation,
        created_at: Instant::now(),
    })
}

/// Privileged status snapshot script (`U`): preamble plus `svc` blocks only. Covers every system
/// service enabled in the active runlevel with a usable name and path; others are skipped.
pub fn status_script(snap: &Snapshot, paths: &Paths, nonce: &str) -> Script {
    let nonce = if is_valid_nonce(nonce) {
        nonce.to_owned()
    } else {
        random_nonce()
    };
    let mut sb = Sb::new(paths);
    sb.step("status snapshot".to_owned());
    for s in &snap.services {
        if !matches!(s.id.scope, Scope::System)
            || !validate_name(&s.id.name)
            || matches!(s.enabled.active, Link::Absent)
        {
            continue;
        }
        if let Some(cp) = s.control_path.as_ref().filter(|c| script_path(c).is_ok()) {
            sb.touched.push((s.id.name.clone(), cp.clone()));
        }
    }
    match sb.finish(&nonce) {
        Ok(script) => script,
        // The only failure is an unusable `sv` path (root with unsafe characters): the script then
        // has nothing runnable, so it carries no commands at all.
        Err(_) => Script {
            text: String::new(),
            nonce,
            steps: vec![],
            actions: vec![],
        },
    }
}

/// Privileged log read: `[checks]; tail -n 500 -- <path>`, no markers (SECURITY.md §4.3).
pub fn log_read_script(path: &Path, paths: &Paths) -> Result<Script, PlanError> {
    let var_log = paths.var_log();
    let rel = path
        .strip_prefix(&var_log)
        .map_err(|_| PlanError::BadPath(path.to_path_buf()))?;
    if rel.as_os_str().is_empty() {
        return Err(PlanError::BadPath(path.to_path_buf()));
    }
    let file = script_path(path)?;
    // every directory from /var/log down to the file's parent
    let mut dirs = vec![script_path(&var_log)?];
    let mut cur = var_log;
    let comps: Vec<_> = rel.components().collect();
    for c in &comps[..comps.len() - 1] {
        cur.push(c);
        dirs.push(script_path(&cur)?);
    }
    let nonce = random_nonce();
    let mut text = preamble(&nonce, paths)?;
    for d in dirs {
        let _ = writeln!(text, "tdir {d} || exit 11");
    }
    let _ = writeln!(text, "[ -f {file} ] && [ ! -L {file} ] || exit 12");
    let _ = writeln!(text, "tail -n 500 -- {file} </dev/null");
    Ok(Script {
        text,
        nonce,
        steps: vec!["read log".to_owned()],
        actions: vec![],
    })
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use super::*;

    #[test]
    fn untrusted_plan_error_is_readable() {
        let e = PlanError::Untrusted(vec!["/tmp/a".into(), "/tmp/b".into(), "/tmp/c".into()]);
        assert_eq!(
            plan_error_text(&e),
            "untrusted file or directory: /tmp/a +2 more"
        );
        let e = PlanError::Untrusted(vec!["/tmp/a".into()]);
        assert_eq!(plan_error_text(&e), "untrusted file or directory: /tmp/a");
    }
    use crate::model::{Enabled, Files, Marker, RunState, Unknown, parse_marker};
    use crate::testkit::FixtureRoot;
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};
    use std::time::SystemTime;

    const NONCE: &str = "3f9c0a1e5b7d2c4a8e6f1b0d9c3a7e52";

    fn sys_id(name: &str) -> ServiceId {
        ServiceId {
            scope: Scope::System,
            name: name.into(),
        }
    }

    fn svc(paths: &Paths, name: &str) -> Service {
        let dir = paths.etc_sv().join(name);
        Service {
            id: sys_id(name),
            dir: Some(dir.clone()),
            control_path: Some(dir.clone()),
            available: true,
            enabled: Enabled {
                default_rl: Link::Absent,
                active: Link::Absent,
                user: Link::Absent,
                other: vec![],
            },
            admin_down: false,
            files: Files::default(),
            exec_files: vec![dir.join("run")],
            untrusted: vec![],
            run: RunState::Unsupervised,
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

    /// Enabled in `default` (also the active runlevel), link `/etc/sv/NAME`.
    fn enabled(paths: &Paths, name: &str) -> Service {
        let mut s = svc(paths, name);
        let l = Link::Symlink {
            target: format!("/etc/sv/{name}").into(),
            dangling: false,
        };
        s.enabled.default_rl = l.clone();
        s.enabled.active = l;
        s.control_path = Some(paths.default_runlevel_dir().join(name));
        s
    }

    fn snap(services: Vec<Service>) -> Snapshot {
        Snapshot {
            services,
            active_runlevel: Some("default".into()),
            runlevels: vec!["default".into(), "single".into()],
            user_svdirs: vec![],
            escalator: Some(crate::exec::Escalator {
                kind: crate::exec::EscKind::Sudo,
                path: "/usr/bin/sudo".into(),
            }),
            generation: 7,
            taken_at: SystemTime::now(),
            procs_hidden: false,
        }
    }

    #[test]
    fn sv_actions_on_an_unsupervised_service_that_is_not_enabled_are_refused() {
        let fx = FixtureRoot::new();
        let paths = fx.paths();
        let go = |s: Service, ops: &[Operation]| {
            let req: Vec<_> = ops.iter().map(|o| (s.id.clone(), o.clone())).collect();
            plan_with(&req, &snap(vec![s]), &paths, NONCE, true)
        };
        use Operation::*;
        let docker = svc(&paths, "docker");
        for op in [Start, Stop, Restart, Reload, Once, Pause, Cont, Kill] {
            let e = go(docker.clone(), std::slice::from_ref(&op)).unwrap_err();
            assert_eq!(e, PlanError::NotSupervised("docker".into()), "{op:?}");
        }
        assert!(
            plan_error_text(&PlanError::NotSupervised("docker".into()))
                .starts_with("docker is not enabled: enable it (e), then runit supervises it")
        );
        // enabling is how to get there, alone or together with the start
        let enable = Enable(Target::Default);
        assert!(go(docker.clone(), std::slice::from_ref(&enable)).is_ok());
        assert!(go(docker.clone(), &[enable, Start]).is_ok());
        // supervised without being enabled, or possibly so
        for run in [
            RunState::Down {
                since: SystemTime::now(),
                want_up: false,
            },
            RunState::Unknown(Unknown::NoPermission),
        ] {
            let mut s = docker.clone();
            s.run = run;
            assert!(go(s, &[Start]).is_ok());
        }
        let mut orphan = docker.clone();
        orphan.supervisor_hint = true;
        assert!(go(orphan, &[Start]).is_ok());
        // enabled, runsvdir has not picked it up yet
        assert!(go(enabled(&paths, "docker"), &[Start]).is_ok());
        let mut mine = docker.clone();
        mine.id.scope = Scope::User {
            svdir: "/home/u/service".into(),
        };
        mine.needs_root = false;
        assert!(go(mine, &[Start]).is_ok());
    }

    #[test]
    fn a_service_of_another_runlevel_is_not_called_not_enabled() {
        let fx = FixtureRoot::new();
        let paths = fx.paths();
        let mut s = enabled(&paths, "docker");
        s.enabled.active = Link::Absent;
        let mut sn = snap(vec![s.clone()]);
        sn.active_runlevel = Some("single".into());
        let e = plan_with(
            &[(s.id.clone(), Operation::Start)],
            &sn,
            &paths,
            NONCE,
            true,
        )
        .unwrap_err();
        let text = plan_error_text(&e);
        assert!(
            text.starts_with("docker is not in the active runlevel (single)"),
            "{text}"
        );
        assert!(!text.contains("enable it"), "{text}");
    }

    #[test]
    fn helper_actions_match_the_script_steps_or_are_absent() {
        let fx = FixtureRoot::new();
        let paths = fx.paths();
        let actions = |s: Service, op: Operation| {
            let p = plan_with(&[(sys_id("foo"), op)], &snap(vec![s]), &paths, NONCE, true).unwrap();
            let script = p.script.unwrap();
            assert!(script.actions.is_empty() || script.actions.len() == script.steps.len());
            script.actions
        };
        let mut s = svc(&paths, "foo");
        s.needs_root = true;
        // supervised although not enabled
        s.supervisor_hint = true;
        let enable = Operation::Enable(Target::Default);
        assert_eq!(
            actions(s.clone(), enable.clone()),
            [Action::Enable {
                name: "foo".into(),
                runlevel: "default".into()
            }]
        );
        assert_eq!(
            actions(s.clone(), Operation::Kill),
            [Action::Sv {
                name: "foo".into(),
                cmd: SvCmd::Kill,
                wait: false
            }]
        );
        assert_eq!(
            actions(s.clone(), Operation::SetAdminDown(true)),
            [Action::AdminDown {
                name: "foo".into(),
                on: true
            }]
        );
        // A unit outside /etc/sv is beyond the helper: no half-expressed request.
        let other = paths.at("/opt/sv/foo");
        s.dir = Some(other.clone());
        s.control_path = Some(other);
        for op in [enable, Operation::Kill, Operation::SetAdminDown(true)] {
            assert!(actions(s.clone(), op).is_empty());
        }
    }

    /// `Paths` with root `/` for pure rendering (never used for I/O).
    fn root_paths() -> Paths {
        Paths {
            root: "/".into(),
            home: "/home/u".into(),
            trusted_uid: 0,
            config_dir: "/home/u/.config/runkit".into(),
            state_dir: "/home/u/.local/state/runkit".into(),
        }
    }

    fn p(name: &str, op: Operation) -> (ServiceId, Operation) {
        (sys_id(name), op)
    }

    fn run(req: &[(ServiceId, Operation)], s: &Snapshot, paths: &Paths) -> Result<Plan, PlanError> {
        plan_with(req, s, paths, NONCE, true)
    }

    fn script_of(plan: Plan) -> Script {
        plan.script.expect("plan has a script")
    }

    // ---- validation --------------------------------------------------------------------------

    #[test]
    fn malicious_names_rejected_before_any_script_exists() {
        let paths = root_paths();
        let s = snap(vec![svc(&paths, "ok")]);
        for bad in [
            "a;rm -rf /",
            "a b",
            "$(id)",
            "`id`",
            "a\nb",
            "a\"b",
            "a'b",
            "../x",
            "a/b",
            ".hidden",
            "-rf",
            "",
            "a|b",
            "a&b",
            "a\u{1b}[31m",
            "a\0b",
            "é",
        ] {
            for op in [
                Operation::Start,
                Operation::Enable(Target::Default),
                Operation::Disable(Target::Both),
                Operation::SetAdminDown(true),
                Operation::Kill,
            ] {
                let r = plan_with(&[p(bad, op)], &s, &paths, NONCE, true);
                assert!(
                    matches!(r, Err(PlanError::InvalidName(_))),
                    "{bad:?} -> {r:?}"
                );
            }
        }
        // the public entry point too, and the error text is safe to print
        let e = plan(&[p("a\u{1b}[31m", Operation::Start)], &s, &paths).unwrap_err();
        assert!(!e.to_string().contains('\u{1b}'));
        // one bad name poisons the whole request
        let r = run(
            &[p("ok", Operation::Start), p("x;y", Operation::Start)],
            &s,
            &paths,
        );
        assert!(matches!(r, Err(PlanError::InvalidName(_))));
    }

    #[test]
    fn malicious_paths_and_runlevels_rejected() {
        let paths = root_paths();
        let mut s = snap(vec![svc(&paths, "ok")]);
        // runlevel names go into a path
        for rl in ["x;y", "a b", "../etc", "$HOME", ".x"] {
            s.runlevels.push(rl.into());
            let r = run(
                &[p("ok", Operation::Enable(Target::Runlevel(rl.into())))],
                &s,
                &paths,
            );
            assert!(
                matches!(r, Err(PlanError::InvalidName(_))),
                "{rl:?} -> {r:?}"
            );
        }
        // control path with a space, quote or `..`
        for cp in [
            "/etc/sv/a b",
            "/etc/sv/a;b",
            "/etc/sv/../x",
            "/etc/sv/a\nb",
            "relative/x",
            "/etc/sv/$x",
        ] {
            let mut sv = enabled(&paths, "ok");
            sv.control_path = Some(cp.into());
            let r = run(&[p("ok", Operation::Restart)], &snap(vec![sv]), &paths);
            assert!(matches!(r, Err(PlanError::BadPath(_))), "{cp:?} -> {r:?}");
        }
        // a link target that would break out of the comparison
        let mut sv = enabled(&paths, "ok");
        sv.enabled.default_rl = Link::Symlink {
            target: "/etc/sv/a\"; rm -rf / #".into(),
            dangling: false,
        };
        let r = run(
            &[p("ok", Operation::Disable(Target::Default))],
            &snap(vec![sv]),
            &paths,
        );
        assert!(matches!(r, Err(PlanError::BadPath(_))), "{r:?}");
        // unsafe exec file path
        let mut sv = enabled(&paths, "ok");
        sv.exec_files = vec!["/etc/sv/ok/run $(id)".into()];
        let r = run(&[p("ok", Operation::Restart)], &snap(vec![sv]), &paths);
        assert!(matches!(r, Err(PlanError::BadPath(_))), "{r:?}");
        // a root that cannot be written bare
        let weird = Paths {
            root: "/tmp/a b".into(),
            ..root_paths()
        };
        let r = run(
            &[p("ok", Operation::Restart)],
            &snap(vec![enabled(&weird, "ok")]),
            &weird,
        );
        assert!(matches!(r, Err(PlanError::BadPath(_))), "{r:?}");
    }

    #[test]
    fn log_read_path_rules() {
        let paths = root_paths();
        assert!(log_read_script(Path::new("/var/log/foo/current"), &paths).is_ok());
        for bad in [
            "/etc/shadow",
            "/var/log",
            "/var/log/../etc/shadow",
            "/var/log/a b/current",
            "/var/log/a;b",
            "/var/logx/current",
            "/var/log/$x",
            "var/log/x",
        ] {
            let r = log_read_script(Path::new(bad), &paths);
            assert!(matches!(r, Err(PlanError::BadPath(_))), "{bad:?} -> {r:?}");
        }
    }

    // ---- planning rules ----------------------------------------------------------------------

    #[test]
    fn impossible_ops_are_rejected() {
        let paths = root_paths();
        let mut unavailable = svc(&paths, "off");
        unavailable.available = false;
        let mut nodir = svc(&paths, "nodir");
        nodir.dir = None;
        nodir.control_path = None;
        let mut isdir = enabled(&paths, "isdir");
        isdir.enabled.default_rl = Link::Dir;
        let s = snap(vec![
            svc(&paths, "plain"),
            enabled(&paths, "on"),
            unavailable,
            nodir,
            isdir,
        ]);
        let err = |name: &str, op| run(&[p(name, op)], &s, &paths).unwrap_err();
        let en = || Operation::Enable(Target::Default);
        assert_eq!(
            err("missing", Operation::Start),
            PlanError::NotAvailable("missing".into())
        );
        assert_eq!(err("off", en()), PlanError::NotAvailable("off".into()));
        assert_eq!(err("nodir", en()), PlanError::NotAvailable("nodir".into()));
        assert_eq!(
            err("nodir", Operation::Start),
            PlanError::NotAvailable("nodir".into())
        );
        assert_eq!(err("on", en()), PlanError::AlreadyEnabled("on".into()));
        assert_eq!(
            err("plain", Operation::Disable(Target::Default)),
            PlanError::NotEnabled("plain".into())
        );
        assert_eq!(
            err("isdir", Operation::Disable(Target::Default)),
            PlanError::DirNotDisablable("isdir".into())
        );
        assert_eq!(
            err("plain", Operation::Enable(Target::Runlevel("nope".into()))),
            PlanError::NotAvailable("runlevel nope".into())
        );
        assert!(matches!(
            err("plain", Operation::SetAdminDown(false)),
            PlanError::Conflict(_)
        ));
        assert!(run(&[p("plain", Operation::SetAdminDown(true))], &s, &paths).is_ok());
    }

    #[test]
    fn untrusted_blocks_enable_start_restart_once_only() {
        let paths = root_paths();
        let bad = vec![PathBuf::from("/etc/sv/x/run")];
        let mut sv = enabled(&paths, "x");
        sv.untrusted = bad.clone();
        let s = snap(vec![sv]);
        for op in [Operation::Start, Operation::Restart, Operation::Once] {
            assert_eq!(
                run(&[p("x", op)], &s, &paths).unwrap_err(),
                PlanError::Untrusted(bad.clone())
            );
        }
        let mut plain = svc(&paths, "y");
        plain.untrusted = bad.clone();
        let s2 = snap(vec![plain]);
        assert_eq!(
            run(&[p("y", Operation::Enable(Target::Default))], &s2, &paths).unwrap_err(),
            PlanError::Untrusted(bad)
        );
        for op in [
            Operation::Stop,
            Operation::Reload,
            Operation::Pause,
            Operation::Cont,
            Operation::Kill,
        ] {
            assert!(run(&[p("x", op)], &s, &paths).is_ok());
        }
        assert!(run(&[p("x", Operation::Disable(Target::Default))], &s, &paths).is_ok());
    }

    #[test]
    fn collapse_rules() {
        let paths = root_paths();
        let s = snap(vec![svc(&paths, "a"), enabled(&paths, "b")]);
        let en = Operation::Enable(Target::Default);
        let dis = Operation::Disable(Target::Default);
        // Enable + Start (either order) -> one enable step; no sv call without admin-down
        for req in [
            vec![p("a", en.clone()), p("a", Operation::Start)],
            vec![p("a", Operation::Start), p("a", en.clone())],
        ] {
            let sc = script_of(run(&req, &s, &paths).unwrap());
            assert_eq!(sc.steps, vec!["enable a (default runlevel)"]);
            assert!(!sc.text.contains("svrun 1 start"));
        }
        // Disable + Stop -> one disable step, no sv call
        let sc =
            script_of(run(&[p("b", dis.clone()), p("b", Operation::Stop)], &s, &paths).unwrap());
        assert_eq!(sc.steps, vec!["disable b (default runlevel)"]);
        assert!(!sc.text.contains("svrun 1"));
        let sc =
            script_of(run(&[p("b", Operation::Stop), p("b", dis.clone())], &s, &paths).unwrap());
        assert_eq!(sc.steps, vec!["disable b (default runlevel)"]);
        // identical duplicates are one op
        let pl = run(
            &[p("b", Operation::Restart), p("b", Operation::Restart)],
            &s,
            &paths,
        )
        .unwrap();
        assert_eq!(script_of(pl).steps.len(), 1);
        // conflicts
        for req in [
            vec![p("b", dis.clone()), p("b", Operation::Start)],
            vec![p("a", en.clone()), p("a", Operation::Stop)],
            vec![p("b", Operation::Start), p("b", Operation::Stop)],
            vec![
                p("a", en.clone()),
                p("a", Operation::Enable(Target::Active)),
            ],
            vec![
                p("a", en.clone()),
                p("a", Operation::Start),
                p("a", Operation::Stop),
            ],
        ] {
            let r = run(&req, &s, &paths);
            assert!(matches!(r, Err(PlanError::Conflict(_))), "{req:?} -> {r:?}");
        }
    }

    #[test]
    fn enable_start_on_admin_down_waits_for_supervisor() {
        let paths = root_paths();
        let mut a = svc(&paths, "a");
        a.admin_down = true;
        let s = snap(vec![a]);
        let req = [
            p("a", Operation::Enable(Target::Default)),
            p("a", Operation::Start),
        ];
        let sc = script_of(run(&req, &s, &paths).unwrap());
        assert_eq!(
            sc.steps,
            vec![
                "enable a (default runlevel)",
                "start a (waits for supervisor)"
            ]
        );
        let link = "/etc/runit/runsvdir/default/a";
        let w = sc
            .text
            .find(&format!("waitsup {link} || fail 2 nosupervisor"))
            .unwrap();
        let r = sc.text.find(&format!("svrun 2 start {link}")).unwrap();
        assert!(sc.text.find("ln -s").unwrap() < w && w < r);
        // enabled only in a non-active runlevel: start is skipped with a warning
        let req = [
            p("a", Operation::Enable(Target::Runlevel("single".into()))),
            p("a", Operation::Start),
        ];
        let pl = run(&req, &s, &paths).unwrap();
        assert_eq!(pl.script.as_ref().unwrap().steps.len(), 1);
        assert!(pl.warnings.iter().any(|w| w.contains("start was skipped")));
    }

    #[test]
    fn kill_is_down_then_kill() {
        let paths = root_paths();
        let s = snap(vec![enabled(&paths, "k")]);
        let pl = run(&[p("k", Operation::Kill)], &s, &paths).unwrap();
        assert!(
            pl.warnings
                .iter()
                .any(|w| w.contains("Kill leaves the service down"))
        );
        let sc = script_of(pl);
        assert_eq!(sc.steps, vec!["kill k (down, then kill)"]);
        let cp = "/etc/runit/runsvdir/default/k";
        let d = sc.text.find(&format!("svrun 1 down {cp}\n")).unwrap();
        let k = sc.text.find(&format!("svrun 1 kill {cp}\n")).unwrap();
        assert!(d < k);
        // direct form: two sv steps in the same order
        let mut open = enabled(&paths, "k");
        open.needs_root = false;
        let pl = run(&[p("k", Operation::Kill)], &snap(vec![open]), &paths).unwrap();
        assert!(pl.script.is_none());
        let words: Vec<String> = pl
            .direct
            .iter()
            .map(|(_, d)| match d {
                DirectStep::Sv { args, .. } => args[2].to_string_lossy().into_owned(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(words, ["down", "kill"]);
    }

    #[test]
    fn direct_versus_script() {
        let paths = root_paths();
        let mut open = enabled(&paths, "open");
        open.needs_root = false;
        let s = snap(vec![open, enabled(&paths, "closed")]);
        let pl = run(&[p("open", Operation::Restart)], &s, &paths).unwrap();
        assert!(pl.script.is_none());
        assert_eq!(
            pl.direct[0].1,
            DirectStep::Sv {
                args: vec![
                    "-w".into(),
                    "7".into(),
                    "restart".into(),
                    "/etc/runit/runsvdir/default/open".into()
                ],
                svdir_env: None,
            }
        );
        // mixed request: one direct step, one script
        let pl = run(
            &[p("open", Operation::Stop), p("closed", Operation::Stop)],
            &s,
            &paths,
        )
        .unwrap();
        assert_eq!(pl.direct.len(), 1);
        assert_eq!(script_of(pl).steps, vec!["stop closed"]);
        // admin-down in system scope always needs root
        let pl = run(&[p("open", Operation::SetAdminDown(true))], &s, &paths).unwrap();
        assert!(pl.script.is_some() && pl.direct.is_empty());
        assert_eq!(pl.generation, 7);
    }

    #[test]
    fn user_scope_is_direct_and_never_scripted() {
        let paths = root_paths();
        let svdir = PathBuf::from("/home/u/.config/service");
        let id = ServiceId {
            scope: Scope::User {
                svdir: svdir.clone(),
            },
            name: "me".into(),
        };
        let mut s = svc(&paths, "me");
        s.id = id.clone();
        s.dir = Some("/home/u/.config/sv/me".into());
        s.control_path = Some(svdir.join("me"));
        s.needs_root = false;
        let mut on = s.clone();
        on.enabled.user = Link::Symlink {
            target: "/home/u/.config/sv/me".into(),
            dangling: false,
        };
        // no escalator and root `/`: nothing is escalated, so nothing is refused
        let mut sn = snap(vec![s]);
        sn.escalator = None;
        let pl = plan(
            &[(id.clone(), Operation::Enable(Target::Both))],
            &sn,
            &paths,
        )
        .unwrap();
        assert!(pl.script.is_none());
        assert_eq!(
            pl.direct[0].1,
            DirectStep::Symlink {
                target: "/home/u/.config/sv/me".into(),
                link: svdir.join("me")
            }
        );
        let mut sn2 = snap(vec![on]);
        sn2.escalator = None;
        let pl = plan(
            &[(id.clone(), Operation::Disable(Target::Default))],
            &sn2,
            &paths,
        )
        .unwrap();
        assert_eq!(
            pl.direct[0].1,
            DirectStep::Unlink {
                link: svdir.join("me")
            }
        );
        let pl = plan(&[(id.clone(), Operation::Restart)], &sn2, &paths).unwrap();
        assert_eq!(
            pl.direct[0].1,
            DirectStep::Sv {
                args: vec![
                    "-w".into(),
                    "7".into(),
                    "restart".into(),
                    svdir.join("me").into()
                ],
                svdir_env: Some(svdir.clone()),
            }
        );
        let pl = plan(&[(id.clone(), Operation::SetAdminDown(true))], &sn2, &paths).unwrap();
        assert_eq!(
            pl.direct[0].1,
            DirectStep::DownFile {
                dir: "/home/u/.config/sv/me".into(),
                present: true
            }
        );
        assert_eq!(
            plan(&[(id, Operation::Enable(Target::Default))], &sn2, &paths).unwrap_err(),
            PlanError::AlreadyEnabled("me".into())
        );
    }

    #[test]
    fn targets_both_default_and_other_runlevels() {
        let paths = root_paths();
        let s = snap(vec![svc(&paths, "a")]);
        // active == default: Both is one link
        let sc = script_of(run(&[p("a", Operation::Enable(Target::Both))], &s, &paths).unwrap());
        assert_eq!(sc.steps, vec!["enable a (default runlevel)"]);
        // active != default: Both is two
        let mut s2 = snap(vec![svc(&paths, "a")]);
        s2.active_runlevel = Some("single".into());
        let sc = script_of(run(&[p("a", Operation::Enable(Target::Both))], &s2, &paths).unwrap());
        assert_eq!(
            sc.steps,
            vec!["enable a (default runlevel)", "enable a (single runlevel)"]
        );
        // already in one of the two: only the missing one is added
        let mut on = svc(&paths, "a");
        on.enabled.default_rl = Link::Symlink {
            target: "/etc/sv/a".into(),
            dangling: false,
        };
        let mut s3 = snap(vec![on]);
        s3.active_runlevel = Some("single".into());
        let sc = script_of(run(&[p("a", Operation::Enable(Target::Both))], &s3, &paths).unwrap());
        assert_eq!(sc.steps, vec!["enable a (single runlevel)"]);
        // no active runlevel: Active is unavailable
        let mut s4 = snap(vec![svc(&paths, "a")]);
        s4.active_runlevel = None;
        let r = run(&[p("a", Operation::Enable(Target::Active))], &s4, &paths);
        assert!(matches!(r, Err(PlanError::NotAvailable(_))));
        // other runlevel disable: link presence only, target assumed to be the unit dir
        let mut other = svc(&paths, "a");
        other.enabled.other = vec!["single".into()];
        let req = [p(
            "a",
            Operation::Disable(Target::Runlevel("single".into())),
        )];
        let sc = script_of(run(&req, &snap(vec![other]), &paths).unwrap());
        assert!(
            sc.text
                .contains("readlink /etc/runit/runsvdir/single/a)\" = \"/etc/sv/a\"")
        );
    }

    #[test]
    fn protected_rules() {
        let paths = root_paths();
        let mut dbus = enabled(&paths, "dbus");
        dbus.protected = true;
        let s = snap(vec![dbus, enabled(&paths, "other")]);
        let r = run(
            &[p("dbus", Operation::Stop), p("other", Operation::Stop)],
            &s,
            &paths,
        );
        assert_eq!(r.unwrap_err(), PlanError::ProtectedInBulk("dbus".into()));
        let r = run(
            &[p("other", Operation::Start), p("dbus", Operation::Start)],
            &s,
            &paths,
        );
        assert_eq!(r.unwrap_err(), PlanError::ProtectedInBulk("dbus".into()));
        for op in [
            Operation::Stop,
            Operation::Kill,
            Operation::Pause,
            Operation::Disable(Target::Default),
            Operation::SetAdminDown(true),
        ] {
            let pl = run(&[p("dbus", op.clone())], &s, &paths).unwrap();
            assert_eq!(pl.needs_typed_confirm.as_deref(), Some("dbus"), "{op:?}");
        }
        for op in [
            Operation::Start,
            Operation::Restart,
            Operation::Cont,
            Operation::Reload,
        ] {
            assert_eq!(
                run(&[p("dbus", op)], &s, &paths)
                    .unwrap()
                    .needs_typed_confirm,
                None
            );
        }
        // Disable + Stop on one protected id is still one request
        let req = [
            p("dbus", Operation::Disable(Target::Default)),
            p("dbus", Operation::Stop),
        ];
        assert_eq!(
            run(&req, &s, &paths)
                .unwrap()
                .needs_typed_confirm
                .as_deref(),
            Some("dbus")
        );
        assert_eq!(
            run(&[p("other", Operation::Stop)], &s, &paths)
                .unwrap()
                .needs_typed_confirm,
            None
        );
    }

    #[test]
    fn escalation_guards() {
        let fx = FixtureRoot::new();
        let tp = fx.paths();
        let s = snap(vec![enabled(&tp, "a")]);
        // --root != / : a step that needs root is refused outright
        assert_eq!(
            plan(&[p("a", Operation::Restart)], &s, &tp).unwrap_err(),
            PlanError::TestRoot
        );
        // ... but a pure-direct plan is fine
        let mut open = enabled(&tp, "a");
        open.needs_root = false;
        assert!(plan(&[p("a", Operation::Restart)], &snap(vec![open]), &tp).is_ok());
        // root / without an escalator
        let paths = root_paths();
        let mut s = snap(vec![enabled(&paths, "a")]);
        s.escalator = None;
        assert_eq!(
            plan(&[p("a", Operation::Restart)], &s, &paths).unwrap_err(),
            PlanError::NoEscalator
        );
        s.escalator = Some(crate::exec::Escalator {
            kind: crate::exec::EscKind::Doas,
            path: "/usr/bin/doas".into(),
        });
        let sc = plan(&[p("a", Operation::Restart)], &s, &paths)
            .unwrap()
            .script
            .unwrap();
        assert!(crate::model::is_valid_nonce(&sc.nonce) && sc.text.contains(&sc.nonce));
        // every plan gets its own nonce
        let again = plan(&[p("a", Operation::Restart)], &s, &paths)
            .unwrap()
            .script
            .unwrap();
        assert_ne!(sc.nonce, again.nonce);
    }

    #[test]
    fn warnings_cover_the_documented_cases() {
        let paths = root_paths();
        let mut busy = svc(&paths, "busy");
        busy.run = RunState::Unknown(Unknown::NoPermission);
        let s = snap(vec![
            busy,
            enabled(&paths, "b"),
            enabled(&paths, "c"),
            enabled(&paths, "d"),
            enabled(&paths, "e"),
        ]);
        let w = |req: &[(ServiceId, Operation)]| run(req, &s, &paths).unwrap().warnings.join("\n");
        assert!(w(&[p("b", Operation::Disable(Target::Default))]).contains("TERM-ignoring"));
        let single = Operation::Enable(Target::Runlevel("single".into()));
        assert!(w(&[p("busy", single)]).contains("does not survive a reboot"));
        let def = w(&[p("busy", Operation::Enable(Target::Default))]);
        assert!(!def.contains("does not survive") && def.contains("supervise/lock"));
        let down = w(&[p("b", Operation::SetAdminDown(true))]);
        assert!(
            down.contains("does not stop a running service")
                && down.contains("reverted on upgrade")
        );
        assert!(!w(&[p("b", Operation::Start)]).contains("More than 3"));
        let many: Vec<_> = ["b", "c", "d", "e"]
            .iter()
            .map(|n| p(n, Operation::Restart))
            .collect();
        assert!(w(&many).contains("More than 3 sv steps"));
    }

    // ---- rendering ---------------------------------------------------------------------------

    /// `sh -n` (syntax only) and, if installed, shellcheck.
    fn check_syntax(text: &str) {
        let mut c = Command::new("/bin/sh")
            .arg("-n")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "sh -n: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // SC2217: `</dev/null` is deliberate (the script arrives on stdin); SC2043: single-item
        // generated `for` loops; SC3067: `test -O` is verified in Void's dash and busybox sh.
        if let Ok(mut sc) = Command::new("shellcheck")
            .args(["-s", "sh", "-e", "SC2217,SC2043,SC3067", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
        {
            sc.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
            let out = sc.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "shellcheck:\n{}",
                String::from_utf8_lossy(&out.stdout)
            );
        }
    }

    fn batch_snapshot() -> (Paths, Snapshot) {
        let paths = root_paths();
        let mut foo_svc = svc(&paths, "foo");
        foo_svc.files = Files {
            log: true,
            check: true,
            ..Files::default()
        };
        foo_svc.exec_files = ["run", "check", "log/run"]
            .iter()
            .map(|f| paths.etc_sv().join("foo").join(f))
            .collect();
        let bar = enabled(&paths, "bar");
        let mut baz_svc = enabled(&paths, "baz");
        baz_svc.exec_files.push(paths.etc_sv().join("baz/check"));
        let qux = svc(&paths, "qux");
        (paths, snap(vec![foo_svc, bar, baz_svc, qux]))
    }

    fn batch_request() -> [(ServiceId, Operation); 4] {
        [
            p("foo", Operation::Enable(Target::Default)),
            p("bar", Operation::Disable(Target::Default)),
            p("baz", Operation::Restart),
            p("qux", Operation::SetAdminDown(true)),
        ]
    }

    #[test]
    fn batch_script_snapshot_root_slash() {
        let (paths, s) = batch_snapshot();
        let sc = script_of(run(&batch_request(), &s, &paths).unwrap());
        check_syntax(&sc.text);
        insta::assert_snapshot!(sc.text, @r#"
        #!/bin/sh
        set -u
        PATH=/usr/bin:/bin
        umask 022
        cd / || exit 9
        N=3f9c0a1e5b7d2c4a8e6f1b0d9c3a7e52
        fail() { echo "@@runkit $N fail $1 $2"; exit 10; }
        warn() { echo "@@runkit $N warn $1 $2"; }
        # owned by the script's euid (root) and not group/world-writable; follows symlinks
        trusted() { [ -O "$1" ] && [ -z "$(find -L "$1" -prune \( -perm -020 -o -perm -002 \) -print)" ]; }
        tdir() { [ -d "$1" ] && [ ! -L "$1" ] && trusted "$1"; }
        waitsup() { i=0; while ! /usr/bin/sv status "$1" >/dev/null 2>&1 </dev/null; do i=$((i+1)); [ "$i" -ge 15 ] && return 1; sleep 1; done; }
        svrun() { out=$(/usr/bin/sv -w 7 "$2" "$3" </dev/null 2>&1); rc=$?; echo "$out"
          [ "$rc" -eq 0 ] && return 0
          case "$out" in timeout:*) warn "$1" timeout; return 0;; esac
          fail "$1" "$rc"; }

        echo "@@runkit $N step 1 enable foo (default runlevel)"
        tdir /etc/sv || fail 1 untrusted
        tdir /etc/runit/runsvdir/default || fail 1 untrusted
        tdir /etc/sv/foo || fail 1 untrusted
        tdir /etc/sv/foo/log || fail 1 untrusted
        for f in /etc/sv/foo/run /etc/sv/foo/check /etc/sv/foo/log/run; do trusted "$f" || fail 1 untrusted; done
        [ ! -e /etc/runit/runsvdir/default/foo ] && [ ! -L /etc/runit/runsvdir/default/foo ] || fail 1 exists
        ln -s /etc/sv/foo /etc/runit/runsvdir/default/foo </dev/null || fail 1 $?

        echo "@@runkit $N step 2 disable bar (default runlevel)"
        tdir /etc/runit/runsvdir/default || fail 2 untrusted
        [ -L /etc/runit/runsvdir/default/bar ] || fail 2 notlink
        [ "$(readlink /etc/runit/runsvdir/default/bar)" = "/etc/sv/bar" ] || fail 2 changed
        rm -- /etc/runit/runsvdir/default/bar </dev/null || fail 2 $?

        echo "@@runkit $N step 3 restart baz"
        tdir /etc/sv/baz || fail 3 untrusted
        for f in /etc/sv/baz/run /etc/sv/baz/check; do trusted "$f" || fail 3 untrusted; done
        svrun 3 restart /etc/runit/runsvdir/default/baz

        echo "@@runkit $N step 4 admin-down on qux"
        tdir /etc/sv/qux || fail 4 untrusted
        [ ! -e /etc/sv/qux/down ] && [ ! -L /etc/sv/qux/down ] || fail 4 exists
        touch /etc/sv/qux/down </dev/null || fail 4 $?

        echo "@@runkit $N done"
        echo "@@runkit $N svc foo"
        l=$(/usr/bin/sv status /etc/runit/runsvdir/default/foo </dev/null 2>&1 | head -n1); echo "$l"
        S=/etc/runit/runsvdir/default/foo/supervise/status
        [ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \n'; echo
        echo "@@runkit $N svc baz"
        l=$(/usr/bin/sv status /etc/runit/runsvdir/default/baz </dev/null 2>&1 | head -n1); echo "$l"
        S=/etc/runit/runsvdir/default/baz/supervise/status
        [ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \n'; echo
        echo "@@runkit $N svc qux"
        l=$(/usr/bin/sv status /etc/sv/qux </dev/null 2>&1 | head -n1); echo "$l"
        S=/etc/sv/qux/supervise/status
        [ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \n'; echo
        "#);
        assert_eq!(sc.steps.len(), 4);
    }

    #[test]
    fn kill_and_waitsup_snapshot_root_slash() {
        let paths = root_paths();
        let mut a = svc(&paths, "a");
        a.admin_down = true;
        let s = snap(vec![a, enabled(&paths, "k")]);
        let req = [
            p("a", Operation::Enable(Target::Default)),
            p("a", Operation::Start),
            p("k", Operation::Kill),
        ];
        let sc = script_of(run(&req, &s, &paths).unwrap());
        check_syntax(&sc.text);
        let from = sc.text.find("echo \"@@runkit $N step 1").unwrap();
        let to = sc.text.find("\necho \"@@runkit $N done").unwrap();
        insta::assert_snapshot!(&sc.text[from..to], @r#"
        echo "@@runkit $N step 1 enable a (default runlevel)"
        tdir /etc/sv || fail 1 untrusted
        tdir /etc/runit/runsvdir/default || fail 1 untrusted
        tdir /etc/sv/a || fail 1 untrusted
        for f in /etc/sv/a/run; do trusted "$f" || fail 1 untrusted; done
        [ ! -e /etc/runit/runsvdir/default/a ] && [ ! -L /etc/runit/runsvdir/default/a ] || fail 1 exists
        ln -s /etc/sv/a /etc/runit/runsvdir/default/a </dev/null || fail 1 $?

        echo "@@runkit $N step 2 start a (waits for supervisor)"
        waitsup /etc/runit/runsvdir/default/a || fail 2 nosupervisor
        svrun 2 start /etc/runit/runsvdir/default/a

        echo "@@runkit $N step 3 kill k (down, then kill)"
        svrun 3 down /etc/runit/runsvdir/default/k
        svrun 3 kill /etc/runit/runsvdir/default/k
        "#);
    }

    #[test]
    fn status_and_log_scripts_snapshot_root_slash() {
        let paths = root_paths();
        let mut bad = enabled(&paths, "one");
        bad.id.name = "bad name".into();
        let s = snap(vec![enabled(&paths, "one"), svc(&paths, "off"), bad]);
        let sc = status_script(&s, &paths, NONCE);
        check_syntax(&sc.text);
        assert_eq!(sc.nonce, NONCE);
        assert_eq!(sc.steps, vec!["status snapshot"]);
        let from = sc.text.find("echo \"@@runkit $N step 1").unwrap();
        insta::assert_snapshot!(&sc.text[from..], @r#"
        echo "@@runkit $N step 1 status snapshot"

        echo "@@runkit $N done"
        echo "@@runkit $N svc one"
        l=$(/usr/bin/sv status /etc/runit/runsvdir/default/one </dev/null 2>&1 | head -n1); echo "$l"
        S=/etc/runit/runsvdir/default/one/supervise/status
        [ -f $S ] && [ ! -L $S ] && od -An -v -tx1 $S | tr -d ' \n'; echo
        "#);
        // an unusable nonce is replaced, never written into the script
        let sc = status_script(&s, &paths, "x; rm -rf /");
        assert!(crate::model::is_valid_nonce(&sc.nonce) && !sc.text.contains("rm -rf"));

        let lr = log_read_script(Path::new("/var/log/foo/current"), &paths).unwrap();
        check_syntax(&lr.text);
        let from = lr.text.find("tdir /var/log ").unwrap();
        insta::assert_snapshot!(&lr.text[from..], @r#"
        tdir /var/log || exit 11
        tdir /var/log/foo || exit 11
        [ -f /var/log/foo/current ] && [ ! -L /var/log/foo/current ] || exit 12
        tail -n 500 -- /var/log/foo/current </dev/null
        "#);
        assert!(!lr.text.contains("echo \"@@runkit $N step") && !lr.text.contains("|| fail "));
    }

    // ---- execution under /bin/sh as non-root against a tempdir root --------------------------

    /// Makes the fixture look like a root-owned tree to `trusted`: dirs 0755, files 0644 (the test
    /// user's umask may leave group-write bits), scripts keep 0755.
    fn normalize(root: &Path) {
        for e in std::fs::read_dir(root).unwrap().flatten() {
            let path = e.path();
            let md = std::fs::symlink_metadata(&path).unwrap();
            if md.is_dir() {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
                normalize(&path);
            } else if md.is_file() {
                let mode = if md.permissions().mode() & 0o100 != 0 {
                    0o755
                } else {
                    0o644
                };
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            }
        }
    }

    fn is_root() -> bool {
        rustix::process::getuid().is_root()
    }

    /// Runs `text` as `/bin/sh -s` with the script on stdin; returns (exit code, stdout).
    fn exec_script(text: &str) -> (Option<i32>, String) {
        let mut c = Command::new("/bin/sh")
            .arg("-s")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        let out = c.wait_with_output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }

    fn markers(stdout: &str) -> Vec<Marker> {
        stdout
            .lines()
            .filter_map(|l| parse_marker(l, NONCE))
            .collect()
    }

    fn fixture() -> (FixtureRoot, Paths) {
        let mut fx = FixtureRoot::new();
        for n in ["foo", "bar", "baz", "qux"] {
            fx.available(n);
        }
        fx.link("bar", "default").sv_stub();
        let paths = fx.paths();
        (fx, paths)
    }

    /// Snapshot matching the fixture: bar enabled in default; the others not.
    fn fixture_snap(paths: &Paths) -> Snapshot {
        snap(vec![
            svc(paths, "foo"),
            enabled(paths, "bar"),
            Service {
                // supervised although not enabled
                supervisor_hint: true,
                ..svc(paths, "baz")
            },
            svc(paths, "qux"),
        ])
    }

    fn fail_at(k: usize, word: &str) -> Marker {
        Marker::Fail {
            k,
            word: word.into(),
        }
    }

    #[test]
    fn executed_script_applies_every_step_and_reports_status() {
        if is_root() {
            return;
        }
        let (fx, paths) = fixture();
        normalize(fx.root());
        let mut s = fixture_snap(&paths);
        s.services[2] = enabled(&paths, "baz");
        let sc = script_of(run(&batch_request(), &s, &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(0), "{out}");
        let rl = fx.root().join("etc/runit/runsvdir/default");
        assert_eq!(
            std::fs::read_link(rl.join("foo")).unwrap(),
            Path::new("/etc/sv/foo")
        );
        assert!(std::fs::symlink_metadata(rl.join("bar")).is_err());
        assert!(fx.root().join("etc/sv/qux/down").is_file());
        let baz = rl.join("baz");
        // the restart, then the three appended status blocks (the stub logs every call)
        let calls = fx.sv_calls();
        assert_eq!(calls[0], ["-w", "7", "restart", baz.to_str().unwrap()]);
        assert!(
            calls[1..].iter().all(|c| c[0] == "status") && calls.len() == 4,
            "{calls:?}"
        );
        let m = markers(&out);
        assert_eq!(
            m.iter()
                .filter(|m| matches!(m, Marker::Step { .. }))
                .count(),
            4
        );
        let done = m.iter().position(|m| *m == Marker::Done).unwrap();
        let svcs: Vec<&str> = m[done + 1..]
            .iter()
            .map(|m| match m {
                Marker::Svc { name } => name.as_str(),
                o => panic!("{o:?}"),
            })
            .collect();
        assert_eq!(svcs, ["foo", "baz", "qux"]);
        // every svc marker is followed by exactly STATUS_BLOCK_LINES lines
        let lines: Vec<&str> = out.lines().collect();
        let first = lines
            .iter()
            .position(|l| parse_marker(l, NONCE) == Some(Marker::Svc { name: "foo".into() }))
            .unwrap();
        assert_eq!(
            lines.len() - first,
            3 * (1 + crate::model::STATUS_BLOCK_LINES)
        );
    }

    #[test]
    fn executed_enable_with_preexisting_destination_fails_that_step() {
        if is_root() {
            return;
        }
        let (fx, paths) = fixture();
        let rl = fx.root().join("etc/runit/runsvdir/default");
        // the snapshot is stale: foo got linked (elsewhere) after it was taken
        std::os::unix::fs::symlink("/etc/sv/elsewhere", rl.join("foo")).unwrap();
        normalize(fx.root());
        let req = [
            p("bar", Operation::Disable(Target::Default)),
            p("foo", Operation::Enable(Target::Default)),
            p("baz", Operation::Restart),
        ];
        let sc = script_of(run(&req, &fixture_snap(&paths), &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10), "{out}");
        let m = markers(&out);
        assert!(m.contains(&fail_at(2, "exists")), "{m:?}");
        assert!(
            !m.iter()
                .any(|m| matches!(m, Marker::Step { k: 3, .. } | Marker::Done))
        );
        // step 1 ran, the existing link was not touched, step 3 never ran
        assert!(std::fs::symlink_metadata(rl.join("bar")).is_err());
        assert_eq!(
            std::fs::read_link(rl.join("foo")).unwrap(),
            Path::new("/etc/sv/elsewhere")
        );
        assert!(fx.sv_calls().is_empty());
        // a directory at the destination fails the same step, and nothing lands inside it
        std::fs::remove_file(rl.join("foo")).unwrap();
        std::fs::create_dir(rl.join("foo")).unwrap();
        std::os::unix::fs::symlink("/etc/sv/bar", rl.join("bar")).unwrap();
        normalize(fx.root());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10));
        assert!(markers(&out).contains(&fail_at(2, "exists")));
        assert!(!rl.join("foo/foo").exists());
    }

    #[test]
    fn executed_disable_of_a_repointed_link_fails_changed() {
        if is_root() {
            return;
        }
        let (fx, paths) = fixture();
        let rl = fx.root().join("etc/runit/runsvdir/default");
        std::fs::remove_file(rl.join("bar")).unwrap();
        std::os::unix::fs::symlink("/etc/sv/baz", rl.join("bar")).unwrap();
        normalize(fx.root());
        let req = [p("bar", Operation::Disable(Target::Default))];
        let sc = script_of(run(&req, &fixture_snap(&paths), &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10), "{out}");
        assert!(markers(&out).contains(&fail_at(1, "changed")));
        assert_eq!(
            std::fs::read_link(rl.join("bar")).unwrap(),
            Path::new("/etc/sv/baz")
        );
        // a regular file in place of the link fails `notlink`
        std::fs::remove_file(rl.join("bar")).unwrap();
        std::fs::write(rl.join("bar"), "x").unwrap();
        normalize(fx.root());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10));
        assert!(markers(&out).contains(&fail_at(1, "notlink")));
        assert!(rl.join("bar").exists());
    }

    #[test]
    fn executed_group_writable_check_fails_untrusted() {
        if is_root() {
            return;
        }
        let (mut fx, paths) = fixture();
        normalize(fx.root());
        fx.writable_by_group("foo").writable_by_group("baz");
        let mut s = fixture_snap(&paths);
        s.services[2] = enabled(&paths, "baz");
        // the snapshot predates the chmod, so plan-time checks pass and only the script catches it
        let req = [p("foo", Operation::Enable(Target::Default))];
        let sc = script_of(run(&req, &s, &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10), "{out}");
        assert!(markers(&out).contains(&fail_at(1, "untrusted")));
        assert!(
            std::fs::symlink_metadata(fx.root().join("etc/runit/runsvdir/default/foo")).is_err()
        );
        let sc = script_of(run(&[p("baz", Operation::Restart)], &s, &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10));
        assert!(markers(&out).contains(&fail_at(1, "untrusted")));
        assert!(
            fx.sv_calls().is_empty(),
            "sv must not run for an untrusted unit"
        );
        // a writable unit directory fails `tdir` too
        let qux = fx.root().join("etc/sv/qux");
        std::fs::set_permissions(&qux, std::fs::Permissions::from_mode(0o777)).unwrap();
        let sc = script_of(run(&[p("qux", Operation::SetAdminDown(true))], &s, &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10));
        assert!(markers(&out).contains(&fail_at(1, "untrusted")));
        assert!(!qux.join("down").exists());
    }

    #[test]
    fn executed_admin_down_off_and_sv_failures() {
        if is_root() {
            return;
        }
        let (mut fx, paths) = fixture();
        fx.down_file("qux");
        normalize(fx.root());
        let mut s = fixture_snap(&paths);
        s.services[3].admin_down = true;
        let sc = script_of(run(&[p("qux", Operation::SetAdminDown(false))], &s, &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(0), "{out}");
        assert!(!fx.root().join("etc/sv/qux/down").exists());
        // `down` replaced by a symlink: refused, nothing removed
        std::os::unix::fs::symlink("/etc/passwd", fx.root().join("etc/sv/qux/down")).unwrap();
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10));
        assert!(markers(&out).contains(&fail_at(1, "notfile")));
        // sv failing stops the batch with its exit code; a timeout only warns
        let sv = fx.root().join("usr/bin/sv");
        std::fs::write(&sv, "#!/bin/sh\necho 'fail: nope'\nexit 3\n").unwrap();
        normalize(fx.root());
        let req = [p("bar", Operation::Restart), p("baz", Operation::Stop)];
        let sc = script_of(run(&req, &s, &paths).unwrap());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(10));
        assert!(markers(&out).contains(&fail_at(1, "3")));
        std::fs::write(
            &sv,
            "#!/bin/sh\necho 'timeout: run: x: (pid 1) 7s'\nexit 1\n",
        )
        .unwrap();
        normalize(fx.root());
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(0), "{out}");
        let m = markers(&out);
        let warn = |k| Marker::Warn {
            k,
            word: "timeout".into(),
        };
        assert!(m.contains(&warn(1)) && m.contains(&warn(2)) && m.contains(&Marker::Done));
    }

    #[test]
    fn executed_status_and_log_scripts() {
        if is_root() {
            return;
        }
        let (mut fx, paths) = fixture();
        fx.link("baz", "default");
        let status = [
            0x40, 0, 0, 0, 0x6b, 5, 0x46, 0x9a, 1, 0xe4, 0x61, 0xf4, 0x39, 0x29, 0, 0, 0, 0x75, 0,
            1,
        ];
        fx.status("baz", &status);
        normalize(fx.root());
        let mut s = fixture_snap(&paths);
        s.services[2] = enabled(&paths, "baz");
        // absolute fixture links point at the host, so read the unit dir's supervise/ directly
        s.services[2].control_path = Some(paths.etc_sv().join("baz"));
        let sc = status_script(&s, &paths, NONCE);
        let (code, out) = exec_script(&sc.text);
        assert_eq!(code, Some(0), "{out}");
        let lines: Vec<&str> = out.lines().collect();
        let at = |name: &str| {
            let m = Marker::Svc { name: name.into() };
            lines
                .iter()
                .position(|l| parse_marker(l, NONCE) == Some(m.clone()))
                .unwrap()
        };
        // the fixture's sv stub prints nothing: one empty status line, then the hex line
        let i = at("baz");
        assert_eq!(lines[i + 1], "");
        assert_eq!(lines[i + 2], "400000006b05469a01e461f43929000000750001");
        assert_eq!(
            lines[at("bar") + 2],
            "",
            "an unreadable status gives an empty hex line"
        );

        // privileged log reads
        let log = fx.root().join("var/log/foo");
        std::fs::create_dir_all(&log).unwrap();
        let body: String = (0..600).map(|i| format!("line {i}\n")).collect();
        std::fs::write(log.join("current"), body).unwrap();
        normalize(fx.root());
        let lr = log_read_script(&log.join("current"), &paths).unwrap();
        let (code, out) = exec_script(&lr.text);
        assert_eq!(code, Some(0));
        assert_eq!(out.lines().count(), 500);
        assert_eq!(out.lines().last(), Some("line 599"));
        // a symlink as the final component is refused (a planted `current -> /etc/shadow`)
        std::fs::remove_file(log.join("current")).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", log.join("current")).unwrap();
        let (code, out) = exec_script(&lr.text);
        assert_eq!(code, Some(12));
        assert!(out.is_empty());
        // a parent that is not trusted is refused
        std::fs::remove_file(log.join("current")).unwrap();
        std::fs::write(log.join("current"), "x\n").unwrap();
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o775)).unwrap();
        let (code, out) = exec_script(&lr.text);
        assert_eq!(code, Some(11));
        assert!(out.is_empty());
    }

    /// Test hook for the container check: `RUNKIT_DUMP_SCRIPTS=<dir>` writes root-`/` scripts.
    #[test]
    fn dump_scripts_for_container_run() {
        let Ok(dir) = std::env::var("RUNKIT_DUMP_SCRIPTS") else {
            return;
        };
        let (paths, s) = batch_snapshot();
        let sc = script_of(run(&batch_request(), &s, &paths).unwrap());
        let d = Path::new(&dir);
        std::fs::write(d.join("batch.sh"), &sc.text).unwrap();
        std::fs::write(d.join("status.sh"), status_script(&s, &paths, NONCE).text).unwrap();
        let lr = log_read_script(Path::new("/var/log/foo/current"), &paths).unwrap();
        std::fs::write(d.join("log.sh"), lr.text).unwrap();
    }
}

/// Human text for a plan error: `Untrusted` lists paths with Debug quoting, so show the first one.
pub fn plan_error_text(e: &PlanError) -> String {
    match e {
        PlanError::Untrusted(p) if !p.is_empty() => {
            let first = display_safe(&p[0].display().to_string()).into_owned();
            let more = if p.len() > 1 {
                format!(" +{} more", p.len() - 1)
            } else {
                String::new()
            };
            format!("untrusted file or directory: {first}{more}")
        }
        other => other.to_string(),
    }
}

/// Short operation name for dialogs and the status line.
pub fn op_name(op: &Operation) -> String {
    match op {
        Operation::Start => "start".into(),
        Operation::Stop => "stop".into(),
        Operation::Restart => "restart".into(),
        Operation::Reload => "reload".into(),
        Operation::Once => "once (start, do not restart)".into(),
        Operation::Pause => "pause (SIGSTOP)".into(),
        Operation::Cont => "continue (SIGCONT)".into(),
        Operation::Kill => "kill (SIGKILL)".into(),
        Operation::Enable(t) => format!("enable ({})", target_name(t)),
        Operation::Disable(t) => format!("disable ({})", target_name(t)),
        Operation::SetAdminDown(true) => "create the down file".into(),
        Operation::SetAdminDown(false) => "remove the down file".into(),
    }
}

pub fn target_name(t: &Target) -> String {
    match t {
        Target::Default => "default runlevel".into(),
        Target::Active => "active runlevel".into(),
        Target::Both => "default and active runlevel".into(),
        Target::Runlevel(r) => format!("runlevel {}", display_safe(r)),
    }
}

/// One direct step as the confirm dialog shows it.
pub fn describe_step(step: &DirectStep) -> String {
    let lossy = |s: &std::ffi::OsStr| display_safe(&s.to_string_lossy()).into_owned();
    match step {
        DirectStep::Sv { args, svdir_env } => {
            let args: Vec<String> = args.iter().map(|a| lossy(a)).collect();
            let env = svdir_env.as_ref().map_or(String::new(), |d| {
                format!("SVDIR={} ", lossy(d.as_os_str()))
            });
            format!("{env}sv {}", args.join(" "))
        }
        DirectStep::Symlink { target, link } => {
            format!(
                "link {} -> {}",
                lossy(link.as_os_str()),
                lossy(target.as_os_str())
            )
        }
        DirectStep::Unlink { link } => format!("remove link {}", lossy(link.as_os_str())),
        DirectStep::DownFile { dir, present } => {
            let verb = if *present { "create" } else { "remove" };
            format!("{verb} {}/down", lossy(dir.as_os_str()))
        }
    }
}
