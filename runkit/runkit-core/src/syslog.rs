//! The system log (socklog-void) for services that have no log of their own.
//!
//! Anyone on the machine can write to it, under any program name. Files are opened as in
//! [`logs`](crate::logs): no links, regular files only, read to a limit.

use std::io::ErrorKind;
use std::path::PathBuf;

use crate::logs::{self, Cursor};
use crate::model::display_safe;
use crate::paths::Paths;

/// socklog-void's `everything` excludes auth and authpriv; those are only in `secure`.
const DIRS: [&str; 2] = ["everything", "secure"];
/// Bytes read per directory when the log is opened, `current` first, then rotated files.
const DIR_BYTES: u64 = 4 * 1024 * 1024;
/// Matching lines kept from that.
const KEEP: usize = 2000;
/// Length of `2026-01-02_03:04:05.12345`.
const STAMP: usize = 25;

/// Why the system log cannot be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Trouble {
    NotFound,
    Denied,
}

/// Which lines belong to a service.
#[derive(Debug, Clone, Default)]
pub(crate) struct Filter {
    /// Program names, compared whole and ignoring ASCII case.
    pub names: Vec<String>,
    /// The running process and its start time (`fmt_utc`): pids are reused, so older lines with
    /// this pid are not its own.
    pub pid: Option<(u32, String)>,
}

/// The names a service's lines carry. `others` are the names, programs and `vlogger -t` names of
/// the other enabled services: a name shared with one of them is dropped.
pub(crate) fn names(
    service: &str,
    system: bool,
    tag: Option<&str>,
    run: Option<String>,
    others: &[&str],
) -> Vec<String> {
    let shared = |n: &str| others.iter().any(|o| o.eq_ignore_ascii_case(n));
    let mut out: Vec<String> = tag
        .filter(|t| !t.contains(['$', '`']) && !shared(t))
        .map(str::to_owned)
        .into_iter()
        .collect();
    // A user's service would otherwise take the lines of the system service of the same name.
    if system {
        let program = run
            .as_deref()
            .and_then(crate::procstate::exec_target)
            .filter(|p| !not_a_name(p))
            .unwrap_or(service);
        if !shared(program) && !out.iter().any(|n| n.eq_ignore_ascii_case(program)) {
            out.push(program.to_owned());
        }
    }
    let has = |out: &[String], n| out.iter().any(|o| o == n);
    // OpenSSH's children are separate programs; cronie calls itself by the name it was run as.
    let mut aliases = Vec::new();
    if has(&out, "sshd") {
        aliases.extend(["sshd-session", "sshd-auth"]);
    }
    if has(&out, "cronie-crond") {
        aliases.push("crond");
    }
    out.extend(
        aliases
            .into_iter()
            .filter(|a| !shared(a))
            .map(str::to_owned),
    );
    out
}

/// An interpreter runs a script of another name, and a wrapper another program, often as
/// another user: its own lines are everybody's.
fn not_a_name(p: &str) -> bool {
    const INTERPRETERS: [&str; 7] = ["python", "perl", "ruby", "node", "java", "lua", "tclsh"];
    const WRAPPERS: [&str; 17] = [
        "su",
        "sudo",
        "doas",
        "runuser",
        "setpriv",
        "chpst",
        "setuidgid",
        "envuidgid",
        "envdir",
        "softlimit",
        "env",
        "setsid",
        "nice",
        "ionice",
        "nohup",
        "stdbuf",
        "timeout",
    ];
    WRAPPERS.contains(&p)
        || INTERPRETERS.iter().any(|i| {
            p.strip_prefix(i)
                .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        })
}

fn shaped(b: &[u8], shape: &[u8]) -> bool {
    b.len() >= shape.len()
        && shape.iter().zip(b).all(|(s, c)| match s {
            b'd' => c.is_ascii_digit(),
            b'T' => matches!(c, b'T' | b'_'),
            b'?' => true,
            s => s == c,
        })
}

impl Filter {
    /// The line if it is this service's: svlogd's stamp, `facility.level: `, the sender's date
    /// (rotated files have none), `program[pid]: ` or `program: `. It comes back as the full
    /// stamp, for [`merge`], followed by what is shown: `MM-DD HH:MM:SS level program: message`.
    fn keep(&self, line: &str) -> Option<String> {
        if !shaped(line.as_bytes(), b"dddd-dd-ddTdd:dd:dd.ddddd ") {
            return None;
        }
        let (stamp, rest) = (line.get(..STAMP)?, line.get(STAMP + 1..)?);
        let stamp = stamp.replace('T', "_");
        let (level, mut rest) = rest.split_once(": ")?;
        if level.starts_with("kern.") || !level.contains('.') || level.contains(' ') {
            return None;
        }
        if shaped(rest.as_bytes(), b"??? ?d dd:dd:dd ") {
            rest = rest.get(16..)?;
        }
        let (head, message) = rest.split_once(": ")?;
        if head.contains(' ') {
            return None;
        }
        let (name, pid) = match head.strip_suffix(']').and_then(|h| h.split_once('[')) {
            Some((name, pid)) => (name, pid.parse::<u32>().ok()),
            None => (head, None),
        };
        let by_name = self.names.iter().any(|n| n.eq_ignore_ascii_case(name));
        let by_pid = self
            .pid
            .as_ref()
            .is_some_and(|(p, since)| pid == Some(*p) && stamp >= *since);
        let level = level.rsplit('.').next().unwrap_or(level);
        let (day, time) = (&stamp[5..10], &stamp[11..19]);
        (by_name || by_pid).then(|| format!("{stamp}{day} {time} {level} {name}: {message}"))
    }

    /// `sshd, sshd-session or the service's PID`, for the screen. No number: a restart while
    /// following changes it.
    pub(crate) fn describe(&self) -> String {
        if self.names.is_empty() {
            return "the service's PID".to_owned();
        }
        let names = display_safe(&self.names.join(", ")).into_owned();
        format!("{names} or the service's PID")
    }
}

fn dirs(paths: &Paths) -> [PathBuf; 2] {
    DIRS.map(|d| paths.var_log().join("socklog").join(d))
}

/// Rotated files looked at per directory, the newest.
const ROTATED: usize = 1024;

/// Rotated files, newest first (their names are TAI64N times).
fn rotated(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    let newest = |v: &mut Vec<PathBuf>| {
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.truncate(ROTATED);
    };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name();
        let n = n.to_string_lossy();
        if n.starts_with('@') && (n.ends_with(".s") || n.ends_with(".u")) {
            v.push(e.path());
            if v.len() >= 2 * ROTATED {
                newest(&mut v);
            }
        }
    }
    newest(&mut v);
    v
}

/// Lines are in time order within a directory; this merges the two and drops the full stamp.
/// A line read twice (rotated while the directory was read) is kept once; so is a line repeated
/// within the same 10 µs.
fn merge(mut lines: Vec<String>) -> Vec<String> {
    lines.sort_by(|a, b| a.get(..STAMP).cmp(&b.get(..STAMP)));
    lines.dedup();
    lines.drain(..lines.len().saturating_sub(KEEP));
    lines.iter_mut().for_each(|l| {
        l.drain(..STAMP);
    });
    lines
}

/// The matching lines so far, and where to go on reading.
pub(crate) fn read(paths: &Paths, f: &Filter) -> Result<(Vec<String>, [Cursor; 2]), Trouble> {
    let mut out = Vec::new();
    let mut at = [Cursor::default(); 2];
    let (mut current, mut denied) = (false, false);
    for (dir, cursor) in dirs(paths).iter().zip(&mut at) {
        match std::fs::symlink_metadata(dir) {
            Ok(m) if m.is_dir() => {}
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                denied = true;
                continue;
            }
            _ => continue,
        }
        let mut found: Vec<String> = Vec::new();
        let mut left = DIR_BYTES;
        // `current` first and the list after it: a rotation in between doubles lines, which
        // `merge` drops, where the other order would lose them.
        // Limitation: while svlogd still runs its processor on a rotated file, that file has no
        // `@` name yet and its lines show only when the log is opened again.
        let rest = std::iter::once_with(|| rotated(dir)).flatten();
        for (i, file) in std::iter::once(dir.join("current")).chain(rest).enumerate() {
            if left == 0 || found.len() >= KEEP {
                break;
            }
            let (lines, c) = match logs::tail(&file, left) {
                Ok(t) => t,
                Err(e) => {
                    denied |= e.kind() == ErrorKind::PermissionDenied;
                    continue;
                }
            };
            if i == 0 {
                *cursor = c;
                current = true;
            }
            left = left.saturating_sub(std::fs::symlink_metadata(&file).map_or(0, |m| m.len()));
            // older than what is already there, so it goes in front
            let mut older: Vec<String> = lines.iter().filter_map(|l| f.keep(l)).collect();
            older.append(&mut found);
            found = older;
        }
        out.append(&mut found);
    }
    // what one directory gave is shown even if the other cannot be read
    if current || !out.is_empty() {
        Ok((merge(out), at))
    } else if denied {
        Err(Trouble::Denied)
    } else {
        Err(Trouble::NotFound)
    }
}

/// New matching lines since `at`.
// Limitation: as for any svlogd log, lines written between the last poll and a rotation are only
// seen when the log is opened again.
pub(crate) fn follow(
    paths: &Paths,
    f: &Filter,
    at: &mut [Cursor; 2],
) -> std::io::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut failed = None;
    for (dir, cursor) in dirs(paths).iter().zip(at) {
        if std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
            match logs::follow(&dir.join("current"), cursor) {
                Ok(new) => out.extend(new.iter().filter_map(|l| f.keep(l))),
                Err(e) => failed = Some(e),
            }
        }
    }
    // the other directory's lines first: the error comes back on a later poll with none
    match failed {
        Some(e) if out.is_empty() => Err(e),
        _ => Ok(merge(out)),
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;
    use crate::testkit::FixtureRoot;

    // Lines as socklog-void 20200115_2 writes them: `current` with the sender's date, rotated
    // files without it (syslog-stripdate).
    const T: &str = "2026-12-22T20:39:";

    fn filter(names: &[&str], pid: Option<(u32, &str)>) -> Filter {
        Filter {
            names: names.iter().map(|n| n.to_string()).collect(),
            pid: pid.map(|(p, s)| (p, s.to_string())),
        }
    }

    fn hit(f: &Filter, line: &str) -> bool {
        f.keep(&format!("{T}31.35798 {line}")).is_some()
    }

    #[test]
    fn matches_the_whole_program_name() {
        let f = filter(&["NetworkManager"], None);
        let got = f.keep(&format!(
            "{T}31.35798 daemon.info: Dec 22 20:39:31 NetworkManager[812]: <info>  up"
        ));
        assert_eq!(
            got.as_deref(),
            Some("2026-12-22_20:39:31.3579812-22 20:39:31 info NetworkManager: <info>  up")
        );
        assert!(hit(&f, "daemon.info: NetworkManager[812]: stripped date"));
        assert!(hit(
            &f,
            "daemon.notice: Dec  2 20:36:44 NetworkManager: by vlogger"
        ));
        for other in [
            "daemon.info: Dec 22 20:39:31 dbus-daemon[2]: requested by NetworkManager: x",
            "daemon.info: Dec 22 20:39:31 NetworkManager-dispatcher[9]: x",
            "kern.info: NetworkManager: from the kernel",
            "daemon.info: Dec 22 20:39:31 inj: NetworkManager[812]: x",
        ] {
            assert!(!hit(&f, other), "{other}");
        }
        // no svlogd stamp: the rest of a line cut by rotation
        assert!(f.keep("NetworkManager[812]: tail of a line").is_none());
        for junk in ["", "é", &"é".repeat(40), "2026-12-22T20:39:31.35798 "] {
            assert!(f.keep(junk).is_none(), "{junk}");
        }
        assert!(
            f.keep(&format!("{T}31.35798 daemon.info: é[é]: é"))
                .is_none()
        );
        assert!(hit(
            &filter(&["cronie-crond"], None),
            "cron.info: CRONIE-CROND[186]: (root) CMD (x)"
        ));
    }

    #[test]
    fn the_pid_counts_only_since_the_start() {
        let f = filter(&[], Some((812, "2026-12-22_20:39:00.00000")));
        assert!(hit(&f, "daemon.info: other[812]: x"));
        assert!(!hit(&f, "daemon.info: other[813]: x"));
        assert!(
            !f.keep("2026-12-22T20:38:59.00000 daemon.info: other[812]: x")
                .is_some()
        );
    }

    #[test]
    fn names_of_a_service() {
        let n = |svc, tag, run, others: &[&str]| names(svc, true, tag, run, others);
        let exec = |p: &str| format!("#!/bin/sh\nexec 2>&1\nexec {p} -n\n");
        assert_eq!(
            n("sshd", Some("sshd"), Some(exec("/usr/bin/sshd")), &[]),
            ["sshd", "sshd-session", "sshd-auth"]
        );
        assert_eq!(
            n("dbus", Some("dbus"), Some(exec("dbus-daemon")), &[]),
            ["dbus", "dbus-daemon"]
        );
        assert_eq!(
            n("cronie", None, Some(exec("cronie-crond")), &[]),
            ["cronie-crond", "crond"]
        );
        // the service's name is not its program's
        assert_eq!(
            n("net", None, Some(exec("NetworkManager")), &[]),
            ["NetworkManager"]
        );
        assert_eq!(n("foo", None, Some(exec("python3")), &[]), ["foo"]);
        assert_eq!(n("foo", Some("$x"), None, &[]), ["foo"]);
        // another enabled service runs the same program: the name says nothing
        assert!(n("dhcpcd-eth0", None, Some(exec("dhcpcd")), &["dhcpcd"]).is_empty());
        // nor does a `vlogger -t` name it shares
        assert!(n("sshd2", Some("sshd"), Some(exec("sshd")), &["sshd"]).is_empty());
        assert!(names("dbus", false, Some("dbus"), None, &["dbus"]).is_empty());
        // a user's service never takes the system's lines by name
        assert!(names("dbus", false, None, Some(exec("dbus-daemon")), &[]).is_empty());
    }

    #[test]
    fn a_wrapper_is_not_the_services_program() {
        for wrapper in [
            "su bob -c prog",
            "sudo -u bob prog",
            "doas -u bob prog",
            "runuser -u bob prog",
            "setpriv --reuid=1 prog",
            "setuidgid bob prog",
            "/usr/bin/sudo -u bob prog",
        ] {
            let run = Some(format!("#!/bin/sh\nexec {wrapper}\n"));
            assert_eq!(names("svc", true, None, run, &[]), ["svc"], "{wrapper}");
        }
        for w in ["chpst", "env", "setsid", "nice", "ionice"] {
            assert!(not_a_name(w), "{w}");
        }
    }

    #[test]
    fn an_alias_is_dropped_when_shared() {
        let run = Some("exec cronie-crond -n\n".to_owned());
        assert_eq!(
            names("cronie", true, None, run, &["crond"]),
            ["cronie-crond"]
        );
    }

    #[test]
    fn the_newest_rotated_file_is_found_among_many_entries() {
        let fx = FixtureRoot::new();
        for i in 0..3000 {
            log(&fx, &format!("everything/junk{i}"), "");
        }
        let newest = format!("@{}.s", "f".repeat(24));
        log(&fx, &format!("everything/{newest}"), "");
        let dir = fx.root().join("var/log/socklog/everything");
        assert_eq!(rotated(&dir), [dir.join(newest)]);
    }

    #[test]
    fn a_rotation_while_reading_does_not_double_lines() {
        let fx = FixtureRoot::new();
        let text = line("01", "a") + &line("02", "b");
        log(&fx, "everything/current", &text);
        log(&fx, &format!("everything/@{}.s", "4".repeat(24)), &text);
        let (lines, _) = read(&fx.paths(), &filter(&["sshd"], None)).unwrap();
        assert_eq!(msgs(&lines), ["a", "b"]);
    }

    #[test]
    fn an_error_in_one_directory_keeps_the_others_lines() {
        let fx = FixtureRoot::new();
        let f = filter(&["sshd"], None);
        log(&fx, "everything/current", &line("01", "a"));
        log(&fx, "secure/current", &line("02", "b"));
        let dir = fx.root().join("var/log/socklog");
        let (_, mut at) = read(&fx.paths(), &f).unwrap();
        // following: the second becomes unopenable
        fs::write(
            dir.join("everything/current"),
            line("01", "a") + &line("03", "c"),
        )
        .unwrap();
        fs::remove_file(dir.join("secure/current")).unwrap();
        symlink("nowhere", dir.join("secure/current")).unwrap();
        assert_eq!(msgs(&follow(&fx.paths(), &f, &mut at).unwrap()), ["c"]);
        if rustix::process::geteuid().is_root() {
            return;
        }
        fs::remove_file(dir.join("secure/current")).unwrap();
        log(&fx, "secure/current", &line("02", "b"));
        fs::set_permissions(dir.join("secure"), fs::Permissions::from_mode(0o000)).unwrap();
        let got = read(&fx.paths(), &f);
        fs::set_permissions(dir.join("secure"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(msgs(&got.unwrap().0), ["a", "c"]);
    }

    fn log(fx: &FixtureRoot, rel: &str, text: &str) {
        let p = fx.root().join("var/log/socklog").join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn line(sec: &str, msg: &str) -> String {
        format!("{T}{sec}.00000 daemon.info: sshd[1]: {msg}\n")
    }

    #[test]
    fn lines_get_a_short_front() {
        let fx = FixtureRoot::new();
        log(&fx, "everything/current", &line("01", "hello world"));
        let (lines, _) = read(&fx.paths(), &filter(&["sshd"], None)).unwrap();
        assert_eq!(lines, ["12-22 20:39:01 info sshd: hello world"]);
    }

    fn msgs(lines: &[String]) -> Vec<&str> {
        lines
            .iter()
            .map(|l| l.rsplit(' ').next().unwrap())
            .collect()
    }

    #[test]
    fn reads_rotated_files_and_both_directories() {
        let fx = FixtureRoot::new();
        let old = format!("everything/@{}.s", "4".repeat(24));
        let newer = format!("everything/@{}.u", "5".repeat(24));
        log(&fx, &old, &line("01", "a"));
        log(&fx, &newer, &(line("02", "b") + "daemon.info: cut\n"));
        log(
            &fx,
            "everything/current",
            &(line("03", "c") + &line("05", "e")),
        );
        log(&fx, "everything/@junk", &line("00", "no"));
        log(&fx, "secure/current", &line("04", "d"));
        let f = filter(&["sshd"], None);
        let (lines, mut at) = read(&fx.paths(), &f).unwrap();
        assert_eq!(msgs(&lines), ["a", "b", "c", "d", "e"]);

        let add = |rel: &str, s: String| {
            let p = fx.root().join("var/log/socklog").join(rel);
            let old = fs::read_to_string(&p).unwrap();
            fs::write(p, old + &s).unwrap();
        };
        add("secure/current", line("07", "g"));
        add("everything/current", line("06", "f"));
        assert_eq!(msgs(&follow(&fx.paths(), &f, &mut at).unwrap()), ["f", "g"]);
        // rotation
        let dir = fx.root().join("var/log/socklog/everything");
        fs::rename(
            dir.join("current"),
            dir.join(format!("@{}.s", "6".repeat(24))),
        )
        .unwrap();
        log(&fx, "everything/current", &line("08", "h"));
        assert_eq!(msgs(&follow(&fx.paths(), &f, &mut at).unwrap()), ["h"]);
    }

    #[test]
    fn huge_logs_are_read_to_a_limit() {
        let fx = FixtureRoot::new();
        log(
            &fx,
            "everything/@400000000000000000000000.s",
            &line("00", "too-old"),
        );
        let big: String = (0..DIR_BYTES / 40)
            .map(|i| line("01", &format!("x{i}")))
            .collect();
        log(&fx, "everything/current", &big);
        let (lines, _) = read(&fx.paths(), &filter(&["sshd"], None)).unwrap();
        assert_eq!(lines.len(), KEEP);
        assert!(!msgs(&lines).contains(&"too-old"));
    }

    #[test]
    fn hostile_lines_are_escaped() {
        let fx = FixtureRoot::new();
        log(&fx, "everything/current", &line("01", "a\u{1b}[2J\rb"));
        let (lines, _) = read(&fx.paths(), &filter(&["sshd"], None)).unwrap();
        assert!(!lines[0].chars().any(char::is_control), "{lines:?}");
    }

    #[test]
    fn links_are_not_followed() {
        let fx = FixtureRoot::new();
        let f = filter(&["sshd"], None);
        log(&fx, "outside", &line("01", "secret"));
        let dir = fx.root().join("var/log/socklog");
        fs::create_dir_all(dir.join("everything")).unwrap();
        fs::create_dir_all(dir.join("secure")).unwrap();
        fs::write(dir.join("secure/current"), "").unwrap();
        symlink(dir.join("outside"), dir.join("everything/current")).unwrap();
        symlink(
            dir.join("outside"),
            dir.join(format!("everything/@{}.s", "4".repeat(24))),
        )
        .unwrap();
        assert!(read(&fx.paths(), &f).unwrap().0.is_empty());
        // a directory that is a link is not a log directory
        fs::remove_dir_all(dir.join("everything")).unwrap();
        fs::create_dir_all(dir.join("elsewhere")).unwrap();
        fs::write(dir.join("elsewhere/current"), line("01", "secret")).unwrap();
        symlink(dir.join("elsewhere"), dir.join("everything")).unwrap();
        assert!(read(&fx.paths(), &f).unwrap().0.is_empty());
    }

    #[test]
    fn missing_and_unreadable() {
        let fx = FixtureRoot::new();
        let f = filter(&["sshd"], None);
        assert_eq!(read(&fx.paths(), &f).unwrap_err(), Trouble::NotFound);
        // installed, the services never started
        fs::create_dir_all(fx.root().join("var/log/socklog/everything")).unwrap();
        assert_eq!(read(&fx.paths(), &f).unwrap_err(), Trouble::NotFound);
        if rustix::process::geteuid().is_root() {
            return;
        }
        let dir = fx.root().join("var/log/socklog");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
        let got = read(&fx.paths(), &f).unwrap_err();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(got, Trouble::Denied);
    }
}
