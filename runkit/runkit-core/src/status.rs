//! Parsing `supervise/status`, the `ok` FIFO probe, classification, problem heuristics and
//! `History`.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::fs::{FileType, Mode, OFlags, fstat, open};
use rustix::io::Errno;

use crate::model::{
    Link, Marker, Problem, RunState, STATUS_BLOCK_LINES, Scope, Service, ServiceId, Snapshot,
    Unknown, parse_marker, validate_name,
};
use crate::paths::read_bounded;

/// Samples kept per service.
const SAMPLES: usize = 5;
/// CrashLoop: this many kept samples must be "want up and younger than [`FAST_AGE`]".
const CRASH_FAST_SAMPLES: usize = 3;
const FAST_AGE: Duration = Duration::from_secs(2);
/// CrashLoop: this many pid changes among the kept samples.
const CRASH_PID_CHANGES: usize = 2;
/// FinishStuck and TermIgnored persistence.
const STUCK_AFTER: Duration = Duration::from_secs(10);
/// NoSupervisor persistence.
const NO_SUPERVISOR_AFTER: Duration = Duration::from_secs(15);
/// TAI64 label offset: `tai - TAI_UNIX_EPOCH` is Unix seconds.
const TAI_UNIX_EPOCH: u64 = 0x4000_0000_0000_000A;

/// Decoded 20-byte `supervise/status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawStatus {
    /// TAI64 seconds (label included).
    pub tai: u64,
    pub pid: u32,
    pub paused: bool,
    pub want_up: bool,
    pub got_term: bool,
    /// 0 = down, 1 = run, 2 = finish.
    pub state: u8,
}

/// Result of opening `supervise/ok` write-only and non-blocking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Alive,
    NoSupervisor,
    Denied,
    Err(io::ErrorKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("malformed supervise/status")]
pub struct BadStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub at: Instant,
    pub state: u8,
    pub pid: u32,
    pub since: SystemTime,
}

/// What a persistence streak tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Streak {
    Finishing,
    TermIgnored,
    Unsupervised,
}

#[derive(Debug, Default)]
struct Entry {
    /// `(sample, want_up, wall clock at sampling)`, oldest first.
    samples: VecDeque<(Sample, bool, SystemTime)>,
    /// Current streak kind and when it was first seen.
    streak: Option<(Streak, Instant)>,
}

impl Entry {
    fn record(&mut self, run: &RunState, now: Instant, wall: SystemTime) {
        let sample = match *run {
            RunState::Running {
                pid,
                since,
                want_up,
                ..
            } => Some((1, pid, since, want_up)),
            RunState::Finishing { pid, since } => Some((2, pid, since, false)),
            RunState::Down { since, want_up } => Some((0, 0, since, want_up)),
            _ => None,
        };
        if let Some((state, pid, since, want_up)) = sample {
            if self.samples.len() == SAMPLES {
                self.samples.pop_front();
            }
            let s = Sample {
                at: now,
                state,
                pid,
                since,
            };
            self.samples.push_back((s, want_up, wall));
        }
        let kind = match run {
            RunState::Finishing { .. } => Some(Streak::Finishing),
            RunState::Running { got_term: true, .. } => Some(Streak::TermIgnored),
            RunState::Unsupervised => Some(Streak::Unsupervised),
            _ => None,
        };
        self.streak = match (kind, self.streak) {
            (Some(k), Some((old, at))) if k == old => Some((k, at)),
            (Some(k), _) => Some((k, now)),
            (None, _) => None,
        };
    }

    fn persisted(&self, kind: Streak, now: Instant, min: Duration) -> bool {
        matches!(self.streak, Some((k, at)) if k == kind && now.saturating_duration_since(at) >= min)
    }

    fn crash_loop(&self) -> bool {
        let fast = self
            .samples
            .iter()
            .filter(|(s, want_up, wall)| {
                *want_up && wall.duration_since(s.since).unwrap_or_default() < FAST_AGE
            })
            .count();
        // Only changes between real pids count: a plain restart passes through pid 0 once.
        let mut pids = self.samples.iter().map(|(s, ..)| s.pid).filter(|p| *p != 0);
        let mut changes = 0;
        if let Some(mut prev) = pids.next() {
            for p in pids {
                changes += usize::from(p != prev);
                prev = p;
            }
        }
        fast >= CRASH_FAST_SAMPLES || changes >= CRASH_PID_CHANGES
    }
}

/// Per-service sample history (last 5) and per-(service, problem) first-seen instants.
/// Owned and updated by the engine. Keyed by `(service, is_log)`.
#[derive(Debug, Default)]
pub struct History {
    entries: HashMap<(ServiceId, bool), Entry>,
}

impl History {
    /// Records one sample per supervised service of `snap` (and of its log service), using the
    /// real wall clock for the age-at-sampling that CrashLoop needs.
    pub fn record(&mut self, snap: &Snapshot, now: Instant) {
        self.record_at(snap, now, SystemTime::now());
    }

    /// [`Self::record`] with an injected wall clock. Forgets services no longer in `snap`.
    pub fn record_at(&mut self, snap: &Snapshot, now: Instant, wall: SystemTime) {
        let mut next = HashMap::new();
        for s in &snap.services {
            for (is_log, run) in [(false, Some(&s.run)), (true, s.log.as_ref())] {
                let Some(run) = run else { continue };
                let key = (s.id.clone(), is_log);
                let mut e = self.entries.remove(&key).unwrap_or_default();
                e.record(run, now, wall);
                next.insert(key, e);
            }
        }
        self.entries = next;
    }

    fn entry(&self, id: &ServiceId, log: bool) -> Option<&Entry> {
        self.entries.get(&(id.clone(), log))
    }
}

/// `len == 20`, `state <= 2`, want in `{'u','d'}`. Layout: TAI64 (0..8), nanoseconds (8..12,
/// ignored), pid little-endian (12..16), paused (16), want (17), got-TERM (18), state (19).
pub fn parse_status(b: &[u8]) -> Result<RawStatus, BadStatus> {
    let b: &[u8; 20] = b.try_into().map_err(|_| BadStatus)?;
    let want_up = match b[17] {
        b'u' => true,
        b'd' => false,
        _ => return Err(BadStatus),
    };
    if b[19] > 2 {
        return Err(BadStatus);
    }
    let word = |r: std::ops::Range<usize>| -> [u8; 4] {
        let mut w = [0; 4];
        w.copy_from_slice(&b[r]);
        w
    };
    let mut tai = [0; 8];
    tai.copy_from_slice(&b[0..8]);
    Ok(RawStatus {
        tai: u64::from_be_bytes(tai),
        pid: u32::from_le_bytes(word(12..16)),
        paused: b[16] != 0,
        want_up,
        got_term: b[18] != 0,
        state: b[19],
    })
}

/// `ok` FIFO probe with a `fstat` FIFO check. A non-FIFO `ok` is `Err(InvalidData)`.
pub fn probe_ok(supervise: &Path) -> Probe {
    // Tests only: root is not stopped by file modes (`FixtureRoot::no_perm`).
    #[cfg(test)]
    if supervise.join(".denied").exists() {
        return Probe::Denied;
    }
    let flags =
        OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NOCTTY;
    match open(supervise.join("ok"), flags, Mode::empty()) {
        Ok(fd) => match fstat(&fd) {
            Ok(st) if FileType::from_raw_mode(st.st_mode) == FileType::Fifo => Probe::Alive,
            Ok(_) => Probe::Err(io::ErrorKind::InvalidData),
            Err(e) => Probe::Err(io::Error::from(e).kind()),
        },
        Err(Errno::NXIO | Errno::NOENT) => Probe::NoSupervisor,
        Err(Errno::ACCESS | Errno::PERM) => Probe::Denied,
        Err(e) => Probe::Err(io::Error::from(e).kind()),
    }
}

/// Probe, then read `status` only if the supervisor is alive.
pub fn read_state(supervise: &Path) -> RunState {
    match probe_ok(supervise) {
        Probe::NoSupervisor => RunState::Unsupervised,
        Probe::Denied => RunState::Unknown(Unknown::NoPermission),
        Probe::Err(io::ErrorKind::InvalidData) => RunState::Unknown(Unknown::BadStatus),
        Probe::Err(k) => RunState::Unknown(Unknown::Io(k)),
        Probe::Alive => match read_bounded(&supervise.join("status"), 20) {
            Ok(b) => parse_status(&b)
                .map(|r| classify(&r))
                .unwrap_or(RunState::Unknown(Unknown::BadStatus)),
            Err(e) => RunState::Unknown(match e.kind() {
                io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => Unknown::BadStatus,
                io::ErrorKind::PermissionDenied => Unknown::NoPermission,
                k => Unknown::Io(k),
            }),
        },
    }
}

/// Pure: `since = UNIX_EPOCH + (tai - 0x4000_0000_0000_000A)`, saturating.
pub fn classify(raw: &RawStatus) -> RunState {
    // An absurd timestamp (overflowing `SystemTime`) saturates to the epoch.
    let since = UNIX_EPOCH
        .checked_add(Duration::from_secs(raw.tai.saturating_sub(TAI_UNIX_EPOCH)))
        .unwrap_or(UNIX_EPOCH);
    match raw.state {
        0 => RunState::Down {
            since,
            want_up: raw.want_up,
        },
        1 => RunState::Running {
            pid: raw.pid,
            since,
            paused: raw.paused,
            want_up: raw.want_up,
            got_term: raw.got_term,
        },
        2 => RunState::Finishing {
            pid: raw.pid,
            since,
        },
        _ => RunState::Unknown(Unknown::BadStatus),
    }
}

pub(crate) fn supervised(r: &RunState) -> bool {
    matches!(
        r,
        RunState::Running { .. } | RunState::Finishing { .. } | RunState::Down { .. }
    )
}

/// Pure problem heuristics (thresholds are consts), in `Problem` declaration order.
pub fn problems(s: &Service, h: &History, now: Instant) -> Vec<Problem> {
    let main = h.entry(&s.id, false);
    let present = |l: &Link| !matches!(l, Link::Absent);
    let in_tree = match s.id.scope {
        Scope::System => present(&s.enabled.active),
        Scope::User { .. } => present(&s.enabled.user),
    };
    let checks = [
        (Problem::CrashLoop, main.is_some_and(Entry::crash_loop)),
        (
            Problem::FinishStuck,
            main.is_some_and(|e| e.persisted(Streak::Finishing, now, STUCK_AFTER)),
        ),
        (
            Problem::TermIgnored,
            main.is_some_and(|e| e.persisted(Streak::TermIgnored, now, STUCK_AFTER)),
        ),
        (Problem::RunMissing, s.dir.is_some() && !s.available),
        (
            Problem::LogDown,
            h.entry(&s.id, true).is_some_and(Entry::crash_loop)
                || (s.log == Some(RunState::Unsupervised) && supervised(&s.run)),
        ),
        (
            Problem::NoSupervisor,
            in_tree
                && main
                    .is_some_and(|e| e.persisted(Streak::Unsupervised, now, NO_SUPERVISOR_AFTER)),
        ),
        (
            Problem::Orphaned,
            (supervised(&s.run) || s.supervisor_hint) && !in_tree,
        ),
        (
            Problem::DanglingLink,
            [&s.enabled.default_rl, &s.enabled.active, &s.enabled.user]
                .iter()
                .any(|l| matches!(l, Link::Symlink { dangling: true, .. })),
        ),
        (Problem::InvalidName, !validate_name(&s.id.name)),
        (Problem::Untrusted, !s.untrusted.is_empty()),
    ];
    checks.into_iter().filter(|c| c.1).map(|c| c.0).collect()
}

/// Parses nonce-tagged `svc` blocks (see `model::STATUS_BLOCK_LINES`); ignores everything else.
/// Liveness comes from the `sv status` prefix (`run:`, `down:`, `finish:`); the hex line must
/// decode through [`parse_status`] and agree with that prefix, else the row is `Unknown`.
/// `fail: ... runsv not running` and `... supervise/ok: file does not exist` map to `Unsupervised`.
pub fn parse_privileged(stdout: &str, nonce: &str) -> Vec<(String, RunState)> {
    let lines: Vec<&str> = stdout.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(Marker::Svc { name }) = parse_marker(lines[i], nonce) else {
            i += 1;
            continue;
        };
        // A block whose body contains a genuine marker is truncated: skip the header only.
        match lines.get(i + 1..i + 1 + STATUS_BLOCK_LINES) {
            Some([text, hex])
                if parse_marker(text, nonce).is_none() && parse_marker(hex, nonce).is_none() =>
            {
                out.push((name, privileged_state(text, hex.trim())));
                i += 1 + STATUS_BLOCK_LINES;
            }
            _ => i += 1,
        }
    }
    out
}

fn from_hex(h: &str) -> Option<[u8; 20]> {
    if h.len() != 40 || !h.is_ascii() {
        return None;
    }
    let mut b = [0u8; 20];
    for (o, p) in b.iter_mut().zip(h.as_bytes().chunks(2)) {
        *o = u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok()?;
    }
    Some(b)
}

fn privileged_state(text: &str, hex: &str) -> RunState {
    let want = match text.split(':').next() {
        Some("run") => 1,
        Some("down") => 0,
        Some("finish") => 2,
        // the second one: `runsvdir` has not started `runsv` yet (right after an enable)
        Some("fail")
            if text.contains("runsv not running")
                || text.contains("supervise/ok: file does not exist") =>
        {
            return RunState::Unsupervised;
        }
        _ => return RunState::Unknown(Unknown::BadStatus),
    };
    if hex.is_empty() {
        return RunState::Unknown(Unknown::NoPermission);
    }
    match from_hex(hex).and_then(|b| parse_status(&b).ok()) {
        Some(raw) if raw.state == want => classify(&raw),
        _ => RunState::Unknown(Unknown::BadStatus),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Enabled, Files};
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn fixture(name: &str) -> Vec<u8> {
        let p = format!(
            "{}/tests/fixtures/status/{name}.bin",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(p).unwrap()
    }

    #[test]
    fn golden_fixtures_decode() {
        // (name, state, pid, paused, want_up, got_term); pid 0 for down.
        let cases = [
            ("running", 1, 5840, false, true, false),
            ("running-with-log", 1, 5845, false, true, false),
            ("log-service-running", 1, 5844, false, true, false),
            ("once", 1, 5839, false, false, false),
            ("paused", 1, 5842, true, true, false),
            ("term-flag", 1, 5837, false, true, true),
            ("term-ignored", 1, 5837, false, false, true),
            ("finishing", 2, 5952, false, true, false),
            ("finishing-want-down", 2, 6040, false, false, false),
            ("crash-loop-1", 0, 0, false, true, false),
            ("crash-loop-2", 0, 0, false, true, false),
            ("crash-loop-3", 0, 0, false, true, false),
            ("down-cmd", 0, 0, false, false, false),
            ("down-file", 0, 0, false, false, false),
            ("stale-after-runsv-exit", 0, 0, false, false, false),
        ];
        for (name, state, pid, paused, want_up, got_term) in cases {
            let raw = parse_status(&fixture(name)).unwrap_or_else(|_| panic!("{name}"));
            assert_eq!(raw.state, state, "{name} state");
            assert_eq!(raw.pid, pid, "{name} pid");
            assert_eq!(raw.paused, paused, "{name} paused");
            assert_eq!(raw.want_up, want_up, "{name} want");
            assert_eq!(raw.got_term, got_term, "{name} term");
            match (state, classify(&raw)) {
                (0, RunState::Down { want_up: w, .. }) => assert_eq!(w, want_up),
                (
                    1,
                    RunState::Running {
                        pid: p,
                        paused: pa,
                        got_term: g,
                        ..
                    },
                ) => {
                    assert_eq!((p, pa, g), (pid, paused, got_term));
                }
                (2, RunState::Finishing { pid: p, .. }) => assert_eq!(p, pid),
                (_, other) => panic!("{name}: {other:?}"),
            }
        }
    }

    #[test]
    fn classify_since_and_saturation() {
        let mut raw = parse_status(&fixture("running")).unwrap();
        let RunState::Running { since, .. } = classify(&raw) else {
            panic!()
        };
        assert!(since > UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        raw.tai = 5;
        let RunState::Running { since, .. } = classify(&raw) else {
            panic!()
        };
        assert_eq!(since, UNIX_EPOCH);
        raw.tai = TAI_UNIX_EPOCH + 7;
        let RunState::Running { since, .. } = classify(&raw) else {
            panic!()
        };
        assert_eq!(since, UNIX_EPOCH + Duration::from_secs(7));
    }

    #[test]
    fn rejects_malformed() {
        let good = fixture("running");
        assert!(parse_status(&good).is_ok());
        assert_eq!(parse_status(&good[..19]), Err(BadStatus));
        let mut long = good.clone();
        long.push(0);
        assert_eq!(parse_status(&long), Err(BadStatus));
        assert_eq!(parse_status(&[]), Err(BadStatus));
        let mut b = good.clone();
        b[19] = 3;
        assert_eq!(parse_status(&b), Err(BadStatus));
        for want in [b'x', 0, b'U', b'p'] {
            let mut b = good.clone();
            b[17] = want;
            assert_eq!(parse_status(&b), Err(BadStatus));
        }
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..20_000 {
            let mut b = [0u8; 20];
            for c in b.iter_mut() {
                *c = next() as u8;
            }
            if let Ok(r) = parse_status(&b) {
                let _ = classify(&r);
            }
            let n = (next() % 40) as usize;
            let v: Vec<u8> = (0..n).map(|_| next() as u8).collect();
            let _ = parse_status(&v);
        }
    }

    fn fifo(p: &Path) {
        rustix::fs::mknodat(
            rustix::fs::CWD,
            p,
            FileType::Fifo,
            Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
    }

    #[test]
    fn probe_cases() {
        let d = tempfile::tempdir().unwrap();
        let sup = d.path();
        assert_eq!(probe_ok(&sup.join("missing")), Probe::NoSupervisor);
        assert_eq!(read_state(&sup.join("missing")), RunState::Unsupervised);

        // FIFO without a reader: ENXIO.
        let ok = sup.join("ok");
        fifo(&ok);
        assert_eq!(probe_ok(sup), Probe::NoSupervisor);
        assert_eq!(read_state(sup), RunState::Unsupervised);

        // Reader held: alive; status read.
        let reader = open(
            &ok,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap();
        assert_eq!(probe_ok(sup), Probe::Alive);
        assert!(matches!(
            read_state(sup),
            RunState::Unknown(Unknown::Io(io::ErrorKind::NotFound))
        ));
        std::fs::write(sup.join("status"), fixture("running")).unwrap();
        assert!(matches!(
            read_state(sup),
            RunState::Running { pid: 5840, .. }
        ));
        std::fs::write(sup.join("status"), [0u8; 7]).unwrap();
        assert_eq!(read_state(sup), RunState::Unknown(Unknown::BadStatus));
        std::fs::write(sup.join("status"), [0u8; 21]).unwrap();
        assert_eq!(read_state(sup), RunState::Unknown(Unknown::BadStatus));
        drop(reader);
        // A sibling test may fork between our open and drop; the child holds a copy of the
        // read end until its exec closes it (CLOEXEC), so allow a short grace period.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while probe_ok(sup) == Probe::Alive && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(probe_ok(sup), Probe::NoSupervisor);
    }

    #[test]
    fn probe_regular_file_is_bad_status() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("ok"), b"").unwrap();
        assert_eq!(probe_ok(d.path()), Probe::Err(io::ErrorKind::InvalidData));
        assert_eq!(read_state(d.path()), RunState::Unknown(Unknown::BadStatus));
    }

    #[test]
    fn probe_eacces() {
        if rustix::process::getuid().is_root() {
            return; // root ignores modes
        }
        let d = tempfile::tempdir().unwrap();
        let ok = d.path().join("ok");
        fifo(&ok);
        let _reader = open(
            &ok,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap();
        std::fs::set_permissions(&ok, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert_eq!(probe_ok(d.path()), Probe::Denied);
        assert_eq!(
            read_state(d.path()),
            RunState::Unknown(Unknown::NoPermission)
        );
    }

    fn svc(name: &str) -> Service {
        Service {
            id: ServiceId {
                scope: Scope::System,
                name: name.into(),
            },
            dir: None,
            control_path: None,
            available: true,
            enabled: Enabled {
                default_rl: Link::Absent,
                active: Link::Dir,
                user: Link::Absent,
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

    fn snaps(services: Vec<Service>) -> Snapshot {
        Snapshot {
            services,
            active_runlevel: Some("default".into()),
            runlevels: vec![],
            user_svdirs: vec![],
            escalator: None,
            generation: 0,
            taken_at: UNIX_EPOCH,
            procs_hidden: false,
        }
    }

    fn snap(s: Service) -> Snapshot {
        snaps(vec![s])
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Feeds `(offset seconds, state)` pairs; wall clock = `epoch + offset`.
    fn feed(s: &Service, steps: &[(u64, RunState)]) -> (History, Instant) {
        let t0 = Instant::now();
        let epoch = UNIX_EPOCH + secs(1_000_000);
        let mut h = History::default();
        let mut last = t0;
        for (off, run) in steps {
            let mut s = s.clone();
            s.run = run.clone();
            last = t0 + secs(*off);
            h.record_at(&snap(s), last, epoch + secs(*off));
        }
        (h, last)
    }

    fn down_at(off: u64, want_up: bool) -> RunState {
        RunState::Down {
            since: UNIX_EPOCH + secs(1_000_000 + off),
            want_up,
        }
    }

    fn run_at(pid: u32, since_off: i64, got_term: bool) -> RunState {
        RunState::Running {
            pid,
            since: UNIX_EPOCH + secs((1_000_000 + since_off) as u64),
            paused: false,
            want_up: true,
            got_term,
        }
    }

    #[test]
    fn crash_loop_one_second_restart_pattern() {
        // down, age 0-1 s, want up, repeated every second.
        let s = svc("crash");
        let (h, now) = feed(
            &s,
            &[
                (0, down_at(0, true)),
                (1, down_at(1, true)),
                (2, down_at(2, true)),
            ],
        );
        assert_eq!(problems(&s, &h, now), vec![Problem::CrashLoop]);
        // Two fast samples are not enough.
        let (h, now) = feed(&s, &[(0, down_at(0, true)), (1, down_at(1, true))]);
        assert!(problems(&s, &h, now).is_empty());
    }

    #[test]
    fn crash_loop_not_when_down_long_or_wanted_down() {
        let s = svc("x");
        let stale = RunState::Down {
            since: UNIX_EPOCH + secs(10),
            want_up: true,
        };
        let (h, now) = feed(&s, &[(0, stale.clone()), (1, stale.clone()), (2, stale)]);
        assert!(problems(&s, &h, now).is_empty());
        let (h, now) = feed(
            &s,
            &[
                (0, down_at(0, false)),
                (1, down_at(1, false)),
                (2, down_at(2, false)),
            ],
        );
        assert!(problems(&s, &h, now).is_empty());
    }

    #[test]
    fn crash_loop_pid_changes_in_run_state() {
        // Synthetic (UNVERIFIED on a real system): long-lived pids changing twice.
        let s = svc("x");
        let (h, now) = feed(
            &s,
            &[
                (0, run_at(10, -500, false)),
                (1, run_at(11, -500, false)),
                (2, run_at(12, -500, false)),
            ],
        );
        assert_eq!(problems(&s, &h, now), vec![Problem::CrashLoop]);
        // A single restart (through pid 0) is not a loop.
        let (h, now) = feed(
            &s,
            &[
                (0, run_at(10, -500, false)),
                (1, down_at(100, true)),
                (2, run_at(11, -500, false)),
            ],
        );
        assert!(problems(&s, &h, now).is_empty());
    }

    #[test]
    fn crash_loop_window_is_last_five() {
        let s = svc("x");
        let mut steps = vec![(0, down_at(0, true)), (1, down_at(1, true))];
        for i in 2..8 {
            steps.push((i, run_at(10, -500, false)));
        }
        let (h, now) = feed(&s, &steps);
        assert!(problems(&s, &h, now).is_empty());
    }

    #[test]
    fn finish_stuck_uses_first_seen_not_status_timestamp() {
        let s = svc("x");
        // Status timestamp is the run start, far in the past.
        let fin = RunState::Finishing {
            pid: 9,
            since: UNIX_EPOCH + secs(5),
        };
        let steps =
            |upto: u64| -> Vec<(u64, RunState)> { (0..=upto).map(|i| (i, fin.clone())).collect() };
        let (h, now) = feed(&s, &steps(0));
        assert!(problems(&s, &h, now).is_empty(), "must not fire at once");
        let (h, now) = feed(&s, &steps(9));
        assert!(problems(&s, &h, now).is_empty());
        let (h, now) = feed(&s, &steps(10));
        assert_eq!(problems(&s, &h, now), vec![Problem::FinishStuck]);
        // Leaving and re-entering finish resets the clock.
        let mut st = steps(8);
        st.push((9, run_at(9, -50, false)));
        st.push((10, fin.clone()));
        let (h, now) = feed(&s, &st);
        assert!(problems(&s, &h, now).is_empty());
    }

    #[test]
    fn term_ignored_after_ten_seconds() {
        let s = svc("x");
        let t = |i| (i, run_at(4, -500, true));
        let (h, now) = feed(&s, &[t(0), t(9)]);
        assert!(problems(&s, &h, now).is_empty());
        let (h, now) = feed(&s, &[t(0), t(5), t(10)]);
        assert_eq!(problems(&s, &h, now), vec![Problem::TermIgnored]);
        let (h, now) = feed(&s, &[t(0), (5, run_at(4, -500, false)), t(10)]);
        assert!(problems(&s, &h, now).is_empty());
    }

    #[test]
    fn no_supervisor_after_fifteen_seconds_only_if_enabled() {
        let s = svc("x");
        let u = |i| (i, RunState::Unsupervised);
        let (h, now) = feed(&s, &[u(0), u(14)]);
        assert!(problems(&s, &h, now).is_empty());
        let (h, now) = feed(&s, &[u(0), u(15)]);
        assert_eq!(problems(&s, &h, now), vec![Problem::NoSupervisor]);
        let mut off = s.clone();
        off.enabled.active = Link::Absent;
        let (h, now) = feed(&off, &[u(0), u(15)]);
        assert!(problems(&off, &h, now).is_empty());
    }

    #[test]
    fn static_problems_and_log_down() {
        let h = History::default();
        let now = Instant::now();
        let mut s = svc("bad name");
        s.dir = Some(PathBuf::from("/etc/sv/x"));
        s.available = false;
        s.untrusted = vec![PathBuf::from("/etc/sv/x/run")];
        s.enabled.default_rl = Link::Symlink {
            target: "/nope".into(),
            dangling: true,
        };
        assert_eq!(
            problems(&s, &h, now),
            vec![
                Problem::RunMissing,
                Problem::DanglingLink,
                Problem::InvalidName,
                Problem::Untrusted
            ]
        );

        let mut s = svc("x");
        s.run = run_at(1, -100, false);
        s.log = Some(RunState::Unsupervised);
        assert_eq!(problems(&s, &h, now), vec![Problem::LogDown]);
        s.run = RunState::Unsupervised;
        assert!(problems(&s, &h, now).is_empty());

        // Orphaned: supervised but in no active svdir; also via the /proc hint.
        let mut s = svc("x");
        s.enabled.active = Link::Absent;
        s.run = run_at(1, -100, false);
        assert_eq!(problems(&s, &h, now), vec![Problem::Orphaned]);
        s.run = RunState::Unknown(Unknown::NoPermission);
        s.supervisor_hint = true;
        assert_eq!(problems(&s, &h, now), vec![Problem::Orphaned]);
    }

    #[test]
    fn log_crash_loop_is_log_down() {
        let main = svc("x");
        let t0 = Instant::now();
        let epoch = UNIX_EPOCH + secs(1_000_000);
        let mut h = History::default();
        let mut last = t0;
        for i in 0..3 {
            let mut s = main.clone();
            s.run = run_at(1, -100, false);
            s.log = Some(down_at(i, true));
            last = t0 + secs(i);
            h.record_at(&snap(s), last, epoch + secs(i));
        }
        assert_eq!(problems(&main, &h, last), vec![Problem::LogDown]);
    }

    #[test]
    fn history_forgets_removed_services() {
        let s = svc("x");
        let (mut h, now) = feed(&s, &[(0, down_at(0, true))]);
        assert_eq!(h.entries.len(), 1);
        h.record_at(&snaps(vec![]), now, SystemTime::now());
        assert!(h.entries.is_empty());
    }

    const NONCE: &str = "0123456789abcdef0123456789abcdef";

    fn hex(name: &str) -> String {
        fixture(name).iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn parse_privileged_blocks() {
        let out = format!(
            "noise\n@@runkit {NONCE} svc a\nrun: /x/a: (pid 5840) 1s\n{}\n\
             @@runkit {NONCE} svc b\ndown: /x/b: 1s, normally up, want up\n{}\n\
             @@runkit {NONCE} svc c\nfail: /x/c: runsv not running\n{}\n\
             @@runkit {NONCE} svc d\nrun: /x/d: (pid 1) 1s\n\n\
             @@runkit {NONCE} svc e\nweird\n{}\n\
             @@runkit {NONCE} svc f\nrun: /x/f: (pid 1) 1s\nzz\n\
             @@runkit {NONCE} done\n",
            hex("running"),
            hex("crash-loop-1"),
            hex("stale-after-runsv-exit"),
            hex("running"),
        );
        let got = parse_privileged(&out, NONCE);
        let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a", "b", "c", "d", "e", "f"]);
        assert!(matches!(got[0].1, RunState::Running { pid: 5840, .. }));
        assert!(matches!(got[1].1, RunState::Down { want_up: true, .. }));
        assert_eq!(got[2].1, RunState::Unsupervised);
        assert_eq!(got[3].1, RunState::Unknown(Unknown::NoPermission));
        assert_eq!(got[4].1, RunState::Unknown(Unknown::BadStatus));
        assert_eq!(got[5].1, RunState::Unknown(Unknown::BadStatus));
        // Prefix disagreeing with the decoded state is not trusted.
        let out = format!(
            "@@runkit {NONCE} svc a\ndown: /x/a: 1s\n{}\n",
            hex("running")
        );
        assert_eq!(
            parse_privileged(&out, NONCE)[0].1,
            RunState::Unknown(Unknown::BadStatus)
        );
    }

    #[test]
    fn parse_privileged_ignores_wrong_or_missing_nonce() {
        let other = "fedcba9876543210fedcba9876543210";
        let body = format!("run: /x/a: (pid 5840) 1s\n{}\n", hex("running"));
        let out = format!(
            "@@runkit {other} svc a\n{body}@@runkit svc b\n{body}@@runkit  svc c\n{body}svc d\n{body}"
        );
        assert!(parse_privileged(&out, NONCE).is_empty());
        assert!(parse_privileged(&out, "short").is_empty());
        // Forged marker inside a block body voids that block only.
        let out = format!(
            "@@runkit {NONCE} svc a\n@@runkit {NONCE} svc b\nrun: /x/b: (pid 5840) 1s\n{}\n",
            hex("running")
        );
        let got = parse_privileged(&out, NONCE);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "b");
    }
}
