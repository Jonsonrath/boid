//! What `runkit-helper` does with a request. Root and trusted uid come from `Paths`, which only
//! tests construct with anything but `/` and 0.
//!
//! Every directory and symlink on the way to a file must be owned by the trusted uid and not
//! group/world-writable, so nobody but root can change what was checked before it is used.

pub mod snapshots;

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Component, Path};
use std::process::ExitCode;
use std::time::Duration;

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

use runkit_core::helper::{
    Action, EXIT_NOT_ROOT, EXIT_REJECTED, MAX_REQUEST, MAX_STEPS, Reply, Request, SvCmd, VERSION,
};
use runkit_core::{Cmd, CommandRunner, Paths, RealRunner, display_safe, validate_name};

const EXIT_OK: i32 = 0;
const EXIT_STEP_FAILED: i32 = 10;
/// Backstop above `sv -w 7`, as for the GUI's and TUI's direct calls.
const SV_TIMEOUT: Duration = Duration::from_secs(20);
/// Seconds to wait for `runsv` after an enable, as `waitsup` in the script.
const SUPERVISOR_TRIES: u32 = 15;
const MAX_HOPS: usize = 40;
const MAX_TARGET: usize = 4096;

const DIR_FLAGS: OFlags = OFlags::PATH.union(OFlags::CLOEXEC);

/// What a helper program does with its input; returns the exit status.
pub type Run = fn(&Paths, &dyn CommandRunner, &[u8], &mut dyn Write) -> i32;

/// The `main` of both programs: refuses to work unless started as root without arguments, then
/// hands stdin to `run`.
pub fn start(name: &str, run: Run) -> ExitCode {
    // Both ids: a setuid-root install, started by a user, must not do anything.
    if !rustix::process::getuid().is_root() || !rustix::process::geteuid().is_root() {
        let _ = writeln!(std::io::stderr(), "{name}: run it through pkexec");
        return ExitCode::from(EXIT_NOT_ROOT as u8);
    }
    if std::env::args_os().len() > 1 {
        let _ = writeln!(std::io::stderr(), "{name} takes no arguments");
        return ExitCode::from(EXIT_REJECTED as u8);
    }
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o022));
    if std::env::set_current_dir("/").is_err() {
        return ExitCode::from(EXIT_REJECTED as u8);
    }
    // Leave the caller's session so a terminal signal cannot stop a batch half way. Best effort.
    let _ = rustix::process::setsid();
    let mut input = Vec::new();
    let _ = std::io::stdin()
        .take(MAX_REQUEST as u64 + 1)
        .read_to_end(&mut input);
    // Not `Paths::new`: it reads the environment.
    let paths = Paths::with_env(Path::new("/"), None, None, None);
    let code = run(&paths, &RealRunner, &input, &mut std::io::stdout());
    ExitCode::from(code as u8)
}

/// Parses and checks the whole request; nothing is touched unless all of it is acceptable.
pub fn parse(input: &[u8]) -> Result<Vec<Action>, String> {
    if input.len() > MAX_REQUEST {
        return Err("request too large".into());
    }
    let req: Request = serde_json::from_slice(input).map_err(|e| format!("bad request: {e}"))?;
    if req.version != VERSION {
        return Err("unsupported request version: update runkit".into());
    }
    if req.steps.is_empty() || req.steps.len() > MAX_STEPS {
        return Err("bad number of steps".into());
    }
    for a in &req.steps {
        let (name, runlevel) = match a {
            Action::Sv { name, .. } | Action::AdminDown { name, .. } => (name, None),
            Action::Enable { name, runlevel } => (name, Some(runlevel)),
            Action::Disable {
                name,
                runlevel,
                target,
            } => {
                if target.len() > MAX_TARGET {
                    return Err("link target too long".into());
                }
                (name, Some(runlevel))
            }
        };
        if !validate_name(name) || runlevel.is_some_and(|r| !validate_name(r)) {
            return Err("invalid service or runlevel name".into());
        }
    }
    Ok(req.steps)
}

/// Writes one reply line. `false` if the caller is gone; steps already accepted still run.
fn reply(out: &mut dyn Write, r: &Reply) -> bool {
    let Ok(mut line) = serde_json::to_vec(r) else {
        return false;
    };
    line.push(b'\n');
    out.write_all(&line).and_then(|()| out.flush()).is_ok()
}

/// Runs the request in `input`, writing replies to `out`; returns the exit status.
pub fn run(paths: &Paths, runner: &dyn CommandRunner, input: &[u8], out: &mut dyn Write) -> i32 {
    let steps = match parse(input) {
        Ok(s) => s,
        Err(reason) => {
            reply(out, &Reply::Rejected { reason });
            return EXIT_REJECTED;
        }
    };
    // Act only if the caller can be told what happens.
    if !reply(out, &Reply::Begin) {
        return EXIT_REJECTED;
    }
    let helper = Helper { paths, runner };
    for (i, action) in steps.iter().enumerate() {
        let step = i + 1;
        reply(out, &Reply::Start { step });
        let mut warnings = vec![];
        let result = helper.perform(action, &mut warnings);
        for text in warnings {
            reply(out, &Reply::Warn { step, text });
        }
        match result {
            Ok(()) => reply(out, &Reply::Ok { step }),
            Err(text) => {
                let text = display_safe(&text).into_owned();
                reply(out, &Reply::Fail { step, text });
                return EXIT_STEP_FAILED;
            }
        };
    }
    reply(out, &Reply::Done);
    EXIT_OK
}

struct Helper<'a> {
    paths: &'a Paths,
    runner: &'a dyn CommandRunner,
}

/// What `sv` is pointed at: an entry of an opened directory, or the opened directory itself.
struct SvTarget {
    dir: OwnedFd,
    entry: Option<String>,
    /// The unit, relative to the root, for the trust check.
    unit: String,
}

impl SvTarget {
    /// Through this process's descriptor, so `sv` gets the directory that was checked.
    fn path(&self) -> String {
        let mut p = format!("/proc/{}/fd/{}", std::process::id(), self.dir.as_raw_fd());
        if let Some(e) = &self.entry {
            p.push('/');
            p.push_str(e);
        }
        p
    }
}

fn failed(what: &str) -> impl Fn(Errno) -> String + '_ {
    move |e| format!("{what}: {}", std::io::Error::from(e))
}

fn parts(p: &Path) -> impl DoubleEndedIterator<Item = OsString> + '_ {
    p.components().filter_map(|c| match c {
        Component::Normal(n) => Some(n.to_os_string()),
        Component::ParentDir => Some("..".into()),
        _ => None,
    })
}

impl Helper<'_> {
    fn check(&self, st: &Stat, what: &str) -> Result<(), String> {
        if st.st_uid != self.paths.trusted_uid || st.st_mode & 0o022 != 0 {
            return Err(format!("untrusted: {what}"));
        }
        Ok(())
    }

    /// Opens `rel` below the root, following symlinks itself. Every directory passed, every
    /// symlink followed and the result must be trusted.
    fn walk(&self, rel: &str) -> Result<(OwnedFd, Stat), String> {
        let root =
            rustix::fs::open(&self.paths.root, DIR_FLAGS, Mode::empty()).map_err(failed("root"))?;
        let st = rustix::fs::fstat(&root).map_err(failed("root"))?;
        self.check(&st, "/")?;
        let mut stack = vec![(root, st)];
        let mut pending: VecDeque<OsString> = parts(Path::new(rel)).collect();
        let mut hops = 0;
        while let Some(c) = pending.pop_front() {
            if c == ".." {
                if stack.len() == 1 {
                    return Err(format!("untrusted: {rel} leaves the root"));
                }
                stack.pop();
                continue;
            }
            let (dir, dst) = &stack[stack.len() - 1];
            if FileType::from_raw_mode(dst.st_mode) != FileType::Directory {
                return Err(format!("{rel}: not a directory"));
            }
            let fd = rustix::fs::openat(dir, &c, DIR_FLAGS | OFlags::NOFOLLOW, Mode::empty())
                .map_err(failed(rel))?;
            let st = rustix::fs::fstat(&fd).map_err(failed(rel))?;
            if FileType::from_raw_mode(st.st_mode) == FileType::Symlink {
                hops += 1;
                if hops > MAX_HOPS || st.st_uid != self.paths.trusted_uid {
                    return Err(format!("untrusted: symlink in {rel}"));
                }
                let target = rustix::fs::readlinkat(dir, &c, Vec::new()).map_err(failed(rel))?;
                let target = target.to_str().map_err(|_| format!("{rel}: odd link"))?;
                if target.starts_with('/') {
                    stack.truncate(1);
                }
                for p in parts(Path::new(target)).rev() {
                    pending.push_front(p);
                }
            } else {
                self.check(&st, rel)?;
                stack.push((fd, st));
            }
        }
        stack.pop().ok_or_else(|| "root".into())
    }

    fn dir(&self, rel: &str) -> Result<OwnedFd, String> {
        let (fd, st) = self.walk(rel)?;
        if FileType::from_raw_mode(st.st_mode) != FileType::Directory {
            return Err(format!("{rel}: not a directory"));
        }
        Ok(fd)
    }

    /// `parent/name` itself must be a directory, not a link to one (`tdir` in the script).
    fn real_dir(&self, parent: &str, name: &str) -> Result<OwnedFd, String> {
        let p = self.dir(parent)?;
        let flags = DIR_FLAGS | OFlags::NOFOLLOW | OFlags::DIRECTORY;
        let fd = rustix::fs::openat(&p, name, flags, Mode::empty()).map_err(failed(name))?;
        let st = rustix::fs::fstat(&fd).map_err(failed(name))?;
        self.check(&st, name)?;
        Ok(fd)
    }

    fn entry(dir: &OwnedFd, name: &str) -> Result<Option<Stat>, String> {
        match rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => Ok(Some(st)),
            Err(Errno::NOENT) => Ok(None),
            Err(e) => Err(failed(name)(e)),
        }
    }

    /// Trust of a unit directory, its `log/` and `control/`, and with `exec` of everything root
    /// executes or sources. A dangling link is refused, not skipped.
    fn trust_unit(&self, unit: &str, exec: bool) -> Result<(), String> {
        let fd = self.dir(unit)?;
        let mut bases = vec![(unit.to_owned(), fd)];
        if Self::entry(&bases[0].1, "log")?.is_some() {
            let log = format!("{unit}/log");
            let fd = self.dir(&log)?;
            bases.push((log, fd));
        }
        for (base, fd) in &bases {
            if Self::entry(fd, "control")?.is_some() {
                let control = format!("{base}/control");
                let cfd = self.dir(&control)?;
                if exec {
                    let read = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
                    let listing = rustix::fs::openat(&cfd, ".", read, Mode::empty())
                        .map_err(failed(&control))?;
                    for e in Dir::new(listing).map_err(failed(&control))? {
                        let e = e.map_err(failed(&control))?;
                        let name = e
                            .file_name()
                            .to_str()
                            .map_err(|_| format!("untrusted: odd file name in {control}"))?;
                        if name != "." && name != ".." {
                            self.walk(&format!("{control}/{name}"))?;
                        }
                    }
                }
            }
            if exec {
                for f in ["run", "finish", "check", "conf"] {
                    if Self::entry(fd, f)?.is_some() {
                        self.walk(&format!("{base}/{f}"))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The link in the active runlevel wins (that is what runsvdir supervises), else `/etc/sv`.
    fn sv_target(&self, name: &str) -> Result<SvTarget, String> {
        // A missing /var/service means runit is not init; an untrusted one is an error.
        let has_active = std::fs::symlink_metadata(self.paths.var_service()).is_ok();
        if has_active {
            let dir = self.dir("var/service")?;
            if Self::entry(&dir, name)?.is_some() {
                return Ok(SvTarget {
                    dir,
                    entry: Some(name.to_owned()),
                    unit: format!("var/service/{name}"),
                });
            }
        }
        Ok(SvTarget {
            dir: self.real_dir("etc/sv", name)?,
            entry: None,
            unit: format!("etc/sv/{name}"),
        })
    }

    /// `sv` with a cleared environment; returns (success, its output).
    fn sv(&self, args: &[&str], target: &str) -> Result<(bool, bool, String), String> {
        let mut argv: Vec<OsString> = vec![self.paths.sv_bin().into()];
        argv.extend(args.iter().map(OsString::from));
        argv.push(target.into());
        let o = self
            .runner
            .run(&Cmd {
                argv,
                env: vec![("PATH".into(), "/usr/bin:/bin".into())],
                stdin: None,
                timeout: Some(SV_TIMEOUT),
            })
            .map_err(|e| format!("cannot run sv: {e}"))?;
        let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&o.stderr));
        Ok((
            o.status == Some(0) && !o.timed_out,
            o.timed_out,
            text.trim().to_owned(),
        ))
    }

    fn perform(&self, action: &Action, warnings: &mut Vec<String>) -> Result<(), String> {
        match action {
            Action::Sv { name, cmd, wait } => self.signal(name, *cmd, *wait, warnings),
            Action::Enable { name, runlevel } => {
                let unit = self.real_dir("etc/sv", name)?;
                drop(unit);
                self.trust_unit(&format!("etc/sv/{name}"), true)?;
                let rl = self.real_dir("etc/runit/runsvdir", runlevel)?;
                // Fails if anything is there already.
                rustix::fs::symlinkat(format!("/etc/sv/{name}"), &rl, name.as_str()).map_err(|e| {
                    match e {
                        Errno::EXIST => "already exists in the runlevel".to_owned(),
                        e => failed("symlink")(e),
                    }
                })
            }
            Action::Disable {
                name,
                runlevel,
                target,
            } => {
                let rl = self.real_dir("etc/runit/runsvdir", runlevel)?;
                let now = rustix::fs::readlinkat(&rl, name.as_str(), Vec::new())
                    .map_err(|_| "not a symlink any more".to_owned())?;
                if now.as_bytes() != target.as_bytes() {
                    return Err("the link changed since you reviewed it".into());
                }
                rustix::fs::unlinkat(&rl, name.as_str(), AtFlags::empty()).map_err(failed("unlink"))
            }
            Action::AdminDown { name, on } => {
                let unit = self.real_dir("etc/sv", name)?;
                if *on {
                    let flags = OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC;
                    rustix::fs::openat(&unit, "down", flags, Mode::from_raw_mode(0o644))
                        .map(drop)
                        .map_err(failed("create down"))
                } else {
                    let regular = Self::entry(&unit, "down")?.is_some_and(|st| {
                        FileType::from_raw_mode(st.st_mode) == FileType::RegularFile
                    });
                    if !regular {
                        return Err("`down` is not a regular file".into());
                    }
                    rustix::fs::unlinkat(&unit, "down", AtFlags::empty())
                        .map_err(failed("remove down"))
                }
            }
        }
    }

    fn signal(
        &self,
        name: &str,
        cmd: SvCmd,
        wait: bool,
        warnings: &mut Vec<String>,
    ) -> Result<(), String> {
        if wait {
            let mut tries = 0;
            while !self.sv(&["status"], &self.sv_target(name)?.path())?.0 {
                tries += 1;
                if tries >= SUPERVISOR_TRIES {
                    return Err("no supervisor appeared".into());
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        let words: &[&str] = match cmd {
            SvCmd::Start => &["start"],
            SvCmd::Stop => &["stop"],
            SvCmd::Restart => &["restart"],
            SvCmd::Reload => &["reload"],
            SvCmd::Once => &["once"],
            SvCmd::Pause => &["pause"],
            SvCmd::Cont => &["cont"],
            SvCmd::Kill => &["down", "kill"],
        };
        // As the script: only operations that start something require trusted exec files, so a
        // tampered service can still be stopped.
        let starts = matches!(cmd, SvCmd::Start | SvCmd::Restart | SvCmd::Once);
        let target = self.sv_target(name)?;
        self.trust_unit(&target.unit, starts)?;
        let path = target.path();
        for word in words {
            let (ok, timed_out, text) = self.sv(&["-w", "7", word], &path)?;
            let text = text.replace(&path, name);
            if ok {
                continue;
            }
            if timed_out || text.starts_with("timeout:") {
                warnings.push(display_safe(&format!("sv {word}: timeout {text}")).into_owned());
                continue;
            }
            return Err(format!("sv {word} failed: {text}"));
        }
        Ok(())
    }
}
