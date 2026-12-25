//! Supervised processes whose program was replaced after they started, usually by an upgrade:
//! they run the old code until the service restarts.
//!
//! Works without privileges: `/proc/PID/{stat,cmdline,comm}` is world-readable, unlike
//! `/proc/PID/exe` of a root process. The change time (ctime) of the program file is when it was
//! put in place; the modification time comes from the package and says nothing.
//!
//! Limitation: only the program itself is checked, not its shared libraries, because the list of
//! mapped files needs root; read `/proc/PID/maps` in a privileged script if that is wanted.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use crate::model::validate_name;
use crate::paths::{Paths, read_bounded, read_prefix};

/// Clock ticks per second of `/proc/PID/stat` (`USER_HZ`), 100 on every architecture of Void.
pub(crate) const USER_HZ: i64 = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outdated {
    /// Name of the service, as `runsv` was given it.
    pub service: String,
    pub pid: u32,
    /// The replaced (or removed) file.
    pub program: String,
}

pub(crate) struct Proc {
    pub(crate) parent: u32,
    pub(crate) state: char,
    /// Clock ticks after boot.
    pub(crate) ticks: i64,
    pub(crate) args: Vec<String>,
    pub(crate) comm: String,
    /// The command line could not be read (`args` is empty): not the same as having none.
    pub(crate) unread: bool,
}

fn read_proc(paths: &Paths, pid: u32) -> Option<Proc> {
    let dir = paths.proc().join(pid.to_string());
    let text = |f: &str| {
        let b = read_bounded(&dir.join(f), 64 * 1024).ok()?;
        Some(String::from_utf8_lossy(&b).into_owned())
    };
    let stat = text("stat")?;
    // `pid (comm) state ppid ...`; comm may contain spaces and parentheses
    let (head, tail) = stat.rsplit_once(')')?;
    let f: Vec<&str> = tail.split_whitespace().collect();
    // only the first arguments matter, so a huge command line is cut, not refused
    let cmdline = match read_prefix(&dir.join("cmdline"), 64 * 1024) {
        Ok(b) => Some(b),
        // exited since its `stat` was read (ESRCH = 3)
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(3) => {
            return None;
        }
        Err(_) => None,
    };
    Some(Proc {
        parent: f.get(1)?.parse().ok()?,
        state: f.first()?.chars().next()?,
        ticks: f.get(19)?.parse().ok()?,
        unread: cmdline.is_none(),
        args: cmdline.map_or_else(Vec::new, |b| {
            String::from_utf8_lossy(&b)
                .split('\0')
                .take(3)
                .map(str::to_owned)
                .collect()
        }),
        comm: head.split_once('(')?.1.to_owned(),
    })
}

/// Files the process was started from: its program and, for an interpreter, the script.
fn programs(p: &Proc) -> Vec<String> {
    let first = p.args.first().map(String::as_str).unwrap_or_default();
    let mut out = vec![];
    if first.starts_with("/usr/") && !first.contains(' ') {
        out.push(first.to_owned());
    } else if validate_name(&p.comm) && p.comm.len() < 15 {
        // argv[0] is a bare name or a title the daemon set; the kernel cuts comm at 15
        out.push(format!("/usr/bin/{}", p.comm));
    }
    if let Some(script) = p.args.get(1).filter(|a| a.starts_with("/usr/")) {
        out.push(script.clone());
    }
    out
}

pub(crate) fn processes(paths: &Paths) -> HashMap<u32, Proc> {
    let Ok(dir) = fs::read_dir(paths.proc()) else {
        return HashMap::new();
    };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .filter_map(|pid| Some((pid, read_proc(paths, pid)?)))
        .collect()
}

impl Proc {
    pub(crate) fn is(&self, program: &str) -> bool {
        let argv0 = self.args.first().map(String::as_str).unwrap_or_default();
        argv0.rsplit('/').next() == Some(program)
    }

    /// A `runsvdir [-P] DIR` for `dir`, a resolved path.
    pub(crate) fn scans(&self, paths: &Paths, dir: &Path) -> bool {
        let is_dir =
            |a: &String| a.starts_with('/') && paths.resolve(&paths.at(a)).is_ok_and(|r| r == dir);
        self.is("runsvdir") && self.args[1..].iter().any(is_dir)
    }
}

/// Direct children of every `runsv`: service name, pid, process. A logger is a child too.
pub(crate) fn supervised(procs: &HashMap<u32, Proc>) -> impl Iterator<Item = (&str, u32, &Proc)> {
    procs.iter().filter_map(|(pid, p)| {
        let runsv = procs.get(&p.parent).filter(|r| r.is("runsv"))?;
        Some((runsv.args.get(1)?.as_str(), *pid, p))
    })
}

/// Whether `status` (of `/proc/PID`) is of a process in the PID namespace of this `/proc`: one
/// `NSpid` value. A container's `runsvdir` has more, and is not the host's. A kernel without the
/// field (before 4.1) counts as "no".
pub(crate) fn own_namespace(status: &str) -> bool {
    status
        .lines()
        .find_map(|l| l.strip_prefix("NSpid:"))
        .is_some_and(|r| r.split_whitespace().count() == 1)
}

/// `/proc/PID/status`; `Groups:` can make it long, and `NSpid:` comes after it.
pub(crate) fn status_text(paths: &Paths, pid: u32) -> Option<String> {
    let b = read_bounded(&paths.proc().join(format!("{pid}/status")), 1 << 20).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

/// Unix seconds at which a process of age `ticks` started. Saturates: a broken `/proc` file must
/// not overflow.
pub(crate) fn start_secs(boot: i64, ticks: i64) -> i64 {
    boot.saturating_add(ticks / USER_HZ)
}

/// When the kernel started, in Unix seconds.
pub(crate) fn boot_time(paths: &Paths) -> Option<i64> {
    let b = read_bounded(&paths.proc().join("stat"), 4 << 20).ok()?;
    String::from_utf8_lossy(&b)
        .lines()
        .find_map(|l| l.strip_prefix("btime ")?.trim().parse().ok())
}

/// `/proc` mounted with `hidepid`: a normal user sees only their own processes, so whatever is
/// told from other ones (restart check, boot times of system services) is not known. Init always
/// exists: when this process is listed and init cannot be read, others are hidden.
pub fn processes_hidden(paths: &Paths) -> bool {
    let proc = paths.proc();
    proc.join("self/stat").exists() && read_bounded(&proc.join("1/stat"), 64 * 1024).is_err()
}

/// Children of every `runsv`, compared with the files they came from. Sorted by service.
pub fn outdated(paths: &Paths) -> Vec<Outdated> {
    let Some(boot) = boot_time(paths) else {
        return vec![];
    };
    let procs = processes(paths);
    let mut out: Vec<Outdated> = supervised(&procs)
        .filter_map(|(service, pid, p)| {
            let started = start_secs(boot, p.ticks);
            let program = programs(p)
                .into_iter()
                .find(|f| replaced(paths, f, p, started))?;
            Some(Outdated {
                service: service.to_owned(),
                pid,
                program,
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.service, a.pid).cmp(&(&b.service, b.pid)));
    out
}

fn replaced(paths: &Paths, file: &str, p: &Proc, started: i64) -> bool {
    match fs::metadata(paths.at(file)) {
        // one second of slack: start times are rounded down
        Ok(m) => m.is_file() && m.ctime() > started.saturating_add(1),
        // A missing file counts only when the process named it itself; comm is a guess.
        Err(e) => e.kind() == std::io::ErrorKind::NotFound && p.args.iter().any(|a| a == file),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    /// `age`: seconds before now (negative: after) the process started.
    fn put(root: &Path, pid: u32, parent: u32, comm: &str, cmdline: &str, age: i64) {
        let d = root.join("proc").join(pid.to_string());
        fs::create_dir_all(&d).unwrap();
        let ticks = (1_000_000 - age) * USER_HZ;
        let zeros = "0 ".repeat(17);
        fs::write(
            d.join("stat"),
            format!("{pid} ({comm}) S {parent} {zeros}{ticks} 0 0\n"),
        )
        .unwrap();
        fs::write(d.join("cmdline"), cmdline).unwrap();
    }

    #[test]
    fn finds_replaced_programs_of_supervised_processes_only() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let paths = Paths::with_env(root, Some("/home/user"), None, None);
        assert_eq!(outdated(&paths), []);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        fs::create_dir_all(root.join("proc")).unwrap();
        fs::write(
            root.join("proc/stat"),
            format!("cpu 1 2\nbtime {}\n", now - 1_000_000),
        )
        .unwrap();
        fs::create_dir_all(root.join("usr/bin")).unwrap();
        for f in ["sshd", "chronyd", "python3", "tool"] {
            fs::write(root.join("usr/bin").join(f), "").unwrap(); // replaced "now"
        }
        for (i, name) in ["sshd", "chrony", "tool", "fresh", "gone", "guess"]
            .iter()
            .enumerate()
        {
            put(
                root,
                10 + i as u32,
                1,
                "runsv",
                &format!("runsv\0{name}\0"),
                900,
            );
        }
        put(
            root,
            20,
            10,
            "sshd",
            "sshd: /usr/bin/sshd -D [listener]\0",
            500,
        );
        put(root, 21, 11, "chronyd", "chronyd\0-n\0", 500);
        put(
            root,
            22,
            12,
            "python3",
            "/usr/bin/python3\0/usr/bin/tool\0",
            500,
        );
        put(root, 23, 13, "sshd", "/usr/bin/sshd\0-D\0", -60);
        put(root, 24, 14, "x) (y", "/usr/bin/removed\0", 500);
        put(root, 25, 15, "unknown", "unknown\0", 500);
        put(root, 26, 1, "sshd", "/usr/bin/sshd\0", 500); // not supervised
        let got: Vec<_> = outdated(&paths)
            .into_iter()
            .map(|o| (o.service, o.pid, o.program))
            .collect();
        let want = [
            ("chrony", 21, "/usr/bin/chronyd"),
            ("gone", 24, "/usr/bin/removed"),
            ("sshd", 20, "/usr/bin/sshd"),
            ("tool", 22, "/usr/bin/python3"),
        ]
        .map(|(s, p, f)| (s.to_owned(), p, f.to_owned()));
        assert_eq!(got, want);
    }

    #[test]
    fn absurd_times_in_proc_do_not_overflow() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::with_env(d.path(), Some("/home/user"), None, None);
        let proc = d.path().join("proc");
        fs::create_dir_all(&proc).unwrap();
        fs::write(proc.join("stat"), format!("btime {}\n", i64::MAX)).unwrap();
        put(d.path(), 2, 1, "runsv", "runsv\0sshd\0", 0);
        put(d.path(), 3, 2, "sshd", "/usr/bin/sshd\0", 0);
        assert!(outdated(&paths).iter().all(|o| o.service == "sshd"));
    }

    #[test]
    fn hidden_processes_are_noticed_by_init() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::with_env(d.path(), Some("/home/user"), None, None);
        // no /proc at all says nothing
        assert!(!processes_hidden(&paths));
        fs::create_dir_all(d.path().join("proc/self")).unwrap();
        fs::write(d.path().join("proc/self/stat"), "7 (runkit) R 1").unwrap();
        assert!(processes_hidden(&paths));
        put(d.path(), 1, 0, "runit", "runit\0", 0);
        assert!(!processes_hidden(&paths));
    }
}
