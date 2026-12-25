//! Closing the terminal ends the TUI and cancels a running build (crossterm alone loops for ever on
//! a dead terminal). `setsid` (util-linux) gives the TUI a session of its own, as a terminal does.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use runkit_core::testkit::FixtureRoot;
use rustix::fs::{Mode, OFlags};
use rustix::process::{Pid, Signal, kill_process_group};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};

const WAIT: Duration = Duration::from_secs(10);

/// Kills what a failed test would leave behind: the TUI and the build's process group.
struct Cleanup {
    tui: Child,
    build: Option<Pid>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = self.tui.kill();
        let _ = self.tui.wait();
        if let Some(group) = self.build {
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
}

/// Reads away what the TUI draws, so it never blocks on a full terminal, until `done`.
fn drive(terminal: &mut fs::File, what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    let mut buf = [0; 4096];
    while !done() {
        assert!(Instant::now() < end, "timed out: {what}");
        while terminal.read(&mut buf).is_ok_and(|n| n > 0) {}
        sleep(Duration::from_millis(20));
    }
}

/// Drives the TUI for `time`: for steps that show nothing outside the screen.
fn settle(terminal: &mut fs::File, time: Duration) {
    let start = Instant::now();
    drive(terminal, "settle", || start.elapsed() > time);
}

/// The text of the build log below `dir`.
fn build_log(dir: &Path) -> Option<String> {
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if entry.file_type().ok()?.is_dir() {
            if let Some(text) = build_log(&path) {
                return Some(text);
            }
        } else if path.file_name()?.to_str()?.starts_with("binary-bootstrap-") {
            return fs::read_to_string(path).ok();
        }
    }
    None
}

/// Starts the TUI on a new pty through `launch`, starts a build, closes the terminal.
fn close_terminal_during_build(launch: &[&str]) {
    if rustix::process::geteuid().is_root() {
        return; // xbps-src refuses root
    }
    let mut fixture = FixtureRoot::new();
    fixture.active_runlevel("default");
    let repo = fixture.root().join("void-packages");
    fs::create_dir_all(repo.join("srcpkgs")).expect("srcpkgs");
    let script = repo.join("xbps-src");
    fs::write(
        &script,
        "#!/bin/sh\ntrap 'echo INT >\"$0.int\"; exit 130' INT\necho $$ >\"$0.pid\"\n\
         while :; do sleep 0.1; done\n",
    )
    .expect("xbps-src");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");

    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
    let master = openpt(flags).expect("openpt");
    grantpt(&master).expect("grantpt");
    unlockpt(&master).expect("unlockpt");
    let name = ptsname(&master, Vec::new()).expect("ptsname");
    let slave = rustix::fs::open(
        name.as_c_str(),
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .expect("pty slave");
    let size = Winsize {
        ws_row: 40,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(&slave, size).expect("window size");
    rustix::fs::fcntl_setfl(&master, OFlags::NONBLOCK).expect("nonblocking");
    let mut terminal = fs::File::from(master);

    let stream = || Stdio::from(slave.try_clone().expect("dup"));
    let tui = Command::new("setsid")
        .args(launch)
        .arg(env!("CARGO_BIN_EXE_runkit"))
        .arg("--root")
        .arg(fixture.root())
        .arg("--void-packages")
        .arg(&repo)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", fixture.root())
        .env("TERM", "xterm")
        .stdin(stream())
        .stdout(stream())
        .stderr(stream())
        .spawn()
        .expect("start runkit through setsid");
    drop(slave);
    let mut run = Cleanup { tui, build: None };

    // 8: the xbps-src screen; b: bootstrap; y: confirm, ignored right after the prompt opens.
    settle(&mut terminal, Duration::from_millis(500));
    terminal.write_all(b"8").expect("key");
    settle(&mut terminal, Duration::from_millis(200));
    terminal.write_all(b"b").expect("key");
    settle(&mut terminal, Duration::from_millis(700));
    terminal.write_all(b"y").expect("key");
    let pid_file = repo.join("xbps-src.pid");
    let pid = || fs::read_to_string(&pid_file).ok()?.trim().parse().ok();
    drive(&mut terminal, "the build starts", || pid().is_some());
    run.build = pid().and_then(Pid::from_raw);

    drop(terminal);
    let end = Instant::now() + WAIT;
    let status = loop {
        if let Some(status) = run.tui.try_wait().expect("wait") {
            break status;
        }
        assert!(Instant::now() < end, "runkit survived its terminal");
        sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "runkit ended with {status}");
    assert!(
        repo.join("xbps-src.int").exists(),
        "the build got no SIGINT"
    );
    let log = build_log(fixture.root()).expect("build log");
    assert!(log.contains("# result: cancelled"), "log: {log:?}");
}

/// What a closed terminal window does: SIGHUP and a dead terminal.
#[test]
fn closing_the_controlling_terminal() {
    close_terminal_during_build(&["--ctty"]);
}

/// A terminal that is not the controlling one dies without any signal.
#[test]
fn a_dead_terminal_without_sighup() {
    close_terminal_during_build(&[]);
}

/// Keys then come from `/dev/tty`.
#[test]
fn closing_the_terminal_with_redirected_input() {
    close_terminal_during_build(&["--ctty", "sh", "-c", "exec \"$0\" \"$@\" </dev/null"]);
}
