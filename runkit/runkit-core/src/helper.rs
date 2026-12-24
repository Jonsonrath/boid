//! The wire protocol of `runkit-helper` and the client side that runs it through pkexec
//! (SECURITY.md section 7). The request is JSON on stdin, built from the planner's [`Action`]s; the
//! reply is one JSON object per line. No path is ever sent for the helper to act on.

use std::io;
use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::exec::{Cmd, CommandRunner, audit_open, audit_write, escalator_env, unix_secs};
use crate::model::{Scope, ServiceId, display_safe, display_safe_text};
use crate::ops::{Operation, random_nonce};
use crate::paths::Paths;
use crate::snapshots;

pub const PKEXEC: &str = "/usr/bin/pkexec";
pub const HELPER: &str = "/usr/libexec/runkit-helper";
pub const POLICY: &str = "/usr/share/polkit-1/actions/io.github.jonsonrath.runkit.policy";
/// The same for snapshots: a program and polkit action of its own, so the dialog tells them apart.
pub const SNAPSHOT_HELPER: &str = "/usr/libexec/runkit-snapshot-helper";
pub const SNAPSHOT_POLICY: &str =
    "/usr/share/polkit-1/actions/io.github.jonsonrath.runkit.snapshots.policy";
pub const VERSION: u32 = 1;
/// Upper bounds the helper puts on a request.
pub const MAX_REQUEST: usize = 16 * 1024;
pub const MAX_STEPS: usize = 16;
/// Exit statuses of the helper (never 126 or 127, which mean pkexec did not run it).
pub const EXIT_REJECTED: i32 = 2;
pub const EXIT_NOT_ROOT: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SvCmd {
    Start,
    Stop,
    Restart,
    Reload,
    Once,
    Pause,
    Cont,
    /// `sv down`, then `sv kill`.
    Kill,
}

/// One privileged step, system scope only. `name` and `runlevel` are service/runlevel names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    Sv {
        name: String,
        cmd: SvCmd,
        /// Wait for a supervisor first (start right after enable).
        wait: bool,
    },
    Enable {
        name: String,
        runlevel: String,
    },
    Disable {
        name: String,
        runlevel: String,
        /// The link target the user reviewed: compared, never used as a path.
        target: String,
    },
    AdminDown {
        name: String,
        on: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub steps: Vec<Action>,
}

/// What `runkit-snapshot-helper` reads: one action.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotRequest {
    pub version: u32,
    pub action: snapshots::Action,
}

/// One line of the helper's stdout. Steps are numbered from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum Reply {
    /// The request was refused as a whole; nothing was done.
    Rejected {
        reason: String,
    },
    /// The request was accepted; written before anything is changed.
    Begin,
    Start {
        step: usize,
    },
    Ok {
        step: usize,
    },
    Warn {
        step: usize,
        text: String,
    },
    /// The step failed and later steps were not tried.
    Fail {
        step: usize,
        text: String,
    },
    /// Snapshots only: snapper's list as JSON, or the package listings to compare.
    Output {
        text: String,
    },
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperOutcome {
    Success,
    Failed {
        step: usize,
    },
    /// pkexec did not run the helper: the dialog was dismissed or authorisation was refused.
    Denied,
    /// Nothing ran for another reason.
    NotRun,
    /// Some steps may have been applied.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperReport {
    pub outcome: HelperOutcome,
    /// Steps the helper reported as done.
    pub ok: Vec<usize>,
    pub warnings: Vec<(usize, String)>,
    /// Why it failed or did not run (display-safe, may be empty).
    pub detail: String,
    /// Raw text of [`Reply::Output`].
    pub output: Option<String>,
}

impl HelperReport {
    pub fn not_run(detail: &str) -> HelperReport {
        HelperReport::new(HelperOutcome::NotRun, detail)
    }

    pub fn new(outcome: HelperOutcome, detail: &str) -> HelperReport {
        HelperReport {
            outcome,
            ok: vec![],
            warnings: vec![],
            detail: display_safe_text(detail.trim()).into_owned(),
            output: None,
        }
    }
}

/// pkexec, the helper and its policy are all installed. Without the policy pkexec would fall back
/// to its generic "run a program as root" action, so that counts as missing.
pub fn available(paths: &Paths) -> bool {
    installed(paths, HELPER, POLICY)
}

/// The same for the snapshot helper.
pub fn snapshots_available(paths: &Paths) -> bool {
    installed(paths, SNAPSHOT_HELPER, SNAPSHOT_POLICY)
}

fn installed(paths: &Paths, program: &str, policy: &str) -> bool {
    paths.root == Path::new("/")
        && [PKEXEC, program, policy]
            .iter()
            .all(|p| Path::new(p).is_file())
}

fn classify(status: Option<i32>, stdout: &[u8], stderr: &[u8]) -> HelperReport {
    let err = String::from_utf8_lossy(stderr);
    if stdout.is_empty() && matches!(status, Some(126 | 127)) {
        return HelperReport::new(HelperOutcome::Denied, &err);
    }
    let mut r = HelperReport::new(HelperOutcome::Unknown, &err);
    let (mut begun, mut done, mut failed) = (false, false, None);
    for line in String::from_utf8_lossy(stdout).lines() {
        match serde_json::from_str::<Reply>(line) {
            Ok(Reply::Rejected { reason }) if !begun => return HelperReport::not_run(&reason),
            Ok(Reply::Begin) => begun = true,
            Ok(Reply::Start { .. }) => {}
            Ok(Reply::Ok { step }) => r.ok.push(step),
            Ok(Reply::Warn { step, text }) => {
                r.warnings.push((step, display_safe(&text).into_owned()));
            }
            Ok(Reply::Fail { step, text }) => failed = Some((step, text)),
            Ok(Reply::Output { text }) => r.output = Some(text),
            Ok(Reply::Done) => done = true,
            // Truncated or foreign output: trust nothing after it.
            _ => return r,
        }
    }
    if begun && done && failed.is_none() && status == Some(0) {
        r.outcome = HelperOutcome::Success;
    } else if let (true, false, Some((step, text))) = (begun, done, failed) {
        r.outcome = HelperOutcome::Failed { step };
        r.detail = display_safe_text(&text).into_owned();
    }
    r
}

fn service_ops(ops: &[(ServiceId, Operation)]) -> serde_json::Value {
    ops.iter()
        .map(|(id, op)| {
            let scope = match &id.scope {
                Scope::System => "system",
                Scope::User { .. } => "user",
            };
            serde_json::json!({ "scope": scope, "name": id.name, "op": format!("{op:?}") })
        })
        .collect()
}

fn audit_record(
    kind: &str,
    nonce: &str,
    ops: &serde_json::Value,
    request: &str,
) -> serde_json::Value {
    serde_json::json!({
        "type": "intent",
        "ts": unix_secs(),
        "rw_version": env!("CARGO_PKG_VERSION"),
        "uid": rustix::process::getuid().as_raw(),
        "escalator": PKEXEC,
        "kind": kind,
        "nonce": nonce,
        "ops": ops,
        "request": request,
    })
}

/// Runs the reviewed steps: audit intent, `pkexec runkit-helper` with the request on stdin, audit
/// result. Blocks while the authorisation dialog is up, so never call it on a UI thread.
pub fn run(
    paths: &Paths,
    runner: &dyn CommandRunner,
    ops: &[(ServiceId, Operation)],
    steps: &[Action],
) -> HelperReport {
    let request = Request {
        version: VERSION,
        steps: steps.to_vec(),
    };
    let request = match serde_json::to_string(&request) {
        Ok(r) if steps.len() <= MAX_STEPS && r.len() <= MAX_REQUEST => r,
        _ => return HelperReport::not_run("too many steps for one request"),
    };
    launch(paths, runner, HELPER, "helper", &service_ops(ops), request)
}

/// Runs one snapshot action the same way, through `runkit-snapshot-helper`.
pub fn run_snapshots(
    paths: &Paths,
    runner: &dyn CommandRunner,
    action: &snapshots::Action,
) -> HelperReport {
    let request = SnapshotRequest {
        version: VERSION,
        action: action.clone(),
    };
    match serde_json::to_string(&request) {
        Ok(r) => launch(
            paths,
            runner,
            SNAPSHOT_HELPER,
            "snapshot-helper",
            &serde_json::json!([action.title()]),
            r,
        ),
        Err(e) => HelperReport::not_run(&e.to_string()),
    }
}

fn launch(
    paths: &Paths,
    runner: &dyn CommandRunner,
    program: &str,
    kind: &str,
    ops: &serde_json::Value,
    request: String,
) -> HelperReport {
    if paths.root != Path::new("/") {
        return HelperReport::not_run("privileged actions are disabled when --root is not /");
    }
    let nonce = random_nonce();
    let audit = audit_open(paths).and_then(|mut f| {
        audit_write(&mut f, &audit_record(kind, &nonce, ops, &request)).map(|()| f)
    });
    let mut audit = match audit {
        Ok(f) => f,
        Err(e) => {
            return HelperReport::not_run(&format!("audit log unavailable, refusing to run: {e}"));
        }
    };
    let started = Instant::now();
    let cmd = Cmd {
        // Without a graphical agent pkexec must fail, not prompt on a terminal nobody watches.
        argv: vec![
            PKEXEC.into(),
            "--disable-internal-agent".into(),
            program.into(),
        ],
        env: escalator_env(),
        stdin: Some(request.into_bytes()),
        timeout: None,
    };
    let (mut report, exit) = match runner.run(&cmd) {
        Ok(o) => (classify(o.status, &o.stdout, &o.stderr), o.status),
        Err(e) => (not_started(&e), None),
    };
    let (outcome, failed_step) = match report.outcome {
        HelperOutcome::Success => ("success", None),
        HelperOutcome::Failed { step } => ("failed", Some(step)),
        HelperOutcome::Denied => ("denied", None),
        HelperOutcome::NotRun => ("not-run", None),
        HelperOutcome::Unknown => ("unknown", None),
    };
    let result = serde_json::json!({
        "type": "result",
        "ts": unix_secs(),
        "nonce": nonce,
        "outcome": outcome,
        "failed_step": failed_step,
        "exit": exit,
        "steps_ok": report.ok,
        "warnings": report.warnings,
        "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "detail": report.detail.chars().take(2000).collect::<String>(),
    });
    if let Err(e) = audit_write(&mut audit, &result) {
        report
            .warnings
            .push((0, format!("audit result not written: {e}")));
    }
    report
}

fn not_started(e: &io::Error) -> HelperReport {
    HelperReport::not_run(&format!("could not start {PKEXEC}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(replies: &[Reply]) -> Vec<u8> {
        replies
            .iter()
            .map(|r| serde_json::to_string(r).unwrap() + "\n")
            .collect::<String>()
            .into_bytes()
    }

    #[test]
    fn outcomes() {
        use HelperOutcome::*;
        let ok = [Reply::Begin, Reply::Ok { step: 1 }, Reply::Done];
        let fail = [
            Reply::Begin,
            Reply::Ok { step: 1 },
            Reply::Fail {
                step: 2,
                text: "exists\u{1b}".into(),
            },
        ];
        let cut = [Reply::Begin, Reply::Ok { step: 1 }];
        let rejected = [Reply::Rejected {
            reason: "bad".into(),
        }];
        let table: [(Option<i32>, Vec<u8>, HelperOutcome); 10] = [
            (Some(0), lines(&ok), Success),
            (Some(10), lines(&fail), Failed { step: 2 }),
            (Some(126), vec![], Denied),
            (Some(127), vec![], Denied),
            (Some(1), vec![], Unknown),
            (None, vec![], Unknown),
            (None, lines(&cut), Unknown),
            (Some(0), lines(&cut), Unknown),
            (Some(2), lines(&rejected), NotRun),
            (Some(0), b"{\"event\":\"beg".to_vec(), Unknown),
        ];
        for (status, out, want) in table {
            let r = classify(status, &out, b"");
            assert_eq!(
                r.outcome,
                want,
                "{status:?} {}",
                String::from_utf8_lossy(&out)
            );
        }
        let r = classify(Some(10), &lines(&fail), b"");
        assert_eq!((r.ok, r.detail.as_str()), (vec![1], "exists\\x1b"));
    }

    #[test]
    fn unknown_fields_and_ops_are_refused() {
        for bad in [
            r#"{"version":1,"steps":[{"sv":{"name":"a","cmd":"start","wait":false,"x":1}}]}"#,
            r#"{"version":1,"steps":[{"enable":{"name":"a","runlevel":"d","x":1}}]}"#,
            r#"{"version":1,"steps":[{"disable":{"name":"a","runlevel":"d","target":"t","x":1}}]}"#,
            r#"{"version":1,"steps":[{"admin-down":{"name":"a","on":true,"x":1}}]}"#,
            r#"{"version":1,"steps":[{"sv":{"name":"a","cmd":"exit","wait":false}}]}"#,
            r#"{"version":1,"steps":[{"script":{"text":"rm -rf /"}}]}"#,
            r#"{"version":1,"steps":[],"x":1}"#,
        ] {
            assert!(serde_json::from_str::<Request>(bad).is_err(), "{bad}");
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod run_tests {
    use super::*;
    use crate::exec::audit_orphan_warning;
    use crate::testkit::FakeRunner;

    /// Root `/` so it runs; every state path is in a tempdir and the runner is fake.
    fn paths(dir: &Path) -> Paths {
        let mut p = Paths::with_env(dir, dir.to_str(), None, None);
        p.root = "/".into();
        p
    }

    fn steps() -> Vec<Action> {
        vec![Action::AdminDown {
            name: "foo".into(),
            on: true,
        }]
    }

    #[test]
    fn exact_command_and_audit_records() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = paths(tmp.path());
        let runner = FakeRunner::new();
        let out = "{\"event\":\"begin\"}\n{\"event\":\"fail\",\"step\":1,\"text\":\"x\"}\n";
        runner.push_exit(10, out, "");
        let r = run(&paths, &runner, &[], &steps());
        assert_eq!(r.outcome, HelperOutcome::Failed { step: 1 });
        let calls = runner.calls();
        assert_eq!(
            calls[0].argv,
            [PKEXEC, "--disable-internal-agent", HELPER].map(std::ffi::OsString::from)
        );
        assert_eq!(
            calls[0].stdin.as_deref(),
            Some(&br#"{"version":1,"steps":[{"admin-down":{"name":"foo","on":true}}]}"#[..])
        );
        assert_eq!(calls[0].timeout, None);
        let log = std::fs::read_to_string(paths.audit_log()).unwrap();
        let rec: Vec<serde_json::Value> = log
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            (&rec[0]["type"], &rec[1]["type"]),
            (&"intent".into(), &"result".into())
        );
        assert_eq!(rec[0]["nonce"], rec[1]["nonce"]);
        assert_eq!(rec[1]["outcome"], "failed");
        assert_eq!(rec[1]["failed_step"], 1);
        assert_eq!(audit_orphan_warning(&paths), None);
    }

    #[test]
    fn no_audit_log_means_no_run() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = paths(tmp.path());
        // A file where the state directory should be: fails for root too.
        std::fs::create_dir_all(paths.state_dir.parent().unwrap()).unwrap();
        std::fs::write(&paths.state_dir, "").unwrap();
        let runner = FakeRunner::new();
        let r = run(&paths, &runner, &[], &steps());
        assert_eq!(r.outcome, HelperOutcome::NotRun);
        assert!(runner.calls().is_empty());
    }
}
