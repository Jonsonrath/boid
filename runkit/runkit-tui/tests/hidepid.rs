//! `/proc` mounted with `hidepid`: the commands say what they cannot know.

use std::fs;
use std::process::Command;

use runkit_core::testkit::FixtureRoot;

/// What a normal user sees of `/proc` then: themself, but not init.
fn hidden_proc() -> FixtureRoot {
    let mut f = FixtureRoot::new();
    f.active_runlevel("default");
    let own = f.root().join("proc/self");
    fs::create_dir_all(&own).expect("proc/self");
    fs::write(own.join("stat"), "7 (runkit) R 1").expect("stat");
    f
}

fn runkit(f: &FixtureRoot, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_runkit"))
        .args(args)
        .arg("--root")
        .arg(f.root())
        .env_clear()
        .env("HOME", "/home/user")
        .output()
        .expect("start runkit");
    String::from_utf8(out.stdout).expect("UTF-8")
}

#[test]
fn the_commands_say_that_processes_are_hidden() {
    let f = hidden_proc();
    let doctor = runkit(&f, &["doctor"]);
    assert!(doctor.contains("is not known"), "{doctor}");
    assert!(!doctor.contains("no problems found\n"), "{doctor}");
    let boot = runkit(&f, &["boot"]);
    assert!(boot.starts_with("cannot tell"), "{boot}");
    let json = runkit(&f, &["list", "--json"]);
    assert!(json.contains("\"processes_hidden\": true"), "{json}");
}

#[test]
fn with_init_visible_nothing_is_said() {
    let f = hidden_proc();
    fs::create_dir_all(f.root().join("proc/1")).expect("proc/1");
    fs::write(f.root().join("proc/1/stat"), "1 (runit) S 0").expect("stat");
    let doctor = runkit(&f, &["doctor"]);
    assert!(doctor.contains("no problems found\n"), "{doctor}");
    assert!(!doctor.contains("hidepid"), "{doctor}");
    assert!(!runkit(&f, &["boot"]).contains("hidepid"));
    assert!(runkit(&f, &["list", "--json"]).contains("\"processes_hidden\": false"));
}
