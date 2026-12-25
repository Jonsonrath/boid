//! Shared data model plus the pure helpers every crate relies on:
//! [`Filter::matches`], [`search`], [`validate_name`], [`display_safe`], [`is_protected`] and
//! the privileged-script marker grammar (SECURITY.md §3.2).

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::exec::Escalator;

/// Which supervision tree a service lives in. Only the invoking user's scope exists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    System,
    User { svdir: PathBuf },
}

/// Identity of a service. `name` is raw (unvalidated); ops validate it at plan time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServiceId {
    pub scope: Scope,
    pub name: String,
}

/// State of one directory entry (`NAME`) inside an svdir or runlevel dir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Absent,
    /// A real directory inside an svdir (normal for user services).
    Dir,
    /// `target` as read; `dangling` = resolve failed or escapes the root.
    Symlink {
        target: PathBuf,
        dangling: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enabled {
    /// `/etc/runit/runsvdir/default/NAME`
    pub default_rl: Link,
    /// `<active runlevel>/NAME`
    pub active: Link,
    /// `<user svdir>/NAME`
    pub user: Link,
    /// Other runlevels (e.g. `single`) holding NAME.
    pub other: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Running {
        pid: u32,
        since: SystemTime,
        paused: bool,
        want_up: bool,
        got_term: bool,
    },
    Finishing {
        pid: u32,
        since: SystemTime,
    },
    Down {
        since: SystemTime,
        want_up: bool,
    },
    /// `ok` probe: ENXIO / ENOENT, or no supervise entry.
    Unsupervised,
    Unknown(Unknown),
}

impl RunState {
    /// The process, when one runs and it is known which.
    pub fn pid(&self) -> Option<u32> {
        match *self {
            RunState::Running { pid, .. } | RunState::Finishing { pid, .. } => {
                Some(pid).filter(|p| *p != 0)
            }
            _ => None,
        }
    }

    /// Since when the state holds; `UNIX_EPOCH` stands for "not known".
    pub fn since(&self) -> Option<SystemTime> {
        match *self {
            RunState::Running { since, .. }
            | RunState::Finishing { since, .. }
            | RunState::Down { since, .. } => Some(since).filter(|t| *t != UNIX_EPOCH),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unknown {
    NoPermission,
    BadStatus,
    NoRunit,
    Io(std::io::ErrorKind),
}

/// Heuristic problems (UI label: "problem heuristics"); runit stores no exit codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Problem {
    CrashLoop,
    FinishStuck,
    TermIgnored,
    RunMissing,
    LogDown,
    NoSupervisor,
    Orphaned,
    DanglingLink,
    InvalidName,
    Untrusted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Files {
    pub log: bool,
    pub check: bool,
    pub finish: bool,
    pub control: bool,
    pub conf: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub id: ServiceId,
    /// Resolved unit dir; `None` if only a dangling link exists.
    pub dir: Option<PathBuf>,
    /// Path `sv` and scripts address: the active (or user) svdir link path, else `dir`.
    pub control_path: Option<PathBuf>,
    /// `dir/run` is a regular file with an exec bit.
    pub available: bool,
    pub enabled: Enabled,
    /// `dir/down` exists.
    pub admin_down: bool,
    pub files: Files,
    /// Files root executes or sources: run, finish, check, conf, control/*, log/{run,finish,check,conf,control/*}.
    pub exec_files: Vec<PathBuf>,
    /// System scope: exec files or dirs not owned by `trusted_uid`, or group/world-writable.
    pub untrusted: Vec<PathBuf>,
    pub run: RunState,
    pub log: Option<RunState>,
    pub problems: Vec<Problem>,
    /// `access(supervise/control, W_OK)` failed.
    pub needs_root: bool,
    /// System: a uid-0 `runsv NAME` seen in /proc.
    pub supervisor_hint: bool,
    /// turnstile-ready: hidden unless filter is `All`.
    pub infra: bool,
    /// [`is_protected`]: typed confirmation, never in bulk ops.
    pub protected: bool,
    /// Like `from_proc`, for `log`.
    pub log_from_proc: bool,
    /// `run` was read from the process list because `supervise/status` is root-only:
    /// `want_up` and `got_term` are not known, pid 0 and `UNIX_EPOCH` mean "not known".
    pub from_proc: bool,
    /// `Some` = value came from the privileged overlay.
    pub status_as_of: Option<SystemTime>,
    pub settling: bool,
    /// System scope on Void: the owning package's `short_desc` (display-safe), filled in by the
    /// engine after the first snapshot. `None` for user services, admin-made ones or when unknown.
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub services: Vec<Service>,
    /// `None` = runit is not init (chroot/container).
    pub active_runlevel: Option<String>,
    pub runlevels: Vec<String>,
    /// `(dir, live)`.
    pub user_svdirs: Vec<(PathBuf, bool)>,
    /// `None` also when `Paths.root != "/"`.
    pub escalator: Option<Escalator>,
    pub generation: u64,
    pub taken_at: SystemTime,
    /// `/proc` shows only the user's own processes (`hidepid`): what is told from others
    /// (orphaned supervisors, replaced programs) is not known.
    pub procs_hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    All,
    SystemEnabled,
    UserEnabled,
    Available,
    Running,
    Stopped,
    Problems,
}

impl Filter {
    /// Row predicate Infrastructure rows (`infra`) match only `All`.
    pub fn matches(&self, s: &Service) -> bool {
        if matches!(self, Filter::All) {
            return true;
        }
        if s.infra {
            return false;
        }
        let present = |l: &Link| !matches!(l, Link::Absent);
        let system = matches!(s.id.scope, Scope::System);
        match self {
            Filter::All => true,
            Filter::SystemEnabled => system && present(&s.enabled.default_rl),
            Filter::UserEnabled => !system && present(&s.enabled.user),
            Filter::Available => s.available,
            Filter::Running => {
                matches!(s.run, RunState::Running { .. } | RunState::Finishing { .. })
            }
            Filter::Stopped => match s.run {
                RunState::Down { .. } => true,
                RunState::Unsupervised => present(&s.enabled.active) || present(&s.enabled.user),
                _ => false,
            },
            Filter::Problems => {
                !s.problems.is_empty()
                    || matches!(
                        s.run,
                        RunState::Unknown(Unknown::BadStatus | Unknown::Io(_))
                    )
            }
        }
    }

    /// Footer count for the Running and Stopped tabs: rows that no filter can classify because
    /// `supervise/` is unreadable ("N services with unknown state are hidden"). 0 for other filters.
    pub fn hidden_unknown(&self, services: &[Service]) -> usize {
        if !matches!(self, Filter::Running | Filter::Stopped) {
            return 0;
        }
        services
            .iter()
            .filter(|s| !s.infra && s.run == RunState::Unknown(Unknown::NoPermission))
            .count()
    }
}

/// Case-insensitive substring match on the service name. An empty query matches everything.
pub fn search(s: &Service, q: &str) -> bool {
    s.id.name.to_lowercase().contains(&q.to_lowercase())
}

/// `^[A-Za-z0-9._@+-]{1,255}$`, not starting with `.` or `-` (so never `.`/`..`). SECURITY.md §4.1.
pub fn validate_name(s: &str) -> bool {
    let ok_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '+' | '-');
    (1..=255).contains(&s.len()) && !s.starts_with(['.', '-']) && s.chars().all(ok_char)
}

fn escape(s: &str, keep_nl_tab: bool) -> Cow<'_, str> {
    let bad = |c: char| c.is_control() && !(keep_nl_tab && matches!(c, '\n' | '\t'));
    if !s.chars().any(bad) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            _ if !bad(c) => out.push(c),
            // C0, ESC, DEL
            '\0'..='\u{7f}' => write!(out, "\\x{:02x}", c as u32).unwrap(),
            // C1
            _ => write!(out, "\\u{{{:x}}}", c as u32).unwrap(),
        }
    }
    Cow::Owned(out)
}

/// Makes every control character (C0 incl. ESC, DEL, C1) visible as `\xNN` / `\u{NN}`.
/// Single-line strings: names, link targets, log lines, stderr. A literal backslash is not escaped.
pub fn display_safe(s: &str) -> Cow<'_, str> {
    escape(s, false)
}

/// Like [`display_safe`] but keeps `\n` and `\t`, for multi-line text (inspect, privileged log output).
pub fn display_safe_text(s: &str) -> Cow<'_, str> {
    escape(s, true)
}

/// Static protected list (SECURITY.md §4.4). System scope: `udevd`, `agetty-*`, `sulogin`, `dbus`,
/// `elogind`, `turnstiled`, and `sshd` when `ssh_session`. User scope: `turnstile-ready`.
pub fn is_protected(id: &ServiceId, ssh_session: bool) -> bool {
    let n = id.name.as_str();
    match id.scope {
        Scope::System => {
            matches!(n, "udevd" | "sulogin" | "dbus" | "elogind" | "turnstiled")
                || n.starts_with("agetty-")
                || (ssh_session && n == "sshd")
        }
        Scope::User { .. } => n == "turnstile-ready",
    }
}

// ---- Marker grammar (SECURITY.md §3.2) -------------------------------------------------------

/// Prefix of every marker line: `@@runkit <nonce> <kind> ...`.
pub const MARKER: &str = "@@runkit";
/// Length of the hex nonce (16 random bytes).
pub const NONCE_LEN: usize = 32;
/// Exit status of a script that stopped on a failed step.
pub const EXIT_STEP_FAILED: i32 = 10;
/// A `svc NAME` marker is followed by exactly two lines: the first line of `sv status NAME`, then
/// the 20 `supervise/status` bytes as lowercase hex without separators (empty if unreadable).
pub const STATUS_BLOCK_LINES: usize = 2;

/// A parsed, nonce-checked marker line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marker {
    Step { k: usize, description: String },
    Warn { k: usize, word: String },
    Fail { k: usize, word: String },
    Done,
    Svc { name: String },
}

/// 32 lowercase hex characters.
pub fn is_valid_nonce(n: &str) -> bool {
    n.len() == NONCE_LEN && n.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Parses one output line. Returns `None` unless it starts with `@@runkit <nonce> ` for exactly
/// this `nonce`, so service-controlled text cannot forge results. Step numbers start at 1.
pub fn parse_marker(line: &str, nonce: &str) -> Option<Marker> {
    if !is_valid_nonce(nonce) {
        return None;
    }
    let rest = line.strip_prefix(MARKER)?.strip_prefix(' ')?;
    let rest = rest.strip_prefix(nonce)?;
    let rest = rest.strip_prefix(' ')?;
    let (kind, args) = rest.split_once(' ').unwrap_or((rest, ""));
    let step = |a: &'_ str| -> Option<(usize, String)> {
        let (k, tail) = a.split_once(' ')?;
        let k: usize = k.parse().ok().filter(|k| *k >= 1)?;
        (!tail.is_empty()).then(|| (k, tail.to_string()))
    };
    match kind {
        "done" if args.is_empty() => Some(Marker::Done),
        "step" => step(args).map(|(k, description)| Marker::Step { k, description }),
        "warn" => step(args).map(|(k, word)| Marker::Warn { k, word }),
        "fail" => step(args).map(|(k, word)| Marker::Fail { k, word }),
        "svc" if validate_name(args) => Some(Marker::Svc {
            name: args.to_string(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const NONCE: &str = "3f9c0a1e5b7d2c4a8e6f1b0d9c3a7e52";

    fn absent() -> Link {
        Link::Absent
    }
    fn link() -> Link {
        Link::Symlink {
            target: "/etc/sv/x".into(),
            dangling: false,
        }
    }
    fn t() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1000)
    }
    fn svc(name: &str) -> Service {
        Service {
            id: ServiceId {
                scope: Scope::System,
                name: name.into(),
            },
            dir: None,
            control_path: None,
            available: false,
            enabled: Enabled {
                default_rl: absent(),
                active: absent(),
                user: absent(),
                other: vec![],
            },
            admin_down: false,
            files: Files::default(),
            exec_files: vec![],
            untrusted: vec![],
            run: RunState::Unsupervised,
            log: None,
            problems: vec![],
            needs_root: false,
            supervisor_hint: false,
            from_proc: false,
            log_from_proc: false,
            infra: false,
            protected: false,
            status_as_of: None,
            settling: false,
            description: None,
        }
    }
    fn user(mut s: Service) -> Service {
        s.id.scope = Scope::User {
            svdir: "/home/u/.config/service".into(),
        };
        s
    }
    fn running() -> RunState {
        RunState::Running {
            pid: 1,
            since: t(),
            paused: false,
            want_up: true,
            got_term: false,
        }
    }

    #[test]
    fn filter_table() {
        use Filter::*;
        type Build = fn(Service) -> Service;
        let sys_default: Build = |mut s| {
            s.enabled.default_rl = link();
            s
        };
        let dangling: Build = |mut s| {
            s.enabled.default_rl = Link::Symlink {
                target: "/nope".into(),
                dangling: true,
            };
            s
        };
        let only_active: Build = |mut s| {
            s.enabled.active = link();
            s
        };
        let user_enabled: Build = |mut s| {
            s.enabled.user = link();
            s
        };
        let user_dir: Build = |mut s| {
            s.enabled.user = Link::Dir;
            s
        };
        let with_run = |s: Service, r: RunState| Service { run: r, ..s };

        // (filter, service, expected)
        let cases: Vec<(Filter, Service, bool, &str)> = vec![
            (All, svc("a"), true, "all matches bare"),
            (
                All,
                Service {
                    infra: true,
                    ..user(svc("turnstile-ready"))
                },
                true,
                "all includes infra",
            ),
            (SystemEnabled, sys_default(svc("a")), true, "sys enabled"),
            (
                SystemEnabled,
                dangling(svc("a")),
                true,
                "sys dangling included",
            ),
            (
                SystemEnabled,
                only_active(svc("a")),
                false,
                "active only is not default",
            ),
            (SystemEnabled, svc("a"), false, "sys not enabled"),
            (
                SystemEnabled,
                user_enabled(user(svc("a"))),
                false,
                "user scope excluded",
            ),
            (
                UserEnabled,
                user_enabled(user(svc("a"))),
                true,
                "user enabled",
            ),
            (UserEnabled, user_dir(user(svc("a"))), true, "user real dir"),
            (UserEnabled, user(svc("a")), false, "user not enabled"),
            (UserEnabled, sys_default(svc("a")), false, "system excluded"),
            (
                UserEnabled,
                Service {
                    infra: true,
                    ..user_enabled(user(svc("turnstile-ready")))
                },
                false,
                "infra hidden",
            ),
            (
                Available,
                Service {
                    available: true,
                    ..svc("a")
                },
                true,
                "available",
            ),
            (Available, svc("a"), false, "not available"),
            (Running, with_run(svc("a"), running()), true, "running"),
            (
                Running,
                with_run(svc("a"), RunState::Finishing { pid: 1, since: t() }),
                true,
                "finishing",
            ),
            (
                Running,
                with_run(
                    svc("a"),
                    RunState::Down {
                        since: t(),
                        want_up: false,
                    },
                ),
                false,
                "down not running",
            ),
            (
                Running,
                with_run(svc("a"), RunState::Unknown(Unknown::NoPermission)),
                false,
                "unknown not running",
            ),
            (
                Running,
                Service {
                    infra: true,
                    run: running(),
                    ..user(svc("turnstile-ready"))
                },
                false,
                "infra running hidden",
            ),
            (
                Stopped,
                with_run(
                    svc("a"),
                    RunState::Down {
                        since: t(),
                        want_up: false,
                    },
                ),
                true,
                "down",
            ),
            (
                Stopped,
                with_run(only_active(svc("a")), RunState::Unsupervised),
                true,
                "unsupervised enabled active",
            ),
            (
                Stopped,
                with_run(user_enabled(user(svc("a"))), RunState::Unsupervised),
                true,
                "unsupervised enabled user",
            ),
            (
                Stopped,
                with_run(sys_default(svc("a")), RunState::Unsupervised),
                false,
                "default-only unsupervised is not stopped",
            ),
            (Stopped, svc("a"), false, "unsupervised not enabled"),
            (
                Stopped,
                with_run(svc("a"), running()),
                false,
                "running not stopped",
            ),
            (
                Stopped,
                with_run(
                    only_active(svc("a")),
                    RunState::Unknown(Unknown::NoPermission),
                ),
                false,
                "no permission not stopped",
            ),
            (
                Problems,
                Service {
                    problems: vec![Problem::CrashLoop],
                    ..svc("a")
                },
                true,
                "problem",
            ),
            (
                Problems,
                with_run(svc("a"), RunState::Unknown(Unknown::BadStatus)),
                true,
                "bad status",
            ),
            (
                Problems,
                with_run(
                    svc("a"),
                    RunState::Unknown(Unknown::Io(std::io::ErrorKind::TimedOut)),
                ),
                true,
                "io",
            ),
            (
                Problems,
                with_run(svc("a"), RunState::Unknown(Unknown::NoPermission)),
                false,
                "no permission is not a problem",
            ),
            (
                Problems,
                with_run(svc("a"), RunState::Unknown(Unknown::NoRunit)),
                false,
                "no runit is a banner",
            ),
            (Problems, svc("a"), false, "clean"),
        ];
        for (f, s, want, why) in cases {
            assert_eq!(f.matches(&s), want, "{f:?}: {why}");
        }
    }

    #[test]
    fn footer_counts_hidden_unknown() {
        let unk = |name: &str| Service {
            run: RunState::Unknown(Unknown::NoPermission),
            ..svc(name)
        };
        let list = vec![
            unk("a"),
            unk("b"),
            Service {
                infra: true,
                ..unk("c")
            },
            Service {
                run: running(),
                ..svc("d")
            },
            Service {
                run: RunState::Unknown(Unknown::BadStatus),
                ..svc("e")
            },
        ];
        assert_eq!(Filter::Running.hidden_unknown(&list), 2);
        assert_eq!(Filter::Stopped.hidden_unknown(&list), 2);
        for f in [
            Filter::All,
            Filter::SystemEnabled,
            Filter::UserEnabled,
            Filter::Available,
            Filter::Problems,
        ] {
            assert_eq!(f.hidden_unknown(&list), 0, "{f:?}");
        }
        assert_eq!(Filter::Running.hidden_unknown(&[]), 0);
    }

    #[test]
    fn search_is_case_insensitive_substring() {
        let s = svc("NetworkManager");
        assert!(search(&s, "network"));
        assert!(search(&s, "MANAGER"));
        assert!(search(&s, "workM"));
        assert!(search(&s, ""));
        assert!(!search(&s, "dhcp"));
        assert!(search(&svc("Ünï"), "ÜNÏ"));
    }

    #[test]
    fn validate_name_table() {
        for ok in [
            "sshd",
            "agetty-tty1",
            "a",
            "foo.bar",
            "dbus@1",
            "a+b_c",
            "X",
            "0",
            &"a".repeat(255),
        ] {
            assert!(validate_name(ok), "{ok:?} should be valid");
        }
        let long = "a".repeat(256);
        let bad: &[&str] = &[
            "",
            ".",
            "..",
            ".hidden",
            "-rf",
            "-",
            "a b",
            "a/b",
            "../etc",
            "/etc/sv/x",
            "a;b",
            "a&&b",
            "a|b",
            "$(id)",
            "`id`",
            "$HOME",
            "a\nb",
            "a\rb",
            "a\0b",
            "a\tb",
            "a'b",
            "a\"b",
            "a\\b",
            "a*b",
            "a?b",
            "a[b]",
            "a{b}",
            "a<b",
            "a>b",
            "a#b",
            "a!b",
            "a~b",
            "a=b",
            "a:b",
            "a,b",
            "a%b",
            "a^b",
            "a(b)",
            "\u{1b}[31m",
            "\u{7f}",
            "\u{85}",
            "é",
            "日本",
            "a\u{202e}b",
            " leading",
            "trailing ",
            &long,
        ];
        for b in bad {
            assert!(!validate_name(b), "{b:?} should be invalid");
        }
    }

    #[test]
    fn display_safe_escapes_controls() {
        assert!(matches!(display_safe("plain-name_1"), Cow::Borrowed(_)));
        assert!(matches!(display_safe("héllo 日本"), Cow::Borrowed(_)));
        assert_eq!(display_safe("a\u{1b}[31mb"), "a\\x1b[31mb");
        assert_eq!(display_safe("a\nb\tc\rd"), "a\\x0ab\\x09c\\x0dd");
        assert_eq!(display_safe("\0"), "\\x00");
        assert_eq!(display_safe("x\u{7f}y"), "x\\x7fy");
        assert_eq!(
            display_safe("\u{80}\u{85}\u{9b}\u{9f}"),
            "\\u{80}\\u{85}\\u{9b}\\u{9f}"
        );
        assert_eq!(display_safe("\u{a0}"), "\u{a0}"); // NBSP is not a control
        // Every C0 and C1 code point is covered.
        for c in ('\0'..='\u{1f}').chain('\u{7f}'..='\u{9f}') {
            let out = display_safe(&c.to_string()).into_owned();
            assert!(!out.chars().any(char::is_control), "{:x} leaked", c as u32);
        }
        // Escaped output is stable under a second pass.
        let once = display_safe("\u{1b}]0;x\u{7}").into_owned();
        assert_eq!(display_safe(&once), once);
    }

    #[test]
    fn display_safe_text_keeps_newline_and_tab_only() {
        assert_eq!(
            display_safe_text("a\nb\tc\u{1b}d\re"),
            "a\nb\tc\\x1bd\\x0de"
        );
        assert!(matches!(display_safe_text("a\nb"), Cow::Borrowed(_)));
    }

    #[test]
    fn protected_list() {
        let sys = |n: &str| ServiceId {
            scope: Scope::System,
            name: n.into(),
        };
        let usr = |n: &str| ServiceId {
            scope: Scope::User {
                svdir: "/h/s".into(),
            },
            name: n.into(),
        };
        for n in [
            "udevd",
            "sulogin",
            "dbus",
            "elogind",
            "turnstiled",
            "agetty-tty1",
            "agetty-serial",
        ] {
            assert!(is_protected(&sys(n), false), "{n}");
        }
        assert!(!is_protected(&sys("sshd"), false));
        assert!(is_protected(&sys("sshd"), true));
        assert!(!is_protected(&sys("agetty"), false));
        assert!(!is_protected(&sys("dhcpcd"), true));
        assert!(!is_protected(&sys("turnstile-ready"), false));
        assert!(is_protected(&usr("turnstile-ready"), false));
        assert!(!is_protected(&usr("dbus"), false));
        assert!(!is_protected(&usr("sshd"), true));
    }

    #[test]
    fn markers_require_exact_nonce() {
        let m = |l: &str| parse_marker(l, NONCE);
        assert_eq!(m(&format!("@@runkit {NONCE} done")), Some(Marker::Done));
        assert_eq!(
            m(&format!(
                "@@runkit {NONCE} step 1 enable foo (default runlevel)"
            )),
            Some(Marker::Step {
                k: 1,
                description: "enable foo (default runlevel)".into()
            })
        );
        assert_eq!(
            m(&format!("@@runkit {NONCE} warn 3 timeout")),
            Some(Marker::Warn {
                k: 3,
                word: "timeout".into()
            })
        );
        assert_eq!(
            m(&format!("@@runkit {NONCE} fail 2 changed")),
            Some(Marker::Fail {
                k: 2,
                word: "changed".into()
            })
        );
        assert_eq!(
            m(&format!("@@runkit {NONCE} fail 2 127")),
            Some(Marker::Fail {
                k: 2,
                word: "127".into()
            })
        );
        assert_eq!(
            m(&format!("@@runkit {NONCE} svc baz")),
            Some(Marker::Svc { name: "baz".into() })
        );
        // spoofing and malformed input
        let other = "00000000000000000000000000000000";
        for bad in [
            "@@runkit done".to_string(),
            format!("@@runkit {other} done"),
            format!("@@runkit {NONCE}done"),
            format!(" @@runkit {NONCE} done"),
            format!("@@runkit  {NONCE} done"),
            format!("@@runkit {NONCE} done extra"),
            format!("@@runkit {NONCE} step 0 zero"),
            format!("@@runkit {NONCE} step x nope"),
            format!("@@runkit {NONCE} step 1"),
            format!("@@runkit {NONCE} fail -1 x"),
            format!("@@runkit {NONCE} svc a b"),
            format!("@@runkit {NONCE} svc ../x"),
            format!("@@runkit {NONCE} bogus 1 x"),
            format!("@@runkit {}", &NONCE[..31]),
            String::new(),
        ] {
            assert_eq!(m(&bad), None, "{bad:?}");
        }
        // an invalid nonce never matches anything
        assert_eq!(parse_marker("@@runkit  done", ""), None);
        assert_eq!(
            parse_marker(
                "@@runkit ABCDEFABCDEFABCDEFABCDEFABCDEFAB done",
                "ABCDEFABCDEFABCDEFABCDEFABCDEFAB"
            ),
            None
        );
    }
}
