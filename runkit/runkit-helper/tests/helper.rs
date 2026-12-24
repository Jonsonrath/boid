//! The helper against temp trees: the root is a tempdir and the trusted uid is the test's own.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use runkit_core::Paths;
use runkit_core::helper::Reply;
use runkit_core::testkit::FakeRunner;
use runkit_helper::run;
use tempfile::TempDir;

const RL: &str = "etc/runit/runsvdir/default";

struct Tree {
    tmp: TempDir,
    paths: Paths,
    runner: FakeRunner,
}

fn mode(p: &Path, m: u32) {
    fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
}

impl Tree {
    fn new() -> Tree {
        let tmp = TempDir::new().unwrap();
        let mut paths = Paths::with_env(tmp.path(), None, None, None);
        paths.trusted_uid = rustix::process::getuid().as_raw();
        let t = Tree {
            tmp,
            paths,
            runner: FakeRunner::new(),
        };
        mode(t.tmp.path(), 0o755);
        t.mkdir(RL);
        t.mkdir("etc/sv");
        t.mkdir("var");
        t.mkdir("outside");
        symlink("../etc/runit/runsvdir/default", t.p("var/service")).unwrap();
        t.service("foo");
        t
    }

    fn p(&self, rel: &str) -> std::path::PathBuf {
        self.tmp.path().join(rel)
    }

    fn mkdir(&self, rel: &str) {
        let mut cur = self.tmp.path().to_path_buf();
        for c in Path::new(rel) {
            cur.push(c);
            if !cur.is_dir() {
                fs::create_dir(&cur).unwrap();
                mode(&cur, 0o755);
            }
        }
    }

    fn file(&self, rel: &str, m: u32) {
        fs::write(self.p(rel), "#!/bin/sh\n").unwrap();
        mode(&self.p(rel), m);
    }

    fn service(&self, name: &str) {
        self.mkdir(&format!("etc/sv/{name}/log"));
        self.file(&format!("etc/sv/{name}/run"), 0o755);
        self.file(&format!("etc/sv/{name}/log/run"), 0o755);
    }

    fn call(&self, steps: &str) -> (i32, Vec<Reply>) {
        self.raw(format!(r#"{{"version":1,"steps":[{steps}]}}"#).as_bytes())
    }

    fn raw(&self, input: &[u8]) -> (i32, Vec<Reply>) {
        let mut out = vec![];
        let code = run(&self.paths, &self.runner, input, &mut out);
        let replies = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        (code, replies)
    }

    fn sv_answers(&self, status: i32, stdout: &str) {
        self.runner.push_exit(status, stdout, "");
    }

    fn fails(&self, steps: &str, part: &str) {
        let (code, r) = self.call(steps);
        assert_eq!(code, 10, "{r:?}");
        assert!(
            matches!(r.last(), Some(Reply::Fail { text, .. }) if text.contains(part)),
            "{part}: {r:?}"
        );
    }
}

fn enable(n: &str) -> String {
    format!(r#"{{"enable":{{"name":"{n}","runlevel":"default"}}}}"#)
}

fn disable(n: &str, target: &str) -> String {
    format!(r#"{{"disable":{{"name":"{n}","runlevel":"default","target":"{target}"}}}}"#)
}

fn sv(n: &str, cmd: &str) -> String {
    format!(r#"{{"sv":{{"name":"{n}","cmd":"{cmd}","wait":false}}}}"#)
}

fn down(n: &str, on: bool) -> String {
    format!(r#"{{"admin-down":{{"name":"{n}","on":{on}}}}}"#)
}

#[test]
fn bad_requests_change_nothing() {
    let t = Tree::new();
    let long = "a".repeat(256);
    let many = vec![enable("foo"); 17].join(",");
    let mut cases: Vec<String> = ["..", ".", "-x", "a/b", "../../etc", "a b", "a;b", "", &long]
        .iter()
        .map(|n| format!("{},{}", enable("foo"), enable(n)))
        .collect();
    cases.push(r#"{"enable":{"name":"foo","runlevel":"../sv"}}"#.into());
    cases.push(disable("foo", &"x".repeat(5000)));
    cases.push(many);
    cases.push(String::new());
    for steps in cases {
        let (code, r) = t.call(&steps);
        assert_eq!(code, 2, "{steps}");
        assert!(matches!(r[..], [Reply::Rejected { .. }]), "{r:?}");
    }
    for raw in [
        &b"not json"[..],
        &[b' '; 20_000],
        br#"{"version":2,"steps":[]}"#,
    ] {
        assert_eq!(t.raw(raw).0, 2);
    }
    assert!(!t.p(&format!("{RL}/foo")).exists() && t.runner.calls().is_empty());
}

#[test]
fn enable_then_disable() {
    let t = Tree::new();
    let (code, r) = t.call(&enable("foo"));
    assert_eq!((code, r.last()), (0, Some(&Reply::Done)), "{r:?}");
    let link = t.p(&format!("{RL}/foo"));
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("/etc/sv/foo"));
    t.fails(&enable("foo"), "already exists");
    t.fails(&disable("foo", "/etc/sv/other"), "changed");
    assert!(link.is_symlink());
    assert_eq!(t.call(&disable("foo", "/etc/sv/foo")).0, 0);
    assert!(!link.is_symlink());
    t.fails(&disable("foo", "/etc/sv/foo"), "not a symlink");
}

#[test]
fn partial_failure_stops_the_batch() {
    let t = Tree::new();
    t.service("bar");
    let steps = [enable("foo"), enable("missing"), enable("bar")].join(",");
    let (code, r) = t.call(&steps);
    assert_eq!(code, 10);
    assert!(r.contains(&Reply::Ok { step: 1 }));
    assert!(
        matches!(r.last(), Some(Reply::Fail { step: 2, .. })),
        "{r:?}"
    );
    assert!(!t.p(&format!("{RL}/bar")).is_symlink());
}

#[test]
fn untrusted_trees_are_refused() {
    // Writable exec files, directories and ancestors; dangling and escaping links.
    type Break = fn(&Tree);
    let cases: [(&str, Break); 10] = [
        ("run", |t| mode(&t.p("etc/sv/foo/run"), 0o775)),
        ("log/run", |t| mode(&t.p("etc/sv/foo/log/run"), 0o757)),
        ("check", |t| t.file("etc/sv/foo/check", 0o777)),
        ("unit", |t| mode(&t.p("etc/sv/foo"), 0o775)),
        ("ancestor", |t| mode(&t.p("etc"), 0o775)),
        ("control", |t| {
            t.mkdir("etc/sv/foo/control");
            t.file("etc/sv/foo/control/t", 0o775);
        }),
        ("dangling finish", |t| {
            symlink("/nowhere", t.p("etc/sv/foo/finish")).unwrap();
        }),
        ("link through a writable dir", |t| {
            mode(&t.p("outside"), 0o777);
            t.file("outside/real", 0o755);
            symlink("../../../outside/real", t.p("etc/sv/foo/finish")).unwrap();
        }),
        ("link above the root", |t| {
            symlink("../../../../../../x", t.p("etc/sv/foo/finish")).unwrap();
        }),
        ("unit is a link", |t| {
            fs::rename(t.p("etc/sv/foo"), t.p("outside/foo")).unwrap();
            symlink("/outside/foo", t.p("etc/sv/foo")).unwrap();
        }),
    ];
    for (what, broken) in cases {
        let t = Tree::new();
        broken(&t);
        let (code, r) = t.call(&enable("foo"));
        assert_eq!(code, 10, "{what}: {r:?}");
        assert!(!t.p(&format!("{RL}/foo")).is_symlink(), "{what}");
    }
}

#[test]
fn a_different_owner_is_untrusted() {
    let mut t = Tree::new();
    t.paths.trusted_uid += 1;
    t.fails(&enable("foo"), "untrusted");
}

#[test]
fn a_link_into_a_trusted_place_is_followed() {
    let t = Tree::new();
    t.file("outside/logger", 0o755);
    fs::remove_file(t.p("etc/sv/foo/log/run")).unwrap();
    symlink("/outside/logger", t.p("etc/sv/foo/log/run")).unwrap();
    assert_eq!(t.call(&enable("foo")).0, 0);
}

#[test]
fn admin_down() {
    let t = Tree::new();
    let file = t.p("etc/sv/foo/down");
    t.fails(&down("foo", false), "not a regular file");
    assert_eq!(t.call(&down("foo", true)).0, 0);
    assert!(file.is_file());
    t.fails(&down("foo", true), "create down");
    assert_eq!(t.call(&down("foo", false)).0, 0);
    assert!(!file.exists());
    // A planted link is neither followed nor removed.
    symlink(t.p("outside/target"), &file).unwrap();
    t.fails(&down("foo", true), "create down");
    t.fails(&down("foo", false), "not a regular file");
    assert!(file.is_symlink() && !t.p("outside/target").exists());
}

#[test]
fn sv_runs_on_the_checked_directory_with_a_cleared_environment() {
    let t = Tree::new();
    symlink("/etc/sv/foo", t.p(&format!("{RL}/foo"))).unwrap();
    t.sv_answers(0, "ok: down");
    t.sv_answers(0, "");
    assert_eq!(t.call(&sv("foo", "kill")).0, 0);
    let calls = t.runner.calls();
    let args: Vec<_> = calls.iter().map(|c| c.argv[3].clone()).collect();
    assert_eq!(args, ["down", "kill"]);
    let c = &calls[0];
    assert_eq!(c.argv[0], t.paths.sv_bin().into_os_string());
    assert_eq!(c.argv[1..3], ["-w", "7"]);
    let target = c.argv[4].to_str().unwrap();
    assert!(
        target.starts_with("/proc/") && target.ends_with("/foo"),
        "{target}"
    );
    assert_eq!(c.env, [("PATH".into(), "/usr/bin:/bin".into())]);
    assert!(c.timeout.is_some() && c.stdin.is_none());
}

#[test]
fn sv_timeout_warns_and_other_failures_stop() {
    let t = Tree::new();
    t.sv_answers(1, "timeout: run: x: (pid 1)");
    t.sv_answers(1, "fail: x: unable to change to service directory");
    let steps = [sv("foo", "stop"), sv("foo", "restart"), sv("foo", "stop")].join(",");
    let (code, r) = t.call(&steps);
    assert_eq!(code, 10, "{r:?}");
    assert!(matches!(r[2], Reply::Warn { step: 1, .. }), "{r:?}");
    assert_eq!(r[3], Reply::Ok { step: 1 });
    assert!(
        matches!(r.last(), Some(Reply::Fail { step: 2, .. })),
        "{r:?}"
    );
    assert_eq!(t.runner.calls().len(), 2);
}

#[test]
fn an_untrusted_service_can_be_stopped_but_not_started() {
    let t = Tree::new();
    mode(&t.p("etc/sv/foo/run"), 0o777);
    t.sv_answers(0, "ok");
    assert_eq!(t.call(&sv("foo", "stop")).0, 0);
    for cmd in ["start", "restart", "once"] {
        t.fails(&sv("foo", cmd), "untrusted");
    }
    assert_eq!(t.runner.calls().len(), 1);
}

#[test]
fn start_after_enable_waits_for_the_supervisor() {
    let t = Tree::new();
    t.sv_answers(1, "warning: unable to open supervise/ok");
    t.sv_answers(0, "run");
    t.sv_answers(0, "ok");
    let start = r#"{"sv":{"name":"foo","cmd":"start","wait":true}}"#;
    let (code, r) = t.call(&format!("{},{start}", enable("foo")));
    assert_eq!(code, 0, "{r:?}");
    let calls = t.runner.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].argv[1], "status");
}
