//! Random data for everything that reads what other programs write: nothing may crash, and what
//! is made for the screen holds no control characters. How cases are chosen: `random.rs`.

use std::fs;

use proptest::prelude::*;
use proptest::sample::select;

use crate::model::parse_marker;
use crate::paths::Config;
use crate::random::{run, soup};
use crate::testkit::{FakeRunner, FixtureRoot};
use crate::{describe, logs, outdated, procstate, snapshots, status, syslog, xbps_src};

const NONCE: &str = "0123456789abcdef0123456789abcdef";

fn bytes(words: &'static [&'static str]) -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => soup(words).prop_map(String::into_bytes),
        1 => proptest::collection::vec(any::<u8>(), 0..300),
    ]
}

/// What goes to a terminal or a window as it is.
fn clean(s: &str) {
    assert!(
        !s.chars().any(char::is_control),
        "control character in {s:?}"
    );
}

#[test]
fn supervise_status() {
    let input = prop_oneof![
        proptest::collection::vec(any::<u8>(), 0..40),
        any::<[u8; 20]>().prop_map(|mut b| {
            // the two checked bytes valid, so the rest is reached
            b[17] = if b[17] & 1 == 0 { b'u' } else { b'd' };
            b[19] %= 3;
            b.to_vec()
        }),
    ];
    run(input, |b| {
        if let Ok(raw) = status::parse_status(&b) {
            let state = status::classify(&raw);
            let _ = (state.pid(), state.since().map(logs::fmt_utc));
        }
    });
}

#[test]
fn privileged_status_and_markers() {
    const WORDS: &[&str] = &[
        "@@runkit 0123456789abcdef0123456789abcdef ",
        "@@runkit",
        "svc ",
        "step ",
        "warn ",
        "fail ",
        "done",
        "run: ",
        "down: ",
        "finish: ",
        "fail: ",
        "runsv not running",
        "supervise/ok: file does not exist",
        "(pid ",
        ") 1s",
        "4000000065000000000000000000010000750001",
        "ffffffffffffffffffffffffffffffffff750001",
    ];
    run(soup(WORDS), |text| {
        status::parse_privileged(&text, NONCE);
        for line in text.lines() {
            parse_marker(line, NONCE);
        }
    });
}

#[test]
fn run_scripts() {
    const WORDS: &[&str] = &[
        "#!/bin/sh\n",
        "exec ",
        "svlogd",
        "vlogger",
        "chpst",
        "env",
        "sh",
        "-t",
        "-u",
        "-tt",
        "-p",
        "2>&1",
        ">",
        "<",
        "&&",
        "||",
        "|",
        ";",
        "$HOME",
        "`x`",
        "/var/log/x",
        "*",
        "/",
        "a",
        "sshd",
        "python3",
    ];
    let fx = FixtureRoot::new();
    let paths = fx.paths();
    let dir = fx.root().join("etc/sv/x");
    fs::create_dir_all(dir.join("log")).expect("service dir");
    run((soup(WORDS), soup(WORDS)), |(main, log)| {
        fs::write(dir.join("run"), &main).expect("write run");
        fs::write(dir.join("log/run"), &log).expect("write log/run");
        logs::locate(&dir, &paths);
        logs::commands(&main);
        procstate::exec_target(&main);
        syslog::names("x", true, Some(&log), Some(main), &["sshd"]);
    });
}

#[test]
fn service_logs() {
    const WORDS: &[&str] = &[
        "@4000000065a1b2c300000000",
        "@ffffffffffffffffffffffff",
        "@7fffffffffffffff3b9ac9ff",
        "@400000000000000a00000000",
        "2026-01-02_03:04:05.00000 ",
        "text",
        "\n",
        "\r\n",
    ];
    let fx = FixtureRoot::new();
    let file = fx.root().join("var/log/current");
    let input = (bytes(WORDS), bytes(WORDS), 0..600_u64);
    run(input, |(first, more, window)| {
        fs::write(&file, &first).expect("write log");
        let (lines, mut cursor) = logs::tail(&file, window).expect("tail");
        lines.iter().for_each(|l| clean(l));
        fs::write(&file, [first, more].concat()).expect("append");
        for l in logs::follow(&file, &mut cursor).expect("follow") {
            clean(&l);
        }
    });
}

#[test]
fn system_log() {
    const WORDS: &[&str] = &[
        "2026-01-02T03:04:05.00000 ",
        "2026-01-02_03:04:05.00000 ",
        "daemon.info",
        "kern.info",
        "auth.err",
        ": ",
        "Jan  2 03:04:05 ",
        "host ",
        "sshd",
        "[12]",
        "[4294967296]",
        "[",
        "]",
        "@4000000065a1b2c300000000 ",
    ];
    let fx = FixtureRoot::new();
    let paths = fx.paths();
    let dir = paths.at("/var/log/socklog/daemon");
    fs::create_dir_all(&dir).expect("log dir");
    let filter = syslog::Filter {
        names: vec!["sshd".into()],
        pid: Some((12, "2026-01-01".into())),
    };
    let line = (soup(WORDS), soup(WORDS)).prop_map(|(head, rest)| {
        format!("2026-01-02T03:04:05.00000 daemon.info: {head}: {rest}\n").into_bytes()
    });
    run(prop_oneof![bytes(WORDS), line], |text| {
        fs::write(dir.join("current"), &text).expect("write log");
        if let Ok((lines, _)) = syslog::read(&paths, &filter) {
            lines.iter().for_each(|l| clean(l));
        }
    });
}

#[test]
fn templates_and_build_output() {
    const WORDS: &[&str] = &[
        "pkgname=",
        "version=",
        "revision=",
        "short_desc=",
        "depends=",
        "homepage=",
        "license=",
        "build_style=",
        "\"",
        "'",
        " #",
        "${version}",
        "text",
        "=> ",
        "running do-build",
        "registering ",
        "creating ",
        ".xbps",
        "ERROR:",
        "=> ERROR",
    ];
    run(soup(WORDS), |text| {
        xbps_src::parse_template(&text);
        for line in text.lines() {
            xbps_src::classify(line);
        }
    });
}

#[test]
fn own_config() {
    const WORDS: &[&str] = &[
        "poll_ms",
        "escalate",
        "user_svdirs",
        "user_available",
        "sudo",
        "doas",
        "[",
        "]",
        "{",
        "}",
        ",",
        "\"\"\"",
        "'''",
        "~/",
        "~",
        ".",
        "true",
        "1979-05-27",
        "0x",
        "1e999",
    ];
    let home = std::path::Path::new("/home/user");
    run(soup(WORDS), |text| {
        match Config::parse(&text, home) {
            // shown on the terminal as they are; line breaks are the message's own
            Err(e) => e.to_string().split(['\n', '\t']).for_each(clean),
            Ok(c) => {
                c.to_toml(home).expect("an accepted config can be saved");
            }
        }
    });
}

#[test]
fn proc_files() {
    const WORDS: &[&str] = &[
        "1 ",
        "2 ",
        "(",
        ")",
        "(runsv)",
        " S ",
        " 0",
        "runsv",
        "runsvdir",
        "svlogd",
        "\0",
        "/usr/bin/x",
        "sshd",
        "btime ",
        "-9223372036854775808",
    ];
    let numbers = select(&[i64::MIN, -1, 0, 1, 100, 1_000_000, 1 << 62, i64::MAX]);
    let stat = prop_oneof![
        soup(WORDS),
        // the shape of /proc/PID/stat, so the numbers are reached
        (select(&["1", "2", "0"][..]), numbers.clone()).prop_map(|(parent, ticks)| {
            format!("3 (x) S {parent} {}{ticks} 0\n", "0 ".repeat(17))
        }),
    ];
    let cmdline = prop_oneof![
        soup(WORDS),
        select(&["runsv\0sshd\0", "runsvdir\0/run/runit\0", "/usr/bin/x\0"][..])
            .prop_map(str::to_owned),
    ];
    let fx = FixtureRoot::new();
    let paths = fx.paths();
    for pid in ["1", "2", "3", "self"] {
        fs::create_dir_all(paths.proc().join(pid)).expect("proc dir");
    }
    fs::write(paths.proc().join("1/stat"), "1 (init) S 0 0").expect("stat");
    let input = (
        stat.clone(),
        stat,
        cmdline.clone(),
        cmdline,
        numbers,
        bytes(WORDS),
    );
    run(input, |(a, b, line_a, line_b, btime, mounts)| {
        let proc = paths.proc();
        for (pid, stat, line) in [("2", a, line_a), ("3", b, line_b)] {
            fs::write(proc.join(pid).join("stat"), stat).expect("stat");
            fs::write(proc.join(pid).join("cmdline"), line).expect("cmdline");
        }
        fs::write(proc.join("stat"), format!("btime {btime}\n")).expect("stat");
        fs::write(proc.join("self/mountinfo"), mounts).expect("mountinfo");
        crate::boot::boot(&paths);
        outdated::outdated(&paths);
        snapshots::booted_snapshot(&paths);
        let procs = outdated::processes(&paths);
        let dir = paths.at("/run/runit/runsvdir/current");
        let supervisors = procstate::Supervisors::new(&paths, &procs, &dir);
        for name in ["x", "sshd"] {
            supervisors.has(name);
            supervisors.state(name, Some(&dir));
        }
    });
}

#[test]
fn program_output() {
    const WORDS: &[&str] = &[
        "< ",
        "> ",
        "ii ",
        "name-1.2_3",
        " -> ",
        " (link)",
        ": ",
        "/etc/sv/",
        "/run",
        "{",
        "}",
        "[",
        "]",
        ",",
        "\"root\"",
        "\"number\"",
        "\"type\"",
        "\"pre\"",
        "\"userdata\"",
        "\"important\"",
        "\"yes\"",
        "1e999",
        "null",
    ];
    let input = (soup(WORDS), soup(WORDS));
    run(input, |(a, b)| {
        let _ = snapshots::parse_list(&a);
        let _ = snapshots::parse_list(&format!("{{\"root\":[{a}]}}"));
        snapshots::parse_packages(&a);
        let runner = FakeRunner::new();
        runner.push_exit(0, &a, "").push_exit(0, &b, "");
        let found = describe::all(&runner, &"xbps-query".into(), "/etc/sv".as_ref());
        for text in found.iter().flat_map(|m| m.values()) {
            clean(text);
        }
    });
}
