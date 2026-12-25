//! State of a system service from `/proc`, for the usual case where `supervise/status` is readable
//! by root only. Only root's `runsv` under root's `runsvdir` of the
//! active runlevel counts, so a user's own process named `runsv` changes nothing.
//!
//! What `/proc` does not show is left unset: the wanted state, the TERM flag, how long a service
//! has been down, and "finishing" unless the child is visibly `./finish`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::logs::{base, commands, is_redirection};
use crate::model::RunState;
use crate::outdated::{Proc, boot_time, own_namespace, start_secs, status_text};
use crate::paths::{Paths, read_bounded};

pub(crate) struct Supervisors<'a> {
    /// Every `runsv NAME` of uid 0: pid, whether root's system `runsvdir` started it, start ticks.
    runsv: HashMap<&'a str, Vec<(u32, bool, i64)>>,
    children: HashMap<u32, Vec<(u32, &'a Proc)>>,
    /// The system `runsvdir` is visible (not so under `hidepid` or in a PID namespace).
    visible: bool,
    /// A child of that `runsvdir` could not be read: it may be the `runsv` of any name.
    blind: bool,
    boot: Option<i64>,
}

/// Of uid 0 and in our PID namespace. The real uid, so a setuid program started by a user does
/// not pass.
fn host_root(paths: &Paths, pid: u32) -> bool {
    status_text(paths, pid).is_some_and(|s| {
        own_namespace(&s)
            && s.lines()
                .find_map(|l| l.strip_prefix("Uid:"))
                .is_some_and(|r| r.split_whitespace().next() == Some("0"))
    })
}

impl<'a> Supervisors<'a> {
    pub(crate) fn new(paths: &Paths, procs: &'a HashMap<u32, Proc>, active_dir: &Path) -> Self {
        let dirs: HashSet<u32> = procs
            .iter()
            .filter(|(pid, p)| p.scans(paths, active_dir) && host_root(paths, **pid))
            .map(|(pid, _)| *pid)
            .collect();
        let mut runsv: HashMap<&str, Vec<(u32, bool, i64)>> = HashMap::new();
        let mut children: HashMap<u32, Vec<(u32, &Proc)>> = HashMap::new();
        let mut blind = false;
        for (&pid, p) in procs {
            blind |= p.unread && dirs.contains(&p.parent);
            let parent = procs.get(&p.parent);
            if p.is("runsv") && p.args.get(1).is_some_and(|n| !n.is_empty()) {
                if host_root(paths, pid) {
                    // A child is never older than its parent: guards against a reused pid.
                    let ours =
                        dirs.contains(&p.parent) && parent.is_some_and(|d| d.ticks <= p.ticks);
                    runsv
                        .entry(&p.args[1])
                        .or_default()
                        .push((pid, ours, p.ticks));
                }
            } else if parent.is_some_and(|r| r.is("runsv") && r.ticks <= p.ticks)
                && !matches!(p.state, 'Z' | 'X')
                // `control/X` scripts are children of runsv too; their one-letter name is `comm`
                && !(p.comm.len() == 1 && runs(p, &format!("control/{}", p.comm)))
            {
                children.entry(p.parent).or_default().push((pid, p));
            }
        }
        Supervisors {
            runsv,
            children,
            visible: !dirs.is_empty(),
            blind,
            boot: boot_time(paths),
        }
    }

    /// Whether any root `runsv NAME` is running.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.runsv.contains_key(name)
    }

    /// State of service `name` (unit directory `dir`) and, when it has a `log/`, of its logger.
    /// `None` = `/proc` cannot tell.
    pub(crate) fn state(
        &self,
        name: &str,
        dir: Option<&Path>,
    ) -> Option<(RunState, Option<RunState>)> {
        if !self.visible {
            return None;
        }
        // runsv goes by the directory, not by `log/run`
        let Some(all) = self.runsv.get(name) else {
            if self.blind {
                return None;
            }
            let off = RunState::Unsupervised;
            let logged = dir.is_some_and(|d| d.join("log").is_dir());
            return Some((off.clone(), logged.then_some(off)));
        };
        let mut ours = all.iter().filter(|r| r.1);
        let (Some(&(runsv, _, ticks)), None) = (ours.next(), ours.next()) else {
            return None;
        };
        let logged = self.logger_dir(dir, ticks);
        let kids = self.children.get(&runsv).map_or(&[][..], Vec::as_slice);
        if kids.iter().any(|(_, p)| p.unread) {
            return None; // something runs, but not known what
        }
        let script = |f: &str| {
            let b = read_bounded(&dir?.join(f), 64 * 1024).ok()?;
            Some(String::from_utf8_lossy(&b).into_owned())
        };
        let (run, log) = if logged != Logged::No || kids.len() > 1 {
            (script("run"), script("log/run"))
        } else {
            (None, None)
        };
        let (run, log) = (
            run.as_deref().and_then(exec_target),
            log.as_deref().and_then(exec_target),
        );
        let roles: Vec<Role> = kids.iter().map(|(_, p)| role(p, run, log)).collect();
        let (service, logger) = assign(&roles, logged)?;
        let state = |slot: Slot| match slot {
            Slot::Empty => Some(RunState::Down {
                since: UNIX_EPOCH,
                want_up: false,
            }),
            Slot::Child(i) => Some(self.child(kids[i].0, kids[i].1)),
            // Running, but which of them is not known: no pid, no start time.
            Slot::Either => {
                let paused = kids.iter().all(|(_, p)| p.state == 'T');
                (paused || kids.iter().all(|(_, p)| p.state != 'T')).then_some(RunState::Running {
                    pid: 0,
                    since: UNIX_EPOCH,
                    paused,
                    want_up: false,
                    got_term: false,
                })
            }
        };
        let log = match logged {
            Logged::Yes => Some(state(logger)?),
            Logged::No | Logged::Unsure => None,
        };
        Some((state(service)?, log))
    }

    /// Whether the `runsv` that started `ticks` after boot has a logger. `No` needs a `log` that
    /// is certainly not there, in a directory unchanged since then (`log/` may have been removed).
    fn logger_dir(&self, dir: Option<&Path>, ticks: i64) -> Logged {
        let Some(dir) = dir else {
            return Logged::Unsure;
        };
        match fs::metadata(dir.join("log")) {
            Ok(m) if m.is_dir() => Logged::Yes,
            Ok(_) => Logged::No,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // two seconds of slack: runsv itself creates `supervise/` as it starts
                let started = self
                    .boot
                    .map(|b| started(b, ticks) + Duration::from_secs(2));
                match (fs::metadata(dir).and_then(|m| m.modified()), started) {
                    (Ok(changed), Some(started)) if changed <= started => Logged::No,
                    _ => Logged::Unsure,
                }
            }
            Err(_) => Logged::Unsure,
        }
    }

    fn child(&self, pid: u32, p: &Proc) -> RunState {
        let since = self.boot.map_or(UNIX_EPOCH, |b| started(b, p.ticks));
        if runs(p, "finish") {
            return RunState::Finishing { pid, since };
        }
        RunState::Running {
            pid,
            since,
            paused: p.state == 'T',
            want_up: false,
            got_term: false,
        }
    }
}

fn started(boot: i64, ticks: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(u64::try_from(start_secs(boot, ticks)).unwrap_or(0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Logged {
    Yes,
    No,
    /// Cannot tell: a single child must show by its program that it is the service.
    Unsure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Service,
    Logger,
    Unsure,
}

/// Whether `p` is `runsv`'s own `./script`: `comm` is its file name and the path is where the
/// kernel puts a script's (after the interpreter and its option), or a binary's.
fn runs(p: &Proc, script: &str) -> bool {
    p.comm == script.rsplit('/').next().unwrap_or(script)
        && p.args
            .iter()
            .any(|a| a.strip_prefix("./").unwrap_or(a) == script)
}

/// A child is the one whose script execs its program, and only that one. The working directory and
/// the pipe would say it for sure, but only root may read them.
fn role(p: &Proc, run: Option<&str>, log: Option<&str>) -> Role {
    if runs(p, "finish") {
        return Role::Service; // runsv never runs `log/finish` (checked by tests/void)
    }
    let is = |t: Option<&str>| t.is_some_and(|t| p.is(t) || p.comm == t.get(..15).unwrap_or(t));
    match (is(run), is(log)) {
        (true, false) => Role::Service,
        (false, true) => Role::Logger,
        _ => Role::Unsure,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Empty,
    Child(usize),
    Either,
}

/// `(service, logger)` among the children of one `runsv`; `None` = not even the state is known.
fn assign(roles: &[Role], logged: Logged) -> Option<(Slot, Slot)> {
    use Slot::{Child, Either, Empty};
    let only = |r: Role| {
        let mut it = (0..roles.len()).filter(|&i| roles[i] == r);
        it.next().filter(|_| it.next().is_none())
    };
    let (service, logger) = (only(Role::Service), only(Role::Logger));
    Some(match (roles.len(), logged) {
        (0, _) => (Empty, Empty),
        (1, Logged::No) => (Child(0), Empty),
        (1, Logged::Unsure) => (service.map(Child)?, Empty),
        (_, Logged::No | Logged::Unsure) => (service.map_or(Either, Child), Empty),
        (1, Logged::Yes) => match roles[0] {
            Role::Service => (Child(0), Empty),
            Role::Logger => (Empty, Child(0)),
            // the logger alone, or the service alone
            Role::Unsure => return None,
        },
        (2, Logged::Yes) => match (service, logger) {
            (Some(s), _) => (Child(s), Child(1 - s)),
            (None, Some(l)) => (Child(1 - l), Child(l)),
            (None, None) => (Either, Either),
        },
        _ => (Child(service?), Child(logger?)),
    })
}

/// The program the last `exec` of a script turns into, past `chpst` and similar wrappers. An
/// `exec` that only redirects does not count; a last one that does not name its program means
/// "not known", never an earlier one.
pub(crate) fn exec_target(text: &str) -> Option<&str> {
    let last = commands(text).into_iter().rev().find_map(|cmd| {
        let at = cmd.iter().position(|t| *t == "exec")?;
        let mut rest = cmd[at + 1..].iter();
        let mut ran = false;
        while let Some(&t) = rest.next() {
            if is_redirection(t) {
                if t.ends_with(['>', '<']) {
                    rest.next();
                }
                continue;
            }
            ran = true;
            if t.len() == 2 && t.starts_with('-') && "uUbe/nlLmdopfcrt".contains(&t[1..]) {
                rest.next(); // an option of the wrapper, with its argument
            } else if !(t.starts_with('-') || t.contains('=')) {
                let name = base(t);
                if !matches!(name, "chpst" | "env" | "setsid" | "nice" | "ionice") {
                    // A shell or a variable says nothing about the final program.
                    let vague =
                        matches!(name, "sh" | "bash" | "dash" | "run") || name.contains('$');
                    return Some((!vague).then_some(name));
                }
            }
        }
        ran.then_some(None)
    });
    last.flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "testkit")]
    use crate::testkit::FixtureRoot;

    /// State of `a` (unit dir `etc/sv/a`): a `runsv` with one child running `child`, started
    /// `btime` seconds after the epoch.
    #[cfg(feature = "testkit")]
    fn one_child(fx: &mut FixtureRoot, dir: bool, child: &str, btime: u64) -> Option<u32> {
        fx.active_runlevel("default")
            .process(2, 1, 0, 'S', 10, "runsvdir -P /etc/runit/runsvdir/default")
            .process(3, 2, 0, 'S', 20, "runsv a")
            .process(4, 3, 0, 'S', 30, child);
        std::fs::write(fx.root().join("proc/stat"), format!("btime {btime}\n")).unwrap();
        let paths = fx.paths();
        let procs = crate::outdated::processes(&paths);
        let active = fx.root().join("etc/runit/runsvdir/default");
        let unit = fx.root().join("etc/sv/a");
        let s = Supervisors::new(&paths, &procs, &active);
        s.state("a", dir.then_some(unit.as_path()))
            .and_then(|(run, _)| run.pid())
    }

    /// The unit directory is older than a `runsv` started this far after the epoch.
    #[cfg(feature = "testkit")]
    fn later() -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        now.as_secs() + 1000
    }

    #[cfg(feature = "testkit")]
    #[test]
    fn no_logger_only_when_log_is_certainly_not_there() {
        let logger = "svlogd -tt /var/log/a";
        // really none: the only child is the service, whatever it is called
        let mut fx = FixtureRoot::new();
        fx.available("a");
        assert_eq!(one_child(&mut fx, true, logger, later()), Some(4));
        // no unit directory to look into
        assert_eq!(one_child(&mut fx, false, logger, later()), None);
        // looking fails with something other than "not there"
        let log = fx.root().join("etc/sv/a/log");
        std::os::unix::fs::symlink("log", &log).unwrap();
        assert_eq!(one_child(&mut fx, true, logger, later()), None);
        assert_eq!(one_child(&mut fx, true, "sleep 1000", later()), Some(4));
        // the directory changed after runsv started: `log/` may have been removed
        std::fs::remove_file(log).unwrap();
        assert_eq!(one_child(&mut fx, true, logger, 1000), None);
        assert_eq!(one_child(&mut fx, true, "sleep 1000", 1000), Some(4));
    }

    #[test]
    fn exec_targets() {
        let t = |s| exec_target(s);
        assert_eq!(
            t("#!/bin/sh\nexec 2>&1\nexec /usr/bin/sshd -D $OPTS\n"),
            Some("sshd")
        );
        assert_eq!(t("exec vlogger -t sshd -p daemon"), Some("vlogger"));
        assert_eq!(
            t("exec chpst -u _log -b x svlogd -tt /var/log/x"),
            Some("svlogd")
        );
        assert_eq!(
            t("[ -r conf ] && . ./conf\nexec chpst -P env A=1 foo 2>&1"),
            Some("foo")
        );
        assert_eq!(t("exec > /dev/null 2>&1\nexec \"$DAEMON\""), None);
        assert_eq!(t("exec sh -c 'x'"), None);
        assert_eq!(t("svlogd /var/log/x"), None);
        assert_eq!(t("# exec foo\n"), None);
        // the last word counts: an earlier `exec` is a fallback, not the service
        assert_eq!(
            t("[ -x /usr/bin/foo ] || exec pause\nexec \"$FOO\"\n"),
            None
        );
        assert_eq!(t("exec foo\nexec sh -c 'bar'\n"), None);
        assert_eq!(t("exec foo\nexec 2>&1\n"), Some("foo"));
    }

    #[test]
    fn assignment_table() {
        use Logged::{No, Unsure, Yes};
        use Role::{Logger as L, Service as S, Unsure as U};
        use Slot::{Child as C, Either as E, Empty as N};
        let a = |r: &[Role], logged| assign(r, logged);
        assert_eq!(a(&[], No), Some((N, N)));
        assert_eq!(a(&[], Yes), Some((N, N)));
        assert_eq!(a(&[U], No), Some((C(0), N)));
        assert_eq!(a(&[U, U], No), Some((E, N)));
        assert_eq!(a(&[U, S], No), Some((C(1), N)));
        assert_eq!(a(&[S], Yes), Some((C(0), N)));
        assert_eq!(a(&[L], Yes), Some((N, C(0))));
        assert_eq!(a(&[U], Yes), None);
        assert_eq!(a(&[U, L], Yes), Some((C(0), C(1))));
        assert_eq!(a(&[S, U], Yes), Some((C(0), C(1))));
        assert_eq!(a(&[U, U], Yes), Some((E, E)));
        assert_eq!(a(&[L, L], Yes), Some((E, E)));
        assert_eq!(a(&[S, L, U], Yes), Some((C(0), C(1))));
        assert_eq!(a(&[U, L, U], Yes), None);
        assert_eq!(a(&[], Unsure), Some((N, N)));
        assert_eq!(a(&[U], Unsure), None);
        assert_eq!(a(&[S], Unsure), Some((C(0), N)));
        assert_eq!(a(&[U, U], Unsure), Some((E, N)));
    }
}
