//! Test builders (`FixtureRoot`, `FakeRunner`), behind the `testkit` feature.
//!
//! `FixtureRoot` builds a Void-shaped tree inside a tempdir; [`FixtureRoot::paths`] points
//! `Paths` at it. Builders panic on setup errors: they are test code and a broken fixture must
//! fail loudly. Names passed to builders are plain service names (no `/`).

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rustix::fs::{CWD, FileType, Mode, OFlags, mknodat, open};
use tempfile::TempDir;

use crate::exec::{Cmd, CommandRunner, Output};
use crate::paths::Paths;

/// Environment variable names a `Cmd` may carry (SECURITY.md §3.1, plus `SVDIR` for user scope).
pub const ENV_ALLOWLIST: &[&str] = &[
    "TERM",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "PATH",
    "SVDIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
];

/// A throwaway root filesystem. Dropping it deletes the tree and closes every held FIFO end.
pub struct FixtureRoot {
    dir: TempDir,
    /// FIFO read ends keyed by FIFO path: the fixture's "runsv is alive".
    readers: HashMap<PathBuf, OwnedFd>,
}

impl Default for FixtureRoot {
    fn default() -> Self {
        Self::new()
    }
}

impl FixtureRoot {
    /// An empty root with `/etc/sv`, `/etc/runit/runsvdir`, `/run/runit`, `/proc`, `/usr/bin`,
    /// `/var/log` and a home directory.
    pub fn new() -> FixtureRoot {
        let f = FixtureRoot {
            dir: tempfile::Builder::new()
                .prefix("runkit-fixture-")
                .tempdir()
                .expect("create fixture tempdir"),
            readers: HashMap::new(),
        };
        for d in [
            "etc/sv",
            "etc/runit/runsvdir",
            "run/runit",
            "proc",
            "usr/bin",
            "var/log",
            "home/user",
        ] {
            fs::create_dir_all(f.root().join(d)).expect("create fixture dir");
        }
        f
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// `Paths` rooted here; home, config and state live inside the root and `trusted_uid` is the
    /// current uid (fixture files are owned by the test user, not root).
    pub fn paths(&self) -> Paths {
        let home = self.root().join("home/user");
        let mut p = Paths::with_env(
            self.root(),
            home.to_str(),
            home.join(".config").to_str(),
            home.join(".local/state").to_str(),
        );
        p.trusted_uid = rustix::process::getuid().as_raw();
        p
    }

    fn svc(&self, name: &str) -> PathBuf {
        self.root().join("etc/sv").join(name)
    }

    fn rl(&self, rl: &str) -> PathBuf {
        self.root().join("etc/runit/runsvdir").join(rl)
    }

    /// The directory runsv would use for `name` (or `name/log`): follows a `supervise` symlink
    /// created by [`Self::supervise_symlink_to_run`], else a real `supervise/` dir (created).
    fn sup_dir(&self, name: &str, log: bool) -> PathBuf {
        let mut d = self.svc(name);
        if log {
            d.push("log");
            fs::create_dir_all(&d).expect("create log dir");
        }
        let sup = d.join("supervise");
        if sup.is_symlink() {
            return self
                .paths()
                .resolve(&sup)
                .unwrap_or_else(|e| panic!("supervise link of {name} dangles: {e:?}"));
        }
        fs::create_dir_all(&sup).expect("create supervise dir");
        sup
    }

    fn write_exec(path: &Path, body: &str) {
        fs::write(path, body).expect("write script");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod script");
    }

    /// `/etc/sv/<name>/run`, an executable script.
    pub fn available(&mut self, name: &str) -> &mut Self {
        let d = self.svc(name);
        fs::create_dir_all(&d).expect("create service dir");
        Self::write_exec(&d.join("run"), "#!/bin/sh\nexec sleep 1000\n");
        self
    }

    /// Enables `name` in runlevel `rl`: symlink `/etc/runit/runsvdir/<rl>/<name>` -> `/etc/sv/<name>`
    /// (absolute target, as `ln -s` does on Void).
    pub fn link(&mut self, name: &str, rl: &str) -> &mut Self {
        let d = self.rl(rl);
        fs::create_dir_all(&d).expect("create runlevel dir");
        symlink(format!("/etc/sv/{name}"), d.join(name)).expect("create link");
        self
    }

    /// Makes `rl` the active runlevel: `/var/service` -> `/run/runit/runsvdir/current` ->
    /// `/etc/runit/runsvdir/<rl>`, the Void chain. May be called again to switch.
    pub fn active_runlevel(&mut self, rl: &str) -> &mut Self {
        fs::create_dir_all(self.rl(rl)).expect("create runlevel dir");
        let cur_dir = self.root().join("run/runit/runsvdir");
        fs::create_dir_all(&cur_dir).expect("create runsvdir dir");
        let cur = cur_dir.join("current");
        let _ = fs::remove_file(&cur);
        symlink(format!("/etc/runit/runsvdir/{rl}"), &cur).expect("link current");
        let vs = self.root().join("var/service");
        if !vs.is_symlink() {
            fs::create_dir_all(self.root().join("var")).expect("create var");
            symlink("/run/runit/runsvdir/current", &vs).expect("link /var/service");
        }
        self
    }

    /// A link in `rl` whose target does not exist.
    pub fn dangling(&mut self, name: &str, rl: &str) -> &mut Self {
        let d = self.rl(rl);
        fs::create_dir_all(&d).expect("create runlevel dir");
        symlink(format!("/etc/sv/{name}-missing"), d.join(name)).expect("create dangling link");
        self
    }

    /// A real directory (with a `run`) in `rl` instead of a symlink.
    pub fn real_dir_entry(&mut self, name: &str, rl: &str) -> &mut Self {
        let d = self.rl(rl).join(name);
        fs::create_dir_all(&d).expect("create real dir entry");
        Self::write_exec(&d.join("run"), "#!/bin/sh\nexec sleep 1000\n");
        self
    }

    /// `/etc/sv/<name>/down`: runsv will not start the service by itself.
    pub fn down_file(&mut self, name: &str) -> &mut Self {
        fs::create_dir_all(self.svc(name)).expect("create service dir");
        fs::write(self.svc(name).join("down"), "").expect("write down");
        self
    }

    /// `/etc/sv/<name>/log/run`.
    pub fn log_run(&mut self, name: &str) -> &mut Self {
        let d = self.svc(name).join("log");
        fs::create_dir_all(&d).expect("create log dir");
        Self::write_exec(&d.join("run"), "#!/bin/sh\nexec svlogd -tt /var/log/x\n");
        self
    }

    /// Writes raw `supervise/status` bytes (e.g. a golden fixture) for `name`.
    pub fn status(&mut self, name: &str, bytes: &[u8]) -> &mut Self {
        fs::write(self.sup_dir(name, false).join("status"), bytes).expect("write status");
        self
    }

    /// Like [`Self::status`] for `name`'s log service (`<name>/log/supervise/status`).
    pub fn log_status(&mut self, name: &str, bytes: &[u8]) -> &mut Self {
        fs::write(self.sup_dir(name, true).join("status"), bytes).expect("write log status");
        self
    }

    fn alive(&mut self, name: &str, log: bool) {
        let ok = self.sup_dir(name, log).join("ok");
        mknodat(CWD, &ok, FileType::Fifo, Mode::from_raw_mode(0o600), 0).expect("mknod ok fifo");
        // O_RDONLY|O_NONBLOCK on a FIFO never blocks; holding it lets a writer probe succeed.
        // CLOEXEC: a concurrently spawned child must not inherit the read end and keep the FIFO open.
        let fd = open(
            &ok,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .expect("open reader");
        self.readers.insert(ok, fd);
    }

    /// `supervise/ok` FIFO whose read end the fixture holds: a writer probe succeeds until
    /// [`Self::supervisor_dies`] or drop.
    pub fn supervisor_alive(&mut self, name: &str) -> &mut Self {
        self.alive(name, false);
        self
    }

    /// Like [`Self::supervisor_alive`] for `name`'s log service.
    pub fn log_supervisor_alive(&mut self, name: &str) -> &mut Self {
        self.alive(name, true);
        self
    }

    /// Closes the read end held for `name`: a writer probe now gets ENXIO (runsv died, FIFO left behind).
    pub fn supervisor_dies(&mut self, name: &str) -> &mut Self {
        let ok = self.sup_dir(name, false).join("ok");
        self.readers.remove(&ok);
        // A concurrent fork in another test thread can briefly inherit the read end before exec,
        // so wait until no reader remains (ENXIO) instead of assuming it is gone right away.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match open(
                &ok,
                OFlags::WRONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            ) {
                Err(rustix::io::Errno::NXIO) => break,
                Ok(_) => {}
                Err(e) => panic!("probe {}: unexpected error {e}", ok.display()),
            }
            assert!(
                std::time::Instant::now() < deadline,
                "supervisor_dies({name}): FIFO {} still has a reader after 2s",
                ok.display()
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self
    }

    /// `/etc/sv/<name>/supervise` -> `/run/runit/supervise.<name>` (the packaged layout),
    /// creating the target dir. Call before `status`/`supervisor_alive`.
    pub fn supervise_symlink_to_run(&mut self, name: &str) -> &mut Self {
        fs::create_dir_all(self.svc(name)).expect("create service dir");
        fs::create_dir_all(self.root().join(format!("run/runit/supervise.{name}")))
            .expect("create supervise target");
        symlink(
            format!("/run/runit/supervise.{name}"),
            self.svc(name).join("supervise"),
        )
        .expect("link supervise");
        self
    }

    /// Mode 000 on `name`'s supervise dir: unprivileged reads fail with EACCES, as for root-owned
    /// services. Tests asserting it must skip when running as uid 0.
    pub fn no_perm(&mut self, name: &str) -> &mut Self {
        let d = self.sup_dir(name, false);
        fs::write(d.join(".denied"), "").expect("mark supervise denied");
        fs::set_permissions(d, fs::Permissions::from_mode(0o000)).expect("chmod supervise");
        self
    }

    /// Group-writable `run` (0775): fails the "trusted file" check root applies before executing.
    pub fn writable_by_group(&mut self, name: &str) -> &mut Self {
        let run = self.svc(name).join("run");
        fs::set_permissions(run, fs::Permissions::from_mode(0o775)).expect("chmod run");
        self
    }

    /// Replaces `/etc/sv/<name>/<file>` with a FIFO (a reader of it would block forever).
    pub fn fifo_instead_of(&mut self, name: &str, file: &str) -> &mut Self {
        let p = self.svc(name).join(file);
        let _ = fs::remove_file(&p);
        mknodat(CWD, &p, FileType::Fifo, Mode::from_raw_mode(0o644), 0).expect("mknod fifo");
        self
    }

    /// Creates and returns a user svdir (`<home>/.config/service`).
    pub fn user_svdir(&mut self) -> PathBuf {
        let d = self.root().join("home/user/.config/service");
        fs::create_dir_all(&d).expect("create user svdir");
        d
    }

    /// Fake `runsv <name>` of user `uid` in `/proc`, without a `runsvdir` above it.
    pub fn proc_runsv(&mut self, name: &str, uid: u32) -> &mut Self {
        let pid = 1000 + fs::read_dir(self.root().join("proc")).map_or(0, Iterator::count);
        self.process(pid as u32, 1, uid, 'S', 100, &format!("runsv {name}"))
    }

    /// Fake `/proc/<pid>` with `stat`, `cmdline` (`args` split at spaces) and a `Uid:` line.
    /// `comm` is the last part of the first argument, or of the script for a `/bin/sh` one. The
    /// directory owner stays the test user, so uid 0 is only what `status` says.
    pub fn process(
        &mut self,
        pid: u32,
        parent: u32,
        uid: u32,
        state: char,
        ticks: u64,
        args: &str,
    ) -> &mut Self {
        let d = self.root().join("proc").join(pid.to_string());
        fs::create_dir_all(&d).expect("create proc dir");
        let mut words = args.split(' ');
        let mut comm = words.next().unwrap_or_default();
        if comm == "/bin/sh" {
            comm = words.next().unwrap_or(comm);
        }
        let comm = comm.rsplit('/').next().unwrap_or_default();
        let zeros = "0 ".repeat(17);
        fs::write(
            d.join("stat"),
            format!("{pid} ({comm}) {state} {parent} {zeros}{ticks} 0 0\n"),
        )
        .expect("write proc stat");
        let cmdline = format!("{}\0", args.replace(' ', "\0"));
        fs::write(d.join("cmdline"), cmdline).expect("write cmdline");
        fs::write(
            d.join("status"),
            format!("Uid:\t{uid}\t{uid}\t{uid}\t{uid}\nNSpid:\t{pid}\n"),
        )
        .expect("write proc status");
        self
    }

    /// Replaces the `NSpid:` line of fake process `pid`: two values mean a nested PID namespace,
    /// none a kernel that does not report it.
    pub fn nspid(&mut self, pid: u32, values: &str) -> &mut Self {
        let f = self
            .root()
            .join("proc")
            .join(pid.to_string())
            .join("status");
        let s = fs::read_to_string(&f).expect("read proc status");
        let mut out: String = s
            .lines()
            .filter(|l| !l.starts_with("NSpid:"))
            .map(|l| format!("{l}\n"))
            .collect();
        if !values.is_empty() {
            out += &format!("NSpid:\t{values}\n");
        }
        fs::write(f, out).expect("write proc status");
        self
    }

    /// `/usr/bin/sv`: a script that appends its argv to a log (one arg per line, `--` after each
    /// call) and exits 0. Read it back with [`Self::sv_calls`].
    pub fn sv_stub(&mut self) -> &mut Self {
        let log = self.root().join("sv-calls.log");
        let script = format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >> '{0}'\nprintf -- '--\\n' >> '{0}'\n",
            log.display()
        );
        Self::write_exec(&self.root().join("usr/bin/sv"), &script);
        self
    }

    /// An empty executable `/usr/bin/xbps-query`: its presence enables description lookups, whose
    /// answers then come from the `FakeRunner`.
    pub fn xbps_query_stub(&mut self) -> &mut Self {
        Self::write_exec(&self.root().join("usr/bin/xbps-query"), "#!/bin/sh\n");
        self
    }

    /// Argument lists (without `argv[0]`) of every call the stub received, in order.
    pub fn sv_calls(&self) -> Vec<Vec<String>> {
        let text = fs::read_to_string(self.root().join("sv-calls.log")).unwrap_or_default();
        let mut calls = vec![];
        let mut cur = vec![];
        for l in text.lines() {
            if l == "--" {
                calls.push(std::mem::take(&mut cur));
            } else {
                cur.push(l.to_owned());
            }
        }
        calls
    }
}

/// A `CommandRunner` that records every `Cmd` and replays queued results; when the queue is
/// empty it returns a successful empty `Output`.
#[derive(Default)]
pub struct FakeRunner {
    calls: Mutex<Vec<Cmd>>,
    replies: Mutex<VecDeque<io::Result<Output>>>,
}

impl FakeRunner {
    pub fn new() -> FakeRunner {
        FakeRunner::default()
    }

    /// Queues the next reply.
    pub fn push(&self, reply: io::Result<Output>) -> &Self {
        self.replies.lock().expect("lock").push_back(reply);
        self
    }

    /// Queues a normal exit with `status`, `stdout` and `stderr`.
    pub fn push_exit(&self, status: i32, stdout: &str, stderr: &str) -> &Self {
        self.push(Ok(Output {
            status: Some(status),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            timed_out: false,
        }))
    }

    /// Every `Cmd` run so far, in order.
    pub fn calls(&self) -> Vec<Cmd> {
        self.calls.lock().expect("lock").clone()
    }

    /// Panics unless every env var of every recorded `Cmd` is in [`ENV_ALLOWLIST`].
    pub fn assert_env_allowlisted(&self) {
        for c in self.calls() {
            for (k, _) in &c.env {
                let ok = k.to_str().is_some_and(|k| ENV_ALLOWLIST.contains(&k));
                assert!(ok, "env var {k:?} not in allowlist, cmd {:?}", c.argv);
            }
        }
    }

    /// Panics if a shell appears anywhere but directly behind an escalator (`argv[0]` is
    /// `sudo`/`doas`/`pkexec` and the shell is `argv[1]`).
    pub fn assert_sh_only_behind_escalator(&self) {
        let name = |a: &OsString| Path::new(a).file_name().map(OsString::from);
        for c in self.calls() {
            let esc = c
                .argv
                .first()
                .and_then(name)
                .is_some_and(|n| ["sudo", "doas", "pkexec"].iter().any(|e| n == *e));
            for (i, a) in c.argv.iter().enumerate() {
                if name(a).is_some_and(|n| n == "sh") {
                    assert!(
                        esc && i == 1,
                        "shell at argv[{i}] not behind an escalator: {:?}",
                        c.argv
                    );
                }
            }
        }
    }
}

impl CommandRunner for FakeRunner {
    fn run(&self, cmd: &Cmd) -> io::Result<Output> {
        self.calls.lock().expect("lock").push(cmd.clone());
        self.replies
            .lock()
            .expect("lock")
            .pop_front()
            .unwrap_or_else(|| {
                Ok(Output {
                    status: Some(0),
                    stdout: vec![],
                    stderr: vec![],
                    timed_out: false,
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::io::Errno;
    use std::os::unix::fs::FileTypeExt;

    fn probe(p: &Path) -> Result<OwnedFd, Errno> {
        open(
            p,
            OFlags::WRONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
    }

    fn is_root() -> bool {
        rustix::process::getuid().is_root()
    }

    #[test]
    fn available_and_link_resolve_inside_root() {
        let mut f = FixtureRoot::new();
        f.available("a").link("a", "default");
        let p = f.paths();
        let r = p.resolve(&p.default_runlevel_dir().join("a")).unwrap();
        assert_eq!(r, p.etc_sv().join("a"));
        assert!(r.join("run").is_file());
    }

    #[test]
    fn active_runlevel_follows_chain() {
        let mut f = FixtureRoot::new();
        f.active_runlevel("single");
        assert_eq!(f.paths().active_runlevel().as_deref(), Some("single"));
        f.active_runlevel("default");
        assert_eq!(f.paths().active_runlevel().as_deref(), Some("default"));
    }

    #[test]
    fn dangling_does_not_resolve() {
        let mut f = FixtureRoot::new();
        f.dangling("x", "default");
        let p = f.paths();
        assert!(p.resolve(&p.default_runlevel_dir().join("x")).is_err());
    }

    #[test]
    fn real_dir_entry_is_not_a_symlink() {
        let mut f = FixtureRoot::new();
        f.real_dir_entry("d", "default");
        let e = f.paths().default_runlevel_dir().join("d");
        assert!(!e.is_symlink() && e.is_dir() && e.join("run").is_file());
    }

    #[test]
    fn down_file_and_log_run() {
        let mut f = FixtureRoot::new();
        f.available("a").down_file("a").log_run("a");
        let d = f.paths().etc_sv().join("a");
        assert!(d.join("down").is_file());
        let m = fs::metadata(d.join("log/run")).unwrap();
        assert_eq!(m.permissions().mode() & 0o111, 0o111);
    }

    #[test]
    fn status_roundtrips_bytes_and_log_status() {
        let mut f = FixtureRoot::new();
        f.available("a")
            .status("a", &[1, 2, 3])
            .log_status("a", &[9]);
        let d = f.paths().etc_sv().join("a");
        assert_eq!(fs::read(d.join("supervise/status")).unwrap(), [1, 2, 3]);
        assert_eq!(fs::read(d.join("log/supervise/status")).unwrap(), [9]);
    }

    #[test]
    fn supervisor_alive_then_enxio_after_reader_drops() {
        let mut f = FixtureRoot::new();
        f.available("a").supervisor_alive("a");
        let ok = f.paths().etc_sv().join("a/supervise/ok");
        assert!(fs::metadata(&ok).unwrap().file_type().is_fifo());
        assert!(probe(&ok).is_ok());
        f.supervisor_dies("a");
        assert_eq!(probe(&ok).unwrap_err(), Errno::NXIO);
    }

    #[test]
    fn fifo_without_reader_is_enxio() {
        let mut f = FixtureRoot::new();
        f.available("a").fifo_instead_of("a", "ok");
        let ok = f.paths().etc_sv().join("a/ok");
        assert_eq!(probe(&ok).unwrap_err(), Errno::NXIO);
    }

    #[test]
    fn log_supervisor_alive_is_separate() {
        let mut f = FixtureRoot::new();
        f.available("a").log_supervisor_alive("a");
        let d = f.paths().etc_sv().join("a");
        assert!(probe(&d.join("log/supervise/ok")).is_ok());
        assert!(!d.join("supervise/ok").exists());
    }

    #[test]
    fn supervise_symlink_redirects_status_and_ok() {
        let mut f = FixtureRoot::new();
        f.available("a")
            .supervise_symlink_to_run("a")
            .status("a", &[7])
            .supervisor_alive("a");
        let p = f.paths();
        assert!(p.etc_sv().join("a/supervise").is_symlink());
        let real = p.run_runit().join("supervise.a");
        assert_eq!(fs::read(real.join("status")).unwrap(), [7]);
        assert!(probe(&real.join("ok")).is_ok());
    }

    #[test]
    fn no_perm_blocks_unprivileged_reads() {
        let mut f = FixtureRoot::new();
        f.available("a").status("a", &[1]).no_perm("a");
        let p = f.paths().etc_sv().join("a/supervise");
        if !is_root() {
            let e = fs::read(p.join("status")).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        }
        // Restore so the tempdir can be removed.
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn writable_by_group_sets_mode() {
        let mut f = FixtureRoot::new();
        f.available("a").writable_by_group("a");
        let m = fs::metadata(f.paths().etc_sv().join("a/run")).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o775);
    }

    #[test]
    fn fifo_instead_of_replaces_file() {
        let mut f = FixtureRoot::new();
        f.available("a").fifo_instead_of("a", "run");
        let m = fs::symlink_metadata(f.paths().etc_sv().join("a/run")).unwrap();
        assert!(m.file_type().is_fifo());
    }

    #[test]
    fn user_svdir_exists_under_home() {
        let mut f = FixtureRoot::new();
        let d = f.user_svdir();
        assert!(d.is_dir() && d.starts_with(f.paths().home));
    }

    #[test]
    fn proc_runsv_writes_cmdline_and_unique_pids() {
        let mut f = FixtureRoot::new();
        f.proc_runsv("a", 0).proc_runsv("b", 1000);
        let mut seen: Vec<_> = fs::read_dir(f.paths().proc())
            .unwrap()
            .map(|e| fs::read(e.unwrap().path().join("cmdline")).unwrap())
            .collect();
        seen.sort();
        assert_eq!(seen, [b"runsv\0a\0".to_vec(), b"runsv\0b\0".to_vec()]);
    }

    #[test]
    fn sv_stub_logs_argv() {
        let mut f = FixtureRoot::new();
        f.sv_stub();
        let st = std::process::Command::new(f.paths().sv_bin())
            .args(["-w", "7", "down", "/x y"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .status()
            .unwrap();
        assert!(st.success());
        assert_eq!(f.sv_calls(), [["-w", "7", "down", "/x y"]]);
    }

    #[test]
    fn paths_are_inside_root_and_trusted_uid_is_current() {
        let f = FixtureRoot::new();
        let p = f.paths();
        assert!(p.home.starts_with(f.root()) && p.state_dir.starts_with(f.root()));
        assert_eq!(p.trusted_uid, rustix::process::getuid().as_raw());
    }

    fn cmd(argv: &[&str], env: &[(&str, &str)]) -> Cmd {
        Cmd {
            argv: argv.iter().map(OsString::from).collect(),
            env: env.iter().map(|(k, v)| (k.into(), v.into())).collect(),
            stdin: Some(b"s".to_vec()),
            timeout: None,
        }
    }

    #[test]
    fn fake_runner_records_and_replays_in_order() {
        let r = FakeRunner::new();
        r.push_exit(3, "o", "e").push(Err(io::Error::other("boom")));
        let a = cmd(&["sudo", "/bin/sh", "-s"], &[("PATH", "/usr/bin:/bin")]);
        let o = r.run(&a).unwrap();
        assert_eq!(
            (o.status, o.stdout, o.stderr),
            (Some(3), b"o".to_vec(), b"e".to_vec())
        );
        assert!(r.run(&a).is_err());
        assert_eq!(r.run(&a).unwrap().status, Some(0)); // queue empty: default success
        assert_eq!(r.calls().len(), 3);
        assert_eq!(r.calls()[0], a);
        r.assert_env_allowlisted();
        r.assert_sh_only_behind_escalator();
    }

    #[test]
    #[should_panic(expected = "not in allowlist")]
    fn fake_runner_rejects_foreign_env() {
        let r = FakeRunner::new();
        r.run(&cmd(&["/usr/bin/sv"], &[("HOME", "/root")])).unwrap();
        r.assert_env_allowlisted();
    }

    #[test]
    #[should_panic(expected = "not behind an escalator")]
    fn fake_runner_rejects_bare_sh() {
        let r = FakeRunner::new();
        r.run(&cmd(&["/bin/sh", "-c", "x"], &[])).unwrap();
        r.assert_sh_only_behind_escalator();
    }
}
