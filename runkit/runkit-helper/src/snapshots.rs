//! What `runkit-snapshot-helper` does: list, create, describe, mark, delete and compare the
//! packages of snapper snapshots of `/`. Rolling back stays in the terminal UI. Programs get an
//! argument list, never a shell; the request is checked here again, whatever the GUI checked.

use std::ffi::OsString;
use std::io::Write;
use std::time::Duration;

use runkit_core::helper::{EXIT_REJECTED, MAX_REQUEST, Reply, SnapshotRequest, VERSION};
use runkit_core::snapshots::{Action, BOOT_SYNC, CONFIG, Ref, SNAPPER, TOOL_PATH};
use runkit_core::{Cmd, CommandRunner, Paths, display_safe};

use crate::{EXIT_OK, EXIT_STEP_FAILED, Helper, reply};

const XBPS_QUERY: &str = "/usr/bin/xbps-query";
/// Deleting a large snapshot and rewriting the boot menu are slow on a busy disk.
const TIMEOUT: Duration = Duration::from_secs(120);

fn parse(input: &[u8]) -> Result<Action, String> {
    if input.len() > MAX_REQUEST {
        return Err("request too large".into());
    }
    let req: SnapshotRequest =
        serde_json::from_slice(input).map_err(|e| format!("bad request: {e}"))?;
    if req.version != VERSION {
        return Err("unsupported request version: update runkit".into());
    }
    if matches!(req.action, Action::Rollback(_) | Action::Files(_)) {
        return Err("only the terminal UI does this".into());
    }
    req.action.check()?;
    Ok(req.action)
}

/// Runs the action in `input`, writing replies to `out`; returns the exit status.
pub fn run(paths: &Paths, runner: &dyn CommandRunner, input: &[u8], out: &mut dyn Write) -> i32 {
    let action = match parse(input) {
        Ok(a) => a,
        Err(reason) => {
            reply(out, &Reply::Rejected { reason });
            return EXIT_REJECTED;
        }
    };
    // Act only if the caller can be told what happens.
    if !reply(out, &Reply::Begin) {
        return EXIT_REJECTED;
    }
    let helper = Helper { paths, runner };
    if let Err(text) = helper.snapshot(&action) {
        let text = display_safe(&text).into_owned();
        reply(out, &Reply::Fail { step: 1, text });
        return EXIT_STEP_FAILED;
    }
    reply(out, &Reply::Ok { step: 1 });
    // The action is done: what fails from here on is a warning.
    if !action.read_only()
        && paths.at(BOOT_SYNC).is_file()
        && let Err(e) = helper.tool(BOOT_SYNC, &["-q"])
    {
        let text = format!("the boot menu was not updated: {}", display_safe(&e));
        reply(out, &Reply::Warn { step: 1, text });
    }
    let output = match &action {
        Action::Packages(at) => helper.packages(at),
        _ => helper.list(),
    };
    match output {
        Ok(text) => reply(out, &Reply::Output { text }),
        Err(e) => {
            let text = display_safe(&e).into_owned();
            reply(out, &Reply::Warn { step: 1, text })
        }
    };
    reply(out, &Reply::Done);
    EXIT_OK
}

impl Helper<'_> {
    /// Runs a trusted program with a cleared environment; its stdout, or why it failed.
    fn tool(&self, program: &str, args: &[&str]) -> Result<String, String> {
        self.walk(program.trim_start_matches('/'))?;
        let mut argv: Vec<OsString> = vec![self.paths.at(program).into()];
        argv.extend(args.iter().map(OsString::from));
        let path = TOOL_PATH.trim_start_matches("PATH=");
        let o = self
            .runner
            .run(&Cmd {
                argv,
                env: vec![("PATH".into(), path.into())],
                stdin: None,
                timeout: Some(TIMEOUT),
            })
            .map_err(|e| format!("cannot run {program}: {e}"))?;
        if o.timed_out {
            return Err(format!("{program} did not finish in time"));
        }
        if o.status != Some(0) {
            let err = String::from_utf8_lossy(&o.stderr);
            return Err(format!("{program} failed: {}", err.trim()));
        }
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    }

    fn snapper(&self, args: &[&str]) -> Result<String, String> {
        self.walk(CONFIG.trim_start_matches('/'))?;
        let mut all = vec!["--no-dbus", "--iso"];
        all.extend(args);
        self.tool(SNAPPER, &all)
    }

    fn list(&self) -> Result<String, String> {
        self.snapper(&["--jsonout", "-c", "root", "list", "--disable-used-space"])
    }

    /// snapper gives the number of a deleted snapshot out again: is it still the one shown?
    fn unchanged(&self, at: &Ref) -> Result<(), String> {
        let all = self.snapper(&["--csvout", "-c", "root", "list", "--columns", "number,date"])?;
        let want = format!("{},{}", at.number, at.date);
        if all.lines().any(|l| l == want) {
            Ok(())
        } else {
            Err("the snapshot changed since the list was loaded; nothing was done".into())
        }
    }

    fn snapshot(&self, action: &Action) -> Result<(), String> {
        if let Some(at) = action.at() {
            self.unchanged(at)?;
        }
        let number = action.at().map_or(0, |a| a.number).to_string();
        let args: Vec<&str> = match action {
            Action::List | Action::Packages(_) => return Ok(()),
            Action::Create {
                description,
                important,
            } => {
                let mut v = vec!["create", "-t", "single", "-c", "number"];
                if *important {
                    v.extend(["-u", "important=yes"]);
                }
                v.extend(["-d", description]);
                v
            }
            Action::Describe { description, .. } => vec!["modify", "-d", description, &number],
            Action::SetImportant { important, .. } => {
                let flag = if *important {
                    "important=yes"
                } else {
                    "important="
                };
                vec!["modify", "-u", flag, &number]
            }
            Action::Delete(_) => vec!["delete", &number],
            // `parse` refuses these
            Action::Files(_) | Action::Rollback(_) => return Err("not supported".into()),
        };
        self.snapper(&[&["-c", "root"], &args[..]].concat())
            .map(drop)
    }

    /// Both package lists, marked as `parse_packages` expects them.
    fn packages(&self, at: &Ref) -> Result<String, String> {
        let root = format!("/.snapshots/{}/snapshot", at.number);
        let old = self.tool(XBPS_QUERY, &["-r", &root, "-l"])?;
        let new = self.tool(XBPS_QUERY, &["-l"])?;
        let old = old.lines().map(|l| format!("< {l}\n"));
        Ok(old.chain(new.lines().map(|l| format!("> {l}\n"))).collect())
    }
}
