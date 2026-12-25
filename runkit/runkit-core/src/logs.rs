//! Log location, tail and follow, TAI64N.
//!
//! `locate` only reads `log/run` as text and never executes it. Log files are opened with the same
//! non-blocking, no-follow, regular-file rule as [`read_bounded`](crate::paths::read_bounded), so a
//! FIFO planted in place of `current` cannot hang the worker.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::fs::{FileType, Mode, OFlags, fstat, open};

use crate::model::display_safe;
use crate::paths::{Paths, read_bounded};

/// `log/run` is read up to this size; larger files are treated as unreadable.
const RUN_MAX: usize = 64 * 1024;
/// Lines longer than this are cut (before escaping).
const LINE_MAX: usize = 4096;
/// One `follow` call reads at most this much; the rest comes on the next poll.
const FOLLOW_MAX: u64 = 1024 * 1024;
/// TAI64 label of the Unix epoch, as svlogd computes it (`2^62 + 10`, no leap seconds).
const TAI_EPOCH: u64 = (1 << 62) + 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogSource {
    /// No `log/` dir: "no log dir (output goes to the console)".
    None,
    Dirs(Vec<PathBuf>),
    Syslog {
        tag: Option<String>,
    },
    /// `log/run` text whose target is computed at runtime (`$`, backtick, `$(`).
    Dynamic(String),
}

/// What to say about lines that are not the service's own log: the engine sends it for a
/// service that has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogOrigin {
    /// Above the lines: where they come from and what they were filtered by. `None` when there
    /// is no system log to read, and so nothing is followed.
    pub heading: Option<String>,
    /// Instead of [`empty_note`] while there are no lines.
    pub empty: String,
}

/// Read position in a log file: inode and byte offset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    ino: u64,
    off: u64,
}

fn unquote(t: &str) -> &str {
    t.trim_matches(['"', '\''])
}

/// Splits `log/run` text into commands of whitespace tokens: comments are dropped, and `;`, `&&`,
/// `||`, `|` and newlines end a command. Quotes are not interpreted beyond trimming.
pub(crate) fn commands(text: &str) -> Vec<Vec<&str>> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut cur: Vec<&str> = Vec::new();
        for tok in line.split_whitespace() {
            if tok.starts_with('#') {
                break;
            }
            let mut rest = tok;
            // Peel separators glued to a token, e.g. `foo;` or `a&&b`.
            while let Some(i) = rest.find([';', '&', '|']) {
                let (head, tail) = rest.split_at(i);
                // `2>&1` is a redirection, not a separator.
                if tail.starts_with('&') && !tail.starts_with("&&") && head.ends_with('>') {
                    break;
                }
                if !head.is_empty() {
                    cur.push(head);
                }
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                rest = tail.trim_start_matches([';', '&', '|']);
            }
            if !rest.is_empty() {
                cur.push(rest);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// `>file`, `2>&1`, `>>f`, `<f` and friends in one token.
pub(crate) fn is_redirection(t: &str) -> bool {
    t.trim_start_matches(|c: char| c.is_ascii_digit())
        .starts_with(['>', '<'])
}

fn dynamic(s: &str) -> bool {
    s.contains(['$', '`'])
}

pub(crate) fn base(t: &str) -> &str {
    let t = unquote(t);
    t.rsplit('/').next().unwrap_or(t)
}

enum Found {
    Svlogd(String),
    Vlogger(Option<String>),
}

/// The log sink named by the first `svlogd`/`vlogger` command in `text`, if any.
fn find_sink(text: &str) -> Option<Found> {
    for cmd in commands(text) {
        let Some(i) = cmd
            .iter()
            .position(|t| matches!(base(t), "svlogd" | "vlogger"))
        else {
            continue;
        };
        let args = &cmd[i + 1..];
        if base(cmd[i]) == "vlogger" {
            let mut tag = None;
            let mut it = args.iter();
            while let Some(a) = it.next() {
                if *a == "-t" {
                    tag = it.next().map(|v| unquote(v).to_string());
                } else if let Some(v) = a.strip_prefix("-t") {
                    tag = Some(unquote(v).to_string());
                }
            }
            return Some(Found::Vlogger(tag));
        }
        let mut dir = None;
        let mut skip_next = false;
        for a in args {
            if skip_next {
                skip_next = false;
            } else if matches!(*a, ">" | ">>" | "<" | "2>" | "2>>" | "1>" | "1>>") {
                skip_next = true;
            } else if !a.starts_with('-') && !is_redirection(a) {
                dir = Some(unquote(a).to_string());
            }
        }
        // `$(cat x)` splits into several tokens, so any dynamic argument makes the target dynamic.
        if args.iter().any(|a| dynamic(a)) {
            dir = Some("$".into());
        }
        return Some(Found::Svlogd(dir.unwrap_or_default()));
    }
    None
}

/// Finds where `dir`'s log goes by reading (never executing) `log/run`.
pub fn locate(dir: &Path, paths: &Paths) -> LogSource {
    let log = dir.join("log");
    let Ok(run) = paths.resolve(&log.join("run")) else {
        return LogSource::None;
    };
    let Ok(bytes) = read_bounded(&run, RUN_MAX) else {
        return LogSource::None;
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    match find_sink(&text) {
        Some(Found::Vlogger(tag)) => LogSource::Syslog { tag },
        Some(Found::Svlogd(arg)) if dynamic(&arg) => LogSource::Dynamic(text),
        Some(Found::Svlogd(arg)) if arg.is_empty() => LogSource::None,
        Some(Found::Svlogd(arg)) => {
            // runit starts log/run in the log dir, so relative targets start there.
            let abs = if arg.starts_with('/') {
                paths.at(&arg)
            } else {
                log.join(&arg)
            };
            let dirs = expand(&abs);
            if dirs.is_empty() {
                LogSource::None
            } else {
                LogSource::Dirs(dirs)
            }
        }
        None if commands(&text).iter().flatten().any(|t| dynamic(t)) => LogSource::Dynamic(text),
        None => LogSource::None,
    }
}

/// A trailing `*` expands via `read_dir` (directories only, sorted); anything else is literal.
fn expand(p: &Path) -> Vec<PathBuf> {
    let (Some(name), Some(parent)) = (p.file_name().and_then(|n| n.to_str()), p.parent()) else {
        return vec![p.to_path_buf()];
    };
    let Some(prefix) = name.strip_suffix('*') else {
        return vec![p.to_path_buf()];
    };
    let mut v: Vec<PathBuf> = std::fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .filter(|e| e.metadata().is_ok_and(|m| m.is_dir()))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Opens a regular file without blocking or following a final symlink.
fn open_regular(p: &Path) -> io::Result<File> {
    let fd = open(
        p,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    if FileType::from_raw_mode(fstat(&fd)?.st_mode) != FileType::RegularFile {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    Ok(File::from(fd))
}

fn hex(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(s, 16).ok()
}

/// `@` + 24 hex (TAI64N external form) to wall-clock time.
pub fn parse_tai64n(s: &str) -> Option<SystemTime> {
    let h = s.strip_prefix('@')?;
    if h.len() != 24 || !h.is_ascii() {
        return None;
    }
    let secs = hex(&h[..16])?.checked_sub(TAI_EPOCH)?;
    let nanos = u32::try_from(hex(&h[16..])?)
        .ok()
        .filter(|n| *n < 1_000_000_000)?;
    UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

/// `YYYY-MM-DD_HH:MM:SS.fffff` (svlogd `-tt` form, UTC).
pub(crate) fn fmt_utc(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let (days, sod) = ((d.as_secs() / 86400) as i64, d.as_secs() % 86400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}_{:02}:{:02}:{:02}.{:05}",
        sod / 3600,
        sod % 3600 / 60,
        sod % 60,
        d.subsec_nanos() / 10_000
    )
}

/// One raw line to display text: TAI64N prefix converted, capped, control characters escaped.
fn render(raw: &[u8]) -> String {
    let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
    let mut s = String::from_utf8_lossy(&raw[..raw.len().min(LINE_MAX)]).into_owned();
    if let Some(t) = s.get(..25).and_then(parse_tai64n) {
        s = format!("{}{}", fmt_utc(t), &s[25..]);
    }
    display_safe(&s).into_owned()
}

/// Complete lines in `buf` and the number of bytes they occupy (a partial last line is left).
fn lines(buf: &[u8]) -> (Vec<String>, usize) {
    let end = buf.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let v = buf[..end]
        .split_inclusive(|b| *b == b'\n')
        .map(|l| render(&l[..l.len() - 1]))
        .collect();
    (v, end)
}

/// Last `max_bytes` (default 64 KiB) of `file` as display-safe lines. A trailing line without a
/// newline is left for [`follow`]; a first line cut by the window is dropped.
pub fn tail(file: &Path, max_bytes: u64) -> io::Result<(Vec<String>, Cursor)> {
    let mut f = open_regular(file)?;
    let md = f.metadata()?;
    let start = md.len().saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    (&mut f).take(md.len() - start).read_to_end(&mut buf)?;
    let skip = if start > 0 {
        buf.iter()
            .position(|b| *b == b'\n')
            .map_or(buf.len(), |i| i + 1)
    } else {
        0
    };
    let (out, used) = lines(&buf[skip..]);
    Ok((
        out,
        Cursor {
            ino: md.ino(),
            off: start + (skip + used) as u64,
        },
    ))
}

/// New lines since `c`; inode change or shrink reopens from 0.
pub fn follow(file: &Path, c: &mut Cursor) -> io::Result<Vec<String>> {
    let mut f = match open_regular(file) {
        Ok(f) => f,
        // Mid-rotation gap: nothing yet.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let md = f.metadata()?;
    if md.ino() != c.ino || md.len() < c.off {
        *c = Cursor {
            ino: md.ino(),
            off: 0,
        };
    }
    f.seek(SeekFrom::Start(c.off))?;
    let mut buf = Vec::new();
    (&mut f)
        .take((md.len() - c.off).min(FOLLOW_MAX))
        .read_to_end(&mut buf)?;
    let (out, used) = lines(&buf);
    c.off += used as u64;
    Ok(out)
}

/// One page of older lines holds at most this much, so a log of any size costs the same memory.
const PAGE_BYTES: u64 = 64 * 1024;
/// And at most this many lines: the graphical UI draws all of them.
const PAGE_LINES: usize = 1000;

/// Where older lines end: a file and a byte offset in it. The inode, not the name, because a
/// rotation renames `current`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogPos {
    ino: u64,
    off: u64,
}

/// A page of older lines of one file of the log directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogPage {
    /// What was asked for, see [`older_page`].
    pub before: Option<LogPos>,
    pub lines: Vec<String>,
    /// Display-safe name of the file the lines are from.
    pub file: String,
    /// Where the lines before these end.
    pub from: LogPos,
    pub more: bool,
}

/// Which page of older lines a frontend shows. Empty while it shows the live log.
#[derive(Debug, Clone, Default)]
pub struct LogPager {
    /// The pages gone through, newest first: the last one is on screen.
    pages: Vec<LogPage>,
    waiting: bool,
}

impl LogPager {
    /// The page on screen, `None` while the live log is shown.
    pub fn page(&self) -> Option<&LogPage> {
        self.pages.last()
    }

    /// The `before` to ask for to go further back; `None` when there is nothing older.
    pub fn older(&mut self) -> Option<Option<LogPos>> {
        let before = match self.pages.last() {
            None => None,
            Some(p) if p.more => Some(p.from),
            Some(_) => return None,
        };
        self.waiting = true;
        Some(before)
    }

    /// Goes one page forward: `Some(before)` is the page to ask for, `None` means the live log.
    pub fn newer(&mut self) -> Option<Option<LogPos>> {
        self.pages.pop();
        let before = self.pages.last().map(|p| p.before);
        self.waiting = before.is_some();
        before
    }

    /// Takes an answer of the engine; false when it is not to be shown.
    pub fn accept(&mut self, page: &LogPage) -> bool {
        if !std::mem::take(&mut self.waiting) || page.lines.is_empty() {
            return false;
        }
        if self.pages.last().is_some_and(|p| p.before == page.before) {
            self.pages.pop();
        }
        // only what is needed to move between pages is kept, not their lines
        self.pages.push(LogPage {
            lines: Vec::new(),
            ..page.clone()
        });
        true
    }
}

/// The files of a log directory, oldest first: svlogd's `@<tai64n>` names sort by time.
fn history(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with('@'))
        .map(|e| e.path())
        .collect();
    files.sort();
    files.push(dir.join("current"));
    Ok(files)
}

/// What compressed a file, told from its first bytes (an svlogd processor keeps the `.s` name).
fn compression(f: &mut File) -> io::Result<Option<&'static str>> {
    let mut head = Vec::new();
    f.seek(SeekFrom::Start(0))?;
    f.take(6).read_to_end(&mut head)?;
    let known: [(&[u8], &str); 4] = [
        (b"\x1f\x8b", "gzip"),
        (b"\x28\xb5\x2f\xfd", "zstd"),
        (b"\xfd7zXZ\x00", "xz"),
        (b"BZh", "bzip2"),
    ];
    Ok(known
        .iter()
        .find(|(magic, _)| head.starts_with(magic))
        .map(|k| k.1))
}

/// The lines of `f` that end at `end`, within both limits, and the offset of the first one.
fn window(f: &mut File, end: u64) -> io::Result<(Vec<String>, u64)> {
    let start = end.saturating_sub(PAGE_BYTES);
    // one byte more, to see whether the window begins on a line
    let from = start.saturating_sub(1);
    f.seek(SeekFrom::Start(from))?;
    let mut buf = Vec::new();
    f.take(end - from).read_to_end(&mut buf)?;
    // a line longer than a page is shown cut, so that the pages still move on
    let skip = match buf.iter().position(|b| *b == b'\n') {
        _ if start == 0 => 0,
        Some(i) if i + 1 < buf.len() => i + 1,
        _ => usize::from(!buf.is_empty()),
    };
    let all: Vec<&[u8]> = buf[skip..].split_inclusive(|b| *b == b'\n').collect();
    let drop = all.len().saturating_sub(PAGE_LINES);
    let dropped: usize = all[..drop].iter().map(|l| l.len()).sum();
    let lines = all[drop..]
        .iter()
        .map(|l| render(l.strip_suffix(b"\n").unwrap_or(l)))
        .collect();
    Ok((lines, from + (skip + dropped) as u64))
}

/// The page that ends at `before`, or at the end of `current`. It is empty when there is nothing
/// there any more (svlogd deletes the oldest files).
fn page(dir: &Path, before: Option<LogPos>) -> io::Result<LogPage> {
    let files = history(dir)?;
    let ino = |p: &PathBuf| std::fs::symlink_metadata(p).map(|m| m.ino()).ok();
    let at = match before {
        Some(b) => files.iter().position(|f| ino(f) == Some(b.ino)),
        None => files.len().checked_sub(1),
    };
    let nothing = LogPage {
        before,
        lines: Vec::new(),
        file: String::new(),
        from: before.unwrap_or(LogPos { ino: 0, off: 0 }),
        more: false,
    };
    let Some(at) = at else { return Ok(nothing) };
    let mut end = before.map(|b| b.off);
    for i in (0..=at).rev() {
        let mut f = match open_regular(&files[i]) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let md = f.metadata()?;
        let upto = end.take().unwrap_or(md.len()).min(md.len());
        if upto == 0 {
            continue;
        }
        let name = files[i].file_name().unwrap_or_default().to_string_lossy();
        let file = display_safe(&name).into_owned();
        let (lines, off) = match compression(&mut f)? {
            Some(kind) => {
                let note = format!(
                    "-- {file} is compressed ({kind}), not shown: {} --",
                    display_safe(&files[i].to_string_lossy())
                );
                (vec![note], 0)
            }
            None => window(&mut f, upto)?,
        };
        return Ok(LogPage {
            before,
            lines,
            file,
            from: LogPos { ino: md.ino(), off },
            more: off > 0 || i > 0,
        });
    }
    Ok(nothing)
}

/// Older lines of the log directory `dir`: those before `before`, or, for `None`, those before
/// the newest page (which the live view shows).
pub fn older_page(dir: &Path, before: Option<LogPos>) -> io::Result<LogPage> {
    if before.is_some() {
        return page(dir, before);
    }
    let newest = page(dir, None)?;
    let older = if newest.more {
        page(dir, Some(newest.from))?
    } else {
        LogPage {
            lines: Vec::new(),
            ..newest
        }
    };
    Ok(LogPage { before, ..older })
}

/// Why there may be nothing to show, from what the engine learned about the log source.
pub fn empty_note(log: Option<&LogSource>) -> &'static str {
    match log {
        Some(LogSource::Dynamic(_)) => {
            "log/run computes its target at runtime: runkit does not guess it, nothing to follow."
        }
        _ => "No log lines yet.",
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use super::*;
    use crate::testkit::FixtureRoot;
    use std::fs;
    use std::io::Write;

    fn numbered(range: std::ops::Range<u32>) -> String {
        range.map(|i| format!("line {i:07}\n")).collect()
    }

    /// Walks back to the oldest line, as the pager of a frontend does.
    fn walk(dir: &Path) -> Vec<LogPage> {
        let mut pager = LogPager::default();
        let mut out = vec![];
        while let Some(before) = pager.older() {
            let page = older_page(dir, before).unwrap();
            if !pager.accept(&page) {
                break;
            }
            out.push(page);
        }
        out
    }

    #[test]
    fn older_pages_reach_every_rotated_line_in_order() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        fs::write(p("@4000000000000001.s"), numbered(0..3000)).unwrap();
        fs::write(p("@4000000000000002.s"), numbered(3000..20000)).unwrap();
        fs::write(p("current"), numbered(20000..20010)).unwrap();
        fs::write(p("lock"), "not a log").unwrap();

        let pages = walk(d.path());
        for page in &pages {
            assert!(page.lines.len() <= PAGE_LINES, "{}", page.lines.len());
        }
        // `current` is all on the live view; everything before it is reached once
        let got: Vec<&String> = pages.iter().rev().flat_map(|p| &p.lines).collect();
        let want = numbered(0..20000);
        assert_eq!(got, want.lines().collect::<Vec<_>>());
        assert_eq!(pages[0].file, "@4000000000000002.s");
        assert!(!pages.last().unwrap().more);
    }

    #[test]
    fn a_rotation_between_two_pages_loses_nothing() {
        let d = tempfile::tempdir().unwrap();
        let current = d.path().join("current");
        fs::write(&current, numbered(0..5000)).unwrap();
        let first = older_page(d.path(), None).unwrap();
        assert_eq!(first.lines.last().unwrap(), "line 0003999");
        fs::rename(&current, d.path().join("@4000000000000001.s")).unwrap();
        fs::write(&current, numbered(5000..5001)).unwrap();
        let second = older_page(d.path(), Some(first.from)).unwrap();
        assert_eq!(second.lines.last().unwrap(), "line 0002999");
        assert_eq!(second.file, "@4000000000000001.s");
    }

    #[test]
    fn compressed_files_are_named_not_shown() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("@4000000000000001.s"), "old\n").unwrap();
        fs::write(
            d.path().join("@4000000000000002.s"),
            b"\x1f\x8b\x08\x00garbage",
        )
        .unwrap();
        fs::write(d.path().join("current"), "new\n").unwrap();
        let pages = walk(d.path());
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].lines.len(), 1);
        assert!(pages[0].lines[0].contains("@4000000000000002.s is compressed (gzip)"));
        assert_eq!(pages[1].lines, ["old"]);
    }

    #[test]
    fn a_line_longer_than_a_page_does_not_stop_the_walk() {
        let d = tempfile::tempdir().unwrap();
        let long = "x".repeat(3 * PAGE_BYTES as usize);
        fs::write(
            d.path().join("@4000000000000001.s"),
            format!("first\n{long}\n"),
        )
        .unwrap();
        fs::write(d.path().join("current"), "new\n").unwrap();
        let pages = walk(d.path());
        assert_eq!(pages.last().unwrap().lines.first().unwrap(), "first");
        assert!(pages.len() < 6, "{}", pages.len());
    }

    #[test]
    fn the_pager_walks_back_and_forward() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("current"), numbered(0..2500)).unwrap();
        let mut pager = LogPager::default();
        let ask = |pager: &mut LogPager, before| {
            let page = older_page(d.path(), before).unwrap();
            assert!(pager.accept(&page));
            page.lines[0].clone()
        };
        let b = pager.older().unwrap();
        assert_eq!(ask(&mut pager, b), "line 0000500");
        let b = pager.older().unwrap();
        assert_eq!(ask(&mut pager, b), "line 0000000");
        assert_eq!(pager.older(), None, "nothing older");
        let b = pager.newer().unwrap();
        assert_eq!(ask(&mut pager, b), "line 0000500");
        assert_eq!(pager.newer(), None, "back to the live log");
        assert!(pager.page().is_none());
    }

    fn locate_text(text: &str) -> (LogSource, FixtureRoot) {
        let mut fx = FixtureRoot::new();
        fx.available("svc").log_run("svc");
        let run = fx.root().join("etc/sv/svc/log/run");
        fs::write(&run, text).unwrap();
        let p = fx.paths();
        (locate(&fx.root().join("etc/sv/svc"), &p), fx)
    }

    fn dirs(fx: &FixtureRoot, rel: &[&str]) -> LogSource {
        LogSource::Dirs(rel.iter().map(|r| fx.root().join(r)).collect())
    }

    #[test]
    fn svlogd_forms() {
        let (s, fx) = locate_text("#!/bin/sh\nexec svlogd -tt /var/log/foo\n");
        assert_eq!(s, dirs(&fx, &["var/log/foo"]));
        let (s, fx) =
            locate_text("#!/bin/sh\nexec svlogd -v -r _ -l 100 -b 4096 -ttt /var/log/a\n");
        assert_eq!(s, dirs(&fx, &["var/log/a"]));
        let (s, fx) = locate_text("exec 2>&1\nexec svlogd -tt ./main\n");
        assert_eq!(s, dirs(&fx, &["etc/sv/svc/log/main"]));
        let (s, fx) = locate_text("exec svlogd \"/var/log/q\"\n");
        assert_eq!(s, dirs(&fx, &["var/log/q"]));
    }

    #[test]
    fn chpst_prefix() {
        let (s, fx) = locate_text("#!/bin/sh\nexec chpst -u log:log svlogd -tt /var/log/foo\n");
        assert_eq!(s, dirs(&fx, &["var/log/foo"]));
        let (s, fx) = locate_text("exec chpst -b foo -u _log:_log /usr/bin/svlogd /var/log/bar");
        assert_eq!(s, dirs(&fx, &["var/log/bar"]));
    }

    #[test]
    fn socklog_glob_and_comment() {
        let mut fx = FixtureRoot::new();
        fx.available("sock").log_run("sock");
        for d in ["var/log/socklog/kernel", "var/log/socklog/everything"] {
            fs::create_dir_all(fx.root().join(d)).unwrap();
        }
        fs::write(fx.root().join("var/log/socklog/file"), "").unwrap();
        fs::write(
            fx.root().join("etc/sv/sock/log/run"),
            "#!/bin/sh\nexec svlogd -ttt /var/log/socklog/* #2>/dev/tty12\n",
        )
        .unwrap();
        assert_eq!(
            locate(&fx.root().join("etc/sv/sock"), &fx.paths()),
            dirs(
                &fx,
                &["var/log/socklog/everything", "var/log/socklog/kernel"]
            )
        );
    }

    #[test]
    fn vlogger() {
        let (s, _) = locate_text("#!/bin/sh\nexec vlogger -t dbus -p daemon\n");
        assert_eq!(
            s,
            LogSource::Syslog {
                tag: Some("dbus".into())
            }
        );
        let (s, _) = locate_text("exec vlogger -tpolkitd -p daemon\n");
        assert_eq!(
            s,
            LogSource::Syslog {
                tag: Some("polkitd".into())
            }
        );
        let (s, _) = locate_text("exec vlogger\n");
        assert_eq!(s, LogSource::Syslog { tag: None });
    }

    #[test]
    fn dynamic_targets() {
        for t in [
            "exec svlogd -tt /var/log/$SVNAME\n",
            "exec svlogd -tt `cat /etc/logdir`\n",
            "exec svlogd -tt $(cat /etc/logdir)\n",
            "exec $LOGGER\n",
        ] {
            let (s, _) = locate_text(t);
            assert_eq!(s, LogSource::Dynamic(t.to_string()), "{t}");
        }
    }

    #[test]
    fn comments_and_redirections_and_separators() {
        let (s, fx) =
            locate_text("# exec svlogd /nope/$X\nexec svlogd -tt /var/log/r 2>&1 >/dev/null\n");
        assert_eq!(s, dirs(&fx, &["var/log/r"]));
        let (s, fx) = locate_text("exec svlogd -tt /var/log/s 2> /dev/null # trailing $x\n");
        assert_eq!(s, dirs(&fx, &["var/log/s"]));
        let (s, fx) = locate_text("sv check x;exec svlogd -tt /var/log/t&&true\n");
        assert_eq!(s, dirs(&fx, &["var/log/t"]));
        let (s, _) = locate_text("# only a comment with $VAR\nexec true\n");
        assert_eq!(s, LogSource::None);
    }

    #[test]
    fn no_log_dir() {
        let mut fx = FixtureRoot::new();
        fx.available("plain");
        assert_eq!(
            locate(&fx.root().join("etc/sv/plain"), &fx.paths()),
            LogSource::None
        );
    }

    #[test]
    fn log_run_fifo_does_not_block() {
        let mut fx = FixtureRoot::new();
        fx.available("f")
            .log_run("f")
            .fifo_instead_of("f", "log/run");
        assert_eq!(
            locate(&fx.root().join("etc/sv/f"), &fx.paths()),
            LogSource::None
        );
    }

    #[test]
    fn locate_never_panics_on_arbitrary_text() {
        // Deterministic xorshift over a shell-ish token alphabet (no proptest dependency).
        let toks = [
            "svlogd",
            "vlogger",
            "chpst",
            "exec",
            "-tt",
            "-t",
            "-u",
            "log:log",
            "/var/log/x",
            "*",
            "/",
            "..",
            "$",
            "`",
            "$(",
            "#",
            ";",
            "&&",
            "|",
            "2>&1",
            ">",
            "\n",
            " ",
            "'",
            "\"",
            "é",
            "\u{1b}",
            "\0",
            "-",
            "/var/log/a/*",
            "./m",
        ];
        let mut fx = FixtureRoot::new();
        fx.available("p").log_run("p");
        let run = fx.root().join("etc/sv/p/log/run");
        let (paths, svc) = (fx.paths(), fx.root().join("etc/sv/p"));
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..2000 {
            let mut text = String::new();
            for _ in 0..(x % 24) {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                text.push_str(toks[(x % toks.len() as u64) as usize]);
                if x & 0x100 != 0 {
                    text.push(' ');
                }
            }
            fs::write(&run, &text).unwrap();
            match locate(&svc, &paths) {
                LogSource::Dirs(d) => assert!(!d.is_empty()),
                LogSource::Dynamic(t) => assert_eq!(t, text),
                _ => {}
            }
        }
    }

    #[test]
    fn tai64n() {
        // 2^62 + 10 + 1_000_000_000 s, 500 ms.
        let t = parse_tai64n("@400000003b9aca0a1dcd6500").unwrap();
        assert_eq!(
            t.duration_since(UNIX_EPOCH).unwrap(),
            Duration::new(1_000_000_000, 500_000_000)
        );
        assert_eq!(fmt_utc(t), "2001-09-09_01:46:40.50000");
        assert_eq!(parse_tai64n("@4000000000000000000000000"), None);
        assert_eq!(parse_tai64n("400000003b9aca0a1dcd6500"), None);
        assert_eq!(parse_tai64n("@400000003b9aca0a1dcd650"), None);
        assert_eq!(parse_tai64n("@400000003b9aca0a3b9aca00"), None);
        assert_eq!(parse_tai64n("@40000000zb9aca0a1dcd6500"), None);
        assert_eq!(parse_tai64n("@ééééééééééééé"), None);
        assert_eq!(parse_tai64n("@0000000000000000ffffffff"), None);
    }

    fn write(p: &Path, s: &str) {
        fs::write(p, s).unwrap();
    }

    #[test]
    fn tail_basic_and_window() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("current");
        write(
            &f,
            "one\ntwo\r\n@400000003b9aca0a1dcd6500 hi\x1b[0m\npartial",
        );
        let (l, c) = tail(&f, 64 * 1024).unwrap();
        assert_eq!(l, ["one", "two", "2001-09-09_01:46:40.50000 hi\\x1b[0m"]);
        // The partial line shows up once finished.
        fs::OpenOptions::new()
            .append(true)
            .open(&f)
            .unwrap()
            .write_all(b" done\n")
            .unwrap();
        let mut c = c;
        assert_eq!(follow(&f, &mut c).unwrap(), ["partial done"]);
        assert!(follow(&f, &mut c).unwrap().is_empty());
        // A window starting mid-line drops that line.
        let (l, _) = tail(&f, 14).unwrap();
        assert_eq!(l, ["partial done"]);
    }

    #[test]
    fn long_lines_are_capped() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("current");
        write(&f, &format!("{}\n", "a".repeat(10_000)));
        assert_eq!(tail(&f, 64 * 1024).unwrap().0[0].len(), LINE_MAX);
    }

    #[test]
    fn follow_rotation_by_rename_and_recreate() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("current");
        write(&f, "a\nb\n");
        let (_, mut c) = tail(&f, 1024).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&f)
            .unwrap()
            .write_all(b"c\n")
            .unwrap();
        assert_eq!(follow(&f, &mut c).unwrap(), ["c"]);
        fs::rename(&f, d.path().join("@old.s")).unwrap();
        assert!(follow(&f, &mut c).unwrap().is_empty()); // gap: no current yet
        write(&f, "x\ny\n");
        assert_eq!(follow(&f, &mut c).unwrap(), ["x", "y"]);
    }

    #[test]
    fn follow_truncation() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("current");
        write(&f, "long line one\nlong line two\n");
        let (_, mut c) = tail(&f, 1024).unwrap();
        // Truncate in place (same inode, smaller than the cursor).
        write(&f, "new\n");
        assert_eq!(follow(&f, &mut c).unwrap(), ["new"]);
    }

    #[test]
    fn fifo_in_place_of_current_does_not_block() {
        let mut fx = FixtureRoot::new();
        fx.available("q").fifo_instead_of("q", "current");
        let f = fx.root().join("etc/sv/q/current");
        assert!(tail(&f, 1024).is_err());
        assert!(follow(&f, &mut Cursor::default()).is_err());
    }

    #[test]
    fn symlinked_current_is_refused() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("real"), "secret\n");
        std::os::unix::fs::symlink(d.path().join("real"), d.path().join("current")).unwrap();
        assert!(tail(&d.path().join("current"), 1024).is_err());
    }
}
