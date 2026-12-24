//! Package descriptions of system services via `xbps-query` (Void only).
//!
//! One `xbps-query -o '/etc/sv/*/run'` names the owning packages and one `xbps-query -l` their
//! one-line descriptions (about 70 ms together; two calls per service took seconds). Both work
//! without root. No shell, cleared environment, short timeout.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use crate::exec::{Cmd, CommandRunner};
use crate::model::display_safe;
use crate::paths::Paths;

const TIMEOUT: Duration = Duration::from_secs(5);
const DESC_MAX: usize = 200;

/// `<root>/usr/bin/xbps-query` when it is a regular file (absent on non-Void or in a test root).
pub(crate) fn xbps_query(paths: &Paths) -> Option<OsString> {
    let p = paths.at("/usr/bin/xbps-query");
    std::fs::metadata(&p)
        .is_ok_and(|m| m.is_file())
        .then(|| p.into_os_string())
}

/// Stdout of a successful run, `None` on failure or time-out.
fn stdout(runner: &dyn CommandRunner, bin: &OsString, args: &[&str]) -> Option<String> {
    let mut argv = vec![bin.clone()];
    argv.extend(args.iter().map(OsString::from));
    let cmd = Cmd {
        argv,
        env: vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
        stdin: None,
        timeout: Some(TIMEOUT),
    };
    runner
        .run(&cmd)
        .ok()
        .filter(|o| o.status == Some(0) && !o.timed_out)
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// The package descriptions of the services in `etc_sv`, by service name: display-safe and
/// capped. Admin-made services are not in it. `None` when `xbps-query` failed.
pub(crate) fn all(
    runner: &dyn CommandRunner,
    bin: &OsString,
    etc_sv: &Path,
) -> Option<HashMap<String, String>> {
    let pattern = format!("{}/*/run", etc_sv.display());
    // `pkgver: /etc/sv/NAME/run (kind)`; `*` also matches `NAME/log`
    let owned = stdout(runner, bin, &["-o", &pattern])?;
    let owners = owned.lines().filter_map(|l| {
        let (pkg, rest) = l.split_once(": ")?;
        let path = rest.split(" (").next()?.split(" -> ").next()?;
        let mut parts = path.rsplit('/');
        let (run, name, sv) = (parts.next()?, parts.next()?, parts.next()?);
        (run == "run" && sv == "sv").then_some((name, pkg))
    });
    // `ii pkgver  short description`, not cut when stdout is a pipe
    let listed = stdout(runner, bin, &["-l"])?;
    let descs: HashMap<&str, &str> = listed
        .lines()
        .filter_map(|l| {
            let (_state, rest) = l.split_once(' ')?;
            let (pkg, desc) = rest.split_once(' ')?;
            Some((pkg, desc.trim()))
        })
        .collect();
    let found = owners
        .filter_map(|(name, pkg)| {
            let t: String = display_safe(descs.get(pkg)?)
                .chars()
                .take(DESC_MAX)
                .collect();
            (!t.is_empty()).then(|| (name.to_owned(), t))
        })
        .collect();
    Some(found)
}
