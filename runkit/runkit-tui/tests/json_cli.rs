//! `list --json` and `doctor --json` against their description in docs/CLI.md: scripts rely on it.
//! The described fields and values are read from the document, so the two cannot drift apart.

use std::collections::BTreeSet;
use std::os::unix::fs::{MetadataExt, symlink};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use runkit_core::testkit::FixtureRoot;
use serde_json::Value;

const DOC: &str = include_str!("../../docs/CLI.md");
const SRC: &str = include_str!("../src/cli.rs");

/// Names that JSON has to escape.
const QUOTED: &str = "say \"hi\"";
const TWO_LINES: &str = "two\nlines";

type Set = BTreeSet<String>;

/// The words in backticks on the line "- `field`: ...", not counting remarks in parentheses.
fn described(field: &str) -> Set {
    let head = format!("- `{field}`: ");
    let line = DOC
        .lines()
        .find_map(|l| l.strip_prefix(&head))
        .unwrap_or_else(|| panic!("CLI.md does not describe the values of `{field}`"));
    let plain: String = line
        .split('(')
        .enumerate()
        .map(|(i, p)| match i {
            0 => p,
            _ => p.split_once(')').map_or("", |x| x.1),
        })
        .collect();
    plain
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// The string literals of one function in cli.rs: every value it can print, including those no
/// fixture reaches. A new or renamed one has to be described.
fn printed_by(function: &str) -> Set {
    let start = SRC
        .find(&format!("\nfn {function}("))
        .unwrap_or_else(|| panic!("no fn {function} in cli.rs"));
    let body = &SRC[start..start + SRC[start..].find("\n}\n").expect("end of function")];
    body.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// A `supervise/status` of a service that has been in this state for 100 seconds.
fn status(pid: u32, paused: bool, want: u8, state: u8) -> [u8; 20] {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs()
        - 100;
    let mut b = [0; 20];
    b[..8].copy_from_slice(&(0x4000_0000_0000_000A + since).to_be_bytes());
    b[12..16].copy_from_slice(&pid.to_le_bytes());
    b[16] = u8::from(paused);
    b[17] = want;
    b[19] = state;
    b
}

fn enabled(f: &mut FixtureRoot, name: &str) {
    f.available(name);
    // relative: the OS, not `Paths`, follows the link when `supervise/ok` is opened
    let link = f.root().join("etc/runit/runsvdir/default").join(name);
    symlink(format!("../../../sv/{name}"), link).expect("enable the service");
}

/// One service per state, some with problems, and the two awkward names.
fn tree() -> FixtureRoot {
    let mut f = FixtureRoot::new();
    f.active_runlevel("default");
    for (name, st) in [
        ("running", status(100, false, b'u', 1)),
        ("paused", status(101, true, b'u', 1)),
        ("finishing", status(102, false, b'u', 2)),
        ("stopped", status(0, false, b'd', 0)),
        (QUOTED, status(103, false, b'u', 1)),
        (TWO_LINES, status(104, false, b'u', 1)),
    ] {
        enabled(&mut f, name);
        f.status(name, &st).supervisor_alive(name);
    }
    enabled(&mut f, "unsupervised");
    enabled(&mut f, "broken");
    f.status("broken", b"not a status file")
        .supervisor_alive("broken");
    enabled(&mut f, "private");
    f.status("private", &status(105, false, b'u', 1))
        .supervisor_alive("private")
        .no_perm("private");
    f.dangling("gone", "default");
    f
}

/// Runs the real program on the fixture; returns the exit status and the parsed output.
fn runkit(f: &FixtureRoot, command: &str) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_runkit"))
        .args([command, "--json", "--root"])
        .arg(f.root())
        .env_clear()
        .env("HOME", "/home/user")
        .output()
        .expect("start runkit");
    let json = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{command} --json is not JSON: {e}\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().expect("exit status"), json)
}

fn keys(v: &Value) -> Set {
    v.as_object().expect("object").keys().cloned().collect()
}

/// The JSON example of CLI.md names all fields; every printed service has exactly those.
fn check_shape(out: &Value) {
    let block = DOC
        .split_once("```json\n")
        .and_then(|(_, rest)| rest.split_once("```"))
        .expect("JSON example in CLI.md")
        .0;
    let example: Value = serde_json::from_str(block).expect("the example in CLI.md is JSON");
    assert_eq!(keys(out), keys(&example), "top level fields");
    assert_eq!(out["version"], example["version"]);
    for s in out["services"].as_array().expect("services") {
        assert_eq!(keys(s), keys(&example["services"][0]), "fields of {s}");
        assert!(s["name"].is_string(), "{s}");
        assert!(s["enabled"].is_boolean(), "{s}");
        assert!(s["restart_needed"].is_boolean(), "{s}");
        for number in ["pid", "seconds"] {
            assert!(s[number].is_null() || s[number].is_u64(), "{number}: {s}");
        }
        for field in ["scope", "state"] {
            let word = s[field].as_str().expect("a string");
            assert!(described(field).contains(word), "{field} {word:?}");
        }
        for p in s["problems"].as_array().expect("problems") {
            let word = p.as_str().expect("a string");
            assert!(described("problems").contains(word), "problem {word:?}");
        }
    }
}

fn names(out: &Value) -> Set {
    out["services"]
        .as_array()
        .expect("services")
        .iter()
        .map(|s| s["name"].as_str().expect("name").to_owned())
        .collect()
}

#[test]
fn the_values_in_the_code_are_the_described_ones() {
    assert_eq!(printed_by("state"), described("state"));
    assert_eq!(printed_by("scope"), described("scope"));
    assert_eq!(printed_by("problem_word"), described("problems"));
}

#[test]
fn list_and_doctor_match_the_description() {
    let f = tree();
    let (status, list) = runkit(&f, "list");
    assert_eq!(status, 0);
    check_shape(&list);
    assert!(names(&list).contains(QUOTED), "{:?}", names(&list));
    assert!(names(&list).contains(TWO_LINES), "{:?}", names(&list));
    let states: Set = list["services"]
        .as_array()
        .expect("services")
        .iter()
        .map(|s| s["state"].as_str().expect("state").to_owned())
        .collect();
    let mut all = described("state");
    // file modes do not stop root, so there the private service can be read
    if std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0) {
        all.remove("no-access");
    }
    assert_eq!(states, all, "the fixture shows every state");

    let (status, doctor) = runkit(&f, "doctor");
    assert_eq!(status, 1);
    check_shape(&doctor);
    assert!(names(&doctor).contains("gone"), "{:?}", names(&doctor));
}

#[test]
fn a_system_without_services_prints_an_empty_list() {
    let f = FixtureRoot::new();
    for command in ["list", "doctor"] {
        let (status, out) = runkit(&f, command);
        assert_eq!(status, 0, "{command}");
        check_shape(&out);
        assert!(names(&out).is_empty(), "{command}");
    }
}
