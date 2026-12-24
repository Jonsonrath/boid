//! Pure text helpers of the views: badges, durations, problem wording and the log timestamp
//! splitter. No Dioxus here, so they are unit-tested directly.

use std::time::{Duration, SystemTime};

use runkit_core::{Link, Problem, RunState, Scope, Service, Unknown};

/// Compact duration: `42s`, `5m07s`, `3h12m`, `2d04h`.
pub fn fmt_uptime(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m{:02}s", s / 60, s % 60),
        3600..86_400 => format!("{}h{:02}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d{:02}h", s / 86_400, s % 86_400 / 3600),
    }
}

pub fn since(t: SystemTime) -> String {
    fmt_uptime(t.elapsed().unwrap_or_default())
}

/// Badge class and word for the run state. The glyph comes from the CSS class, the word is real
/// text, so the state is never colour only.
pub fn run_badge(r: &RunState) -> (&'static str, &'static str) {
    match r {
        RunState::Running { paused: true, .. } => ("badge-down", "paused"),
        RunState::Running { .. } => ("badge-running", "running"),
        RunState::Finishing { .. } => ("badge-down", "finishing"),
        RunState::Down { .. } => ("badge-stopped", "stopped"),
        RunState::Unsupervised => ("badge-stopped", "no supervisor"),
        RunState::Unknown(Unknown::NoPermission) => ("badge-unknown", "no access"),
        RunState::Unknown(_) => ("badge-problem", "unknown"),
    }
}

/// `pid 42 for 5m07s`, `down for 3h12m`, or nothing. What is not known is left out.
pub fn run_detail(r: &RunState) -> String {
    let age = r.since().map(since);
    match r {
        RunState::Running { .. } | RunState::Finishing { .. } => {
            let pid = r.pid().map(|p| format!("pid {p}"));
            [pid, age]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", ")
        }
        RunState::Down { .. } => age.map(|a| format!("down {a}")).unwrap_or_default(),
        _ => String::new(),
    }
}

/// Why the state is unknown, for the Details screen.
pub fn unknown_text(u: Unknown) -> String {
    match u {
        Unknown::NoPermission => "runkit cannot read supervise/ of this service (permission). \
            Its state is unknown, and controlling it needs administrator rights."
            .into(),
        Unknown::BadStatus => "supervise/status is present but not valid.".into(),
        Unknown::NoRunit => {
            "runit does not appear to be running here (chroot or container).".into()
        }
        Unknown::Io(k) => format!("reading the supervise state failed: {k}."),
    }
}

/// Badge class and word for "is it enabled".
pub fn enabled_badge(s: &Service) -> (&'static str, &'static str) {
    let link = match s.id.scope {
        Scope::System => &s.enabled.default_rl,
        Scope::User { .. } => &s.enabled.user,
    };
    match link {
        Link::Symlink { dangling: true, .. } => ("badge-problem", "broken link"),
        Link::Absent if matches!(s.id.scope, Scope::System) && s.enabled.active != Link::Absent => {
            ("badge-down", "active only")
        }
        Link::Absent => ("", "disabled"),
        _ => ("badge-enabled", "enabled"),
    }
}

pub fn scope_label(s: &Scope) -> &'static str {
    match s {
        Scope::System => "system",
        Scope::User { .. } => "user",
    }
}

pub fn problem_label(p: Problem) -> &'static str {
    match p {
        Problem::CrashLoop => "crash loop (restarting repeatedly)",
        Problem::FinishStuck => "finish script is stuck",
        Problem::TermIgnored => "ignores SIGTERM",
        Problem::RunMissing => "run script missing or not executable",
        Problem::LogDown => "its logger is down",
        Problem::NoSupervisor => "enabled but no runsv is supervising it",
        Problem::Orphaned => "orphaned runsv (service no longer enabled)",
        Problem::DanglingLink => "dangling link",
        Problem::InvalidName => "invalid service name",
        Problem::Untrusted => "files not owned by root or writable by others",
    }
}

// ---- log timestamps ---------------------------------------------------------------------------

/// Splits a leading svlogd timestamp off a log line: `(Some("YYYY-MM-DD HH:MM:SS"), rest)`, or
/// `(None, whole line)`. Understands `svlogd -t` (`@4000...` TAI64N) and `-tt`/`-ttt` (ISO).
/// Times are UTC, as svlogd writes them.
pub fn split_ts(line: &str) -> (Option<String>, &str) {
    if let Some(r) = tai64n(line) {
        return r;
    }
    if let Some(r) = iso(line) {
        return r;
    }
    if let Some(r) = short(line) {
        return r;
    }
    (None, line)
}

/// `MM-DD HH:MM:SS message`, the front of a system log line.
fn short(line: &str) -> Option<(Option<String>, &str)> {
    let shape = b"dd-dd dd:dd:dd ";
    let ok = line.len() >= shape.len()
        && shape.iter().zip(line.bytes()).all(|(s, c)| {
            if *s == b'd' {
                c.is_ascii_digit()
            } else {
                *s == c
            }
        });
    ok.then(|| (Some(line[..14].to_string()), &line[15..]))
}

fn rest(s: &str) -> &str {
    s.strip_prefix(' ').unwrap_or(s)
}

fn tai64n(line: &str) -> Option<(Option<String>, &str)> {
    let body = line.strip_prefix('@')?;
    let label = body.get(..24)?;
    if !label.bytes().all(|b| b.is_ascii_hexdigit())
        || !body
            .get(24..)
            .is_some_and(|r| r.is_empty() || r.starts_with(' '))
    {
        return None;
    }
    let secs = u64::from_str_radix(&label[..16], 16).ok()?;
    // 2^62 marks TAI64; svlogd/daemontools add 10 s for the TAI-UTC offset of 1972.
    let unix = secs.checked_sub((1 << 62) + 10)?;
    Some((Some(utc(unix)), rest(&body[24..])))
}

fn iso(line: &str) -> Option<(Option<String>, &str)> {
    let b = line.as_bytes();
    let digits =
        |r: std::ops::Range<usize>| b.get(r).is_some_and(|d| d.iter().all(u8::is_ascii_digit));
    let ok = digits(0..4)
        && b.get(4) == Some(&b'-')
        && digits(5..7)
        && b.get(7) == Some(&b'-')
        && digits(8..10)
        && matches!(b.get(10), Some(b'_' | b'T'))
        && digits(11..13)
        && b.get(13) == Some(&b':')
        && digits(14..16)
        && b.get(16) == Some(&b':')
        && digits(17..19);
    if !ok {
        return None;
    }
    let mut end = 19;
    if b.get(end) == Some(&b'.') {
        end += 1;
        while b.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    }
    if end < b.len() && b[end] != b' ' {
        return None;
    }
    Some((
        Some(format!("{} {}", &line[..10], &line[11..19])),
        rest(&line[end..]),
    ))
}

/// Unix seconds as `YYYY-MM-DD HH:MM:SS` (UTC).
fn utc(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let tod = unix % 86_400;
    // Days since 1970-01-01 to a civil date (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        tod / 3600,
        tod % 3600 / 60,
        tod % 60
    )
}

#[cfg(test)]
mod tests {
    use runkit_core::random::{run, soup};

    use super::*;

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00");
        assert_eq!(utc(1_700_000_000), "2023-11-14 22:13:20");
        assert_eq!(utc(951_782_400 + 86_399), "2000-02-29 23:59:59");
    }

    #[test]
    fn tai64n_prefix_is_split() {
        let line = format!("@{:016x}1a2b3c4d sshd: ready", (1u64 << 62) + 1_700_000_010);
        let (ts, msg) = split_ts(&line);
        assert_eq!(ts.as_deref(), Some("2023-11-14 22:13:20"));
        assert_eq!(msg, "sshd: ready");
    }

    #[test]
    fn iso_prefixes_are_split() {
        let (ts, msg) = split_ts("2024-05-01_12:34:56.12345 started");
        assert_eq!(ts.as_deref(), Some("2024-05-01 12:34:56"));
        assert_eq!(msg, "started");
        let (ts, msg) = split_ts("2024-05-01T12:34:56 x");
        assert_eq!(ts.as_deref(), Some("2024-05-01 12:34:56"));
        assert_eq!(msg, "x");
    }

    #[test]
    fn other_lines_are_kept_whole() {
        for l in [
            "plain message",
            "",
            "@zz",
            "@4000000000000000", // too short
            "2024-05-01 12:34:56 spaces, not svlogd",
            "2024-05-01_12:34:56x",
            "@40000000000000000000000x tail",
        ] {
            assert_eq!(split_ts(l), (None, l), "{l:?}");
        }
    }

    #[test]
    fn uptime_format() {
        assert_eq!(fmt_uptime(Duration::from_secs(42)), "42s");
        assert_eq!(fmt_uptime(Duration::from_secs(307)), "5m07s");
        assert_eq!(fmt_uptime(Duration::from_secs(3600 * 3 + 720)), "3h12m");
        assert_eq!(
            fmt_uptime(Duration::from_secs(86_400 * 2 + 4 * 3600)),
            "2d04h"
        );
    }

    #[test]
    fn random_log_lines_are_split_without_panic() {
        const WORDS: &[&str] = &[
            "2026-01-02_03:04:05.00000 ",
            "2026-01-02T03:04:05",
            "01-02 03:04:05 ",
            "@4000000065a1b2c300000000 ",
            "@ffffffffffffffffffffffff ",
            "@",
            "T",
            ".",
            "Z",
            "+",
        ];
        run(soup(WORDS), |line| {
            let (_, rest) = split_ts(&line);
            assert!(line.ends_with(rest), "{line:?} -> {rest:?}");
        });
    }
}
