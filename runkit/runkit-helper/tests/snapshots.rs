//! The snapshot helper against a temp root and a recorded runner: snapper itself never runs here.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use runkit_core::Paths;
use runkit_core::helper::Reply;
use runkit_core::testkit::FakeRunner;
use runkit_helper::snapshots::run;
use tempfile::TempDir;

const LIST: &str = "number,date\n0,\n7,2026-12-22 01:02:03\n";
const REF: &str = r#"{"number":7,"date":"2026-12-22 01:02:03"}"#;

fn tree() -> (TempDir, Paths) {
    let tmp = TempDir::new().unwrap();
    let mut paths = Paths::with_env(tmp.path(), None, None, None);
    paths.trusted_uid = rustix::process::getuid().as_raw();
    fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o755)).unwrap();
    for (f, m) in [
        ("usr/bin/snapper", 0o755),
        ("usr/bin/xbps-query", 0o755),
        ("etc/snapper/configs/root", 0o640),
        ("usr/local/sbin/void-boot-sync", 0o755),
    ] {
        let p = tmp.path().join(f);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, "").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(m)).unwrap();
        for d in p.ancestors().skip(1).take_while(|d| *d != tmp.path()) {
            fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    (tmp, paths)
}

fn call(paths: &Paths, runner: &FakeRunner, action: &str) -> (i32, Vec<Reply>) {
    let mut out = vec![];
    let input = format!(r#"{{"version":1,"action":{action}}}"#);
    let code = run(paths, runner, input.as_bytes(), &mut out);
    let text = String::from_utf8(out).unwrap();
    let replies = text.lines().map(|l| serde_json::from_str(l).unwrap());
    (code, replies.collect())
}

/// The arguments of every program run, joined by `|`, without the root directory.
fn argv(tmp: &TempDir, runner: &FakeRunner) -> Vec<String> {
    let root = tmp.path().to_str().unwrap();
    let join = |c: &runkit_core::Cmd| {
        let a: Vec<_> = c.argv.iter().map(|a| a.to_string_lossy()).collect();
        a.join("|").replacen(root, "", 1)
    };
    runner.calls().iter().map(join).collect()
}

#[test]
fn bad_requests_run_nothing() {
    let (_tmp, paths) = tree();
    for a in [
        r#"{"create":{"description":"a'; reboot; '","important":false}}"#.to_owned(),
        r#"{"create":{"description":"--config=x","important":false}}"#.into(),
        r#"{"create":{"description":"","important":false}}"#.into(),
        r#"{"create":{"description":"a","important":false,"x":1}}"#.into(),
        r#"{"delete":{"number":0,"date":"2026-12-22 01:02:03"}}"#.into(),
        r#"{"delete":{"number":7,"date":"7..9"}}"#.into(),
        r#"{"delete":{"number":"7-9","date":"2026-12-22 01:02:03"}}"#.into(),
        format!(r#"{{"rollback":{REF}}}"#),
        format!(r#"{{"files":{REF}}}"#),
        "\"nonsense\"".into(),
    ] {
        let runner = FakeRunner::new();
        let (code, r) = call(&paths, &runner, &a);
        assert_eq!(code, 2, "{a}");
        assert!(matches!(r[..], [Reply::Rejected { .. }]), "{r:?}");
        assert!(runner.calls().is_empty(), "{a}");
    }
}

#[test]
fn create_refreshes_the_boot_menu_and_returns_the_list() {
    let (tmp, paths) = tree();
    let runner = FakeRunner::new();
    runner.push_exit(0, "", "");
    runner.push_exit(1, "", "no space");
    runner.push_exit(0, "{\"root\":[]}", "");
    let a = r#"{"create":{"description":"before the upgrade","important":true}}"#;
    let (code, r) = call(&paths, &runner, a);
    assert_eq!(code, 0, "{r:?}");
    let s = "/usr/bin/snapper|--no-dbus|--iso";
    assert_eq!(
        argv(&tmp, &runner),
        [
            format!(
                "{s}|-c|root|create|-t|single|-c|number|-u|important=yes|-d|before the upgrade"
            ),
            "/usr/local/sbin/void-boot-sync|-q".into(),
            format!("{s}|--jsonout|-c|root|list|--disable-used-space"),
        ]
    );
    // The snapshot exists, so the failed boot menu is only a warning.
    assert!(matches!(&r[2], Reply::Warn { text, .. } if text.contains("no space")));
    assert!(matches!(&r[3], Reply::Output { text } if text.starts_with('{')));
    assert_eq!(r[4], Reply::Done);
    runner.assert_env_allowlisted();
}

#[test]
fn a_reused_number_is_not_deleted() {
    let (tmp, paths) = tree();
    let runner = FakeRunner::new();
    runner.push_exit(0, "number,date\n7,2026-12-22 09:09:09\n", "");
    let (code, r) = call(&paths, &runner, &format!(r#"{{"delete":{REF}}}"#));
    assert_eq!((code, runner.calls().len()), (10, 1));
    assert!(
        matches!(r.last(), Some(Reply::Fail { text, .. }) if text.contains("nothing was done"))
    );
    let runner = FakeRunner::new();
    for _ in 0..4 {
        runner.push_exit(0, LIST, "");
    }
    assert_eq!(
        call(&paths, &runner, &format!(r#"{{"delete":{REF}}}"#)).0,
        0
    );
    assert!(argv(&tmp, &runner)[1].ends_with("|-c|root|delete|7"));
}

#[test]
fn packages_are_marked_for_the_comparison() {
    let (tmp, paths) = tree();
    let runner = FakeRunner::new();
    runner.push_exit(0, LIST, "");
    runner.push_exit(0, "ii bash-5.2_1  shell\n", "");
    runner.push_exit(0, "ii bash-5.3_1  shell\n", "");
    let (code, r) = call(&paths, &runner, &format!(r#"{{"packages":{REF}}}"#));
    assert_eq!(code, 0, "{r:?}");
    assert!(argv(&tmp, &runner)[1].ends_with("xbps-query|-r|/.snapshots/7/snapshot|-l"));
    let Reply::Output { text } = &r[2] else {
        panic!("{r:?}")
    };
    assert_eq!(runkit_core::snapshots::parse_packages(text).len(), 1);
}

#[test]
fn programs_and_config_others_can_write_are_refused() {
    for f in ["usr/bin/snapper", "etc/snapper/configs/root", "usr/bin"] {
        let (tmp, paths) = tree();
        fs::set_permissions(tmp.path().join(f), fs::Permissions::from_mode(0o777)).unwrap();
        let runner = FakeRunner::new();
        let a = r#"{"create":{"description":"x","important":false}}"#;
        let (code, r) = call(&paths, &runner, a);
        assert_eq!(code, 10, "{f}");
        assert!(matches!(r.last(), Some(Reply::Fail { text, .. }) if text.contains("untrusted")));
        assert!(runner.calls().is_empty(), "{f}");
    }
}
