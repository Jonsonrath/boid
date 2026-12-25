//! Frame layout (header tabs, body, footer), theme and the badge helpers the screens share.
//!
//! Colours stay inside the 16 ANSI colours and never carry meaning alone: every state also has a
//! symbol and a word. Secondary text uses `DIM`, not a grey that vanishes on some palettes.

pub mod config;
pub mod confirm;
pub mod dashboard;
pub mod detail;
pub mod diagnostics;
pub mod help;
pub mod list;
pub mod logs;
pub mod settings;
pub mod snapshots;
pub mod xbps;

use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Tabs, Wrap};
use runkit_core::{Link, Problem, RunState, Scope, Service, Unknown, display_safe};

use crate::app::{App, Level, Screen};
use crate::xbps::Tab as XbpsTab;

pub const MIN_WIDTH: u16 = 40;
pub const MIN_HEIGHT: u16 = 10;

pub const OK: Style = Style::new().fg(Color::Green);
pub const WARN: Style = Style::new().fg(Color::Yellow);
pub const BAD: Style = Style::new().fg(Color::Red);
pub const ACCENT: Style = Style::new().fg(Color::Cyan);
pub const DIM: Style = Style::new().add_modifier(Modifier::DIM);
pub const BOLD: Style = Style::new().add_modifier(Modifier::BOLD);
/// Cursor row: reversed video works on every terminal, colour or not.
pub const CURSOR: Style = Style::new().add_modifier(Modifier::REVERSED);
/// Cursor marker column: the second cue besides reversed video (visible without colour).
pub const MARK: &str = "› ";
pub const NO_MARK: &str = "  ";

/// Draws the whole frame. Pure: the output depends only on `app`.
pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let msg = format!(
            "terminal too small ({}x{}), need 80x24",
            area.width, area.height
        );
        f.render_widget(Paragraph::new(msg).wrap(Wrap { trim: true }), area);
        return;
    }
    let hint_rows = if area.height >= 20 { 2 } else { 1 };
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1 + hint_rows),
    ])
    .areas(area);
    app.view.set((body.width, body.height));
    render_header(f, header, app);
    match app.screen {
        Screen::Dashboard => dashboard::render(f, body, app),
        Screen::Services => list::render(f, body, app),
        Screen::Details => detail::render(f, body, app),
        Screen::Logs => logs::render(f, body, app),
        Screen::Config => config::render(f, body, app),
        Screen::Diagnostics => diagnostics::render(f, body, app),
        Screen::Settings => settings::render(f, body, app),
        Screen::Xbps => xbps::render(f, body, app),
        Screen::Snapshots => snapshots::render(f, body, app),
        Screen::Help => help::render(f, body, app),
    }
    render_footer(f, footer, app);
    if app.confirm.is_some() {
        confirm::render(f, area, app);
    }
    if app.no_color {
        for cell in &mut f.buffer_mut().content {
            cell.set_fg(Color::Reset).set_bg(Color::Reset);
        }
    }
}

fn render_header(f: &mut Frame, area: Rect, app: &App) {
    // Ten tabs only fit in 80 columns with shortened names.
    let narrow = area.width < 105;
    let titles: Vec<Line> = Screen::ALL
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let key = if *s == Screen::Help {
                "?".into()
            } else {
                (i + 1).to_string()
            };
            let title = if narrow { s.short_title() } else { s.title() };
            Line::from(format!("{key} {title}"))
        })
        .collect();
    let at = Screen::ALL
        .iter()
        .position(|s| *s == app.screen)
        .unwrap_or(0);
    let tabs = Tabs::new(titles)
        .select(at)
        .highlight_style(CURSOR.add_modifier(Modifier::BOLD))
        .padding("", "")
        .divider(" ");
    f.render_widget(tabs, area);
}

fn render_footer(f: &mut Frame, area: Rect, app: &App) {
    let [status, hints] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    f.render_widget(Paragraph::new(status_line(app, area.width)), status);
    let rows = pack_hints(
        &hints_for(app),
        usize::from(hints.width),
        usize::from(hints.height),
    );
    let lines: Vec<Line> = rows
        .into_iter()
        .map(|row| {
            let mut spans = Vec::new();
            for (k, d) in row {
                spans.push(Span::styled(
                    format!(" {k}"),
                    ACCENT.add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::raw(format!(" {d} ")));
            }
            Line::from(spans)
        })
        .collect();
    f.render_widget(Paragraph::new(lines), hints);
}

/// Cell width of a hint as drawn: ` key desc `.
fn hint_width((k, d): &(&str, &str)) -> usize {
    width(k) + width(d) + 3
}

/// Fills `rows` rows of `cols` cells with whole hints, in display order. Hints that do not fit are
/// dropped from the end of the priority order (the list order), and `?` is always kept, last.
fn pack_hints<'a>(
    hints: &[(&'a str, &'a str)],
    cols: usize,
    rows: usize,
) -> Vec<Vec<(&'a str, &'a str)>> {
    let fit = |chosen: &[(&'a str, &'a str)]| -> Option<Vec<Vec<(&'a str, &'a str)>>> {
        let mut out: Vec<Vec<(&str, &str)>> = vec![vec![]];
        let mut used = 0;
        for h in chosen {
            let w = hint_width(h);
            if used + w > cols && !out.last()?.is_empty() {
                out.push(vec![]);
                used = 0;
            }
            if out.len() > rows || w > cols {
                return None;
            }
            out.last_mut()?.push(*h);
            used += w;
        }
        Some(out)
    };
    let help = hints.iter().position(|(k, _)| *k == "?");
    let mut keep: Vec<bool> = hints
        .iter()
        .enumerate()
        .map(|(i, _)| Some(i) == help)
        .collect();
    let pick = |keep: &[bool]| -> Vec<(&'a str, &'a str)> {
        hints
            .iter()
            .zip(keep)
            .filter(|(_, k)| **k)
            .map(|(h, _)| *h)
            .collect()
    };
    for i in 0..hints.len() {
        if keep[i] {
            continue;
        }
        keep[i] = true;
        if fit(&pick(&keep)).is_none() {
            keep[i] = false;
        }
    }
    fit(&pick(&keep)).unwrap_or_default()
}

/// The newest message, else a one-line summary of where runkit is pointed.
fn status_line(app: &App, cols: u16) -> Line<'static> {
    if let Some(m) = &app.status {
        let (tag, style) = match m.level {
            Level::Info => ("INFO", Style::new()),
            Level::Warn => ("WARN", WARN),
            Level::Error => ("ERROR", BAD),
        };
        let room = usize::from(cols).saturating_sub(tag.len() + 4);
        return Line::from(vec![
            Span::styled(format!(" {tag}: "), style.add_modifier(Modifier::BOLD)),
            Span::styled(truncate(&m.text, room), style),
        ]);
    }
    let esc = app
        .escalator()
        .map_or("none".to_string(), |e| e.kind.name().to_string());
    let root = display_safe(&app.paths.root.to_string_lossy()).into_owned();
    let mode = if app.paths.root == std::path::Path::new("/") {
        String::new()
    } else {
        format!("  --root: privileged actions off, {root}")
    };
    let text = format!(" {} services  escalator: {esc}{mode}", app.services().len());
    Line::styled(truncate(&text, usize::from(cols)), DIM)
}

/// Key hints for the footer. The Services screen adapts to the row under the cursor.
fn hints_for(app: &App) -> Vec<(&'static str, &'static str)> {
    if app.confirm.is_some() {
        return vec![
            ("Enter", "confirm"),
            ("Esc", "cancel"),
            ("Up/Down", "scroll"),
        ];
    }
    let typing = app.searching
        || app.logs.editing
        || app.settings.edit.is_some()
        || (app.screen == Screen::Xbps && app.xbps.typing())
        || app.snapshots.input.is_some();
    let tail = [("q", "quit"), ("Tab", "next screen"), ("?", "help")];
    let mut v: Vec<(&str, &str)> = match app.screen {
        Screen::Services if app.searching => {
            vec![
                ("Enter", "accept"),
                ("Esc", "clear"),
                ("Ctrl-U", "clear box"),
            ]
        }
        Screen::Services => {
            let mut v = vec![("Enter", "details"), ("/", "search"), ("f", "filter")];
            if let Some(s) = app.cursor_service() {
                if matches!(s.run, RunState::Running { .. } | RunState::Finishing { .. }) {
                    v.extend([("d", "stop"), ("R", "restart")]);
                } else {
                    v.push(("u", "start"));
                }
                v.push(if is_enabled(s) {
                    ("D", "disable")
                } else {
                    ("e", "enable")
                });
            }
            v.extend([
                ("Space", "select"),
                ("l", "logs"),
                ("s", "sort"),
                ("r", "refresh"),
            ]);
            v
        }
        Screen::Help => vec![("Up/Down", "scroll"), ("Esc", "back")],
        Screen::Xbps if app.xbps.ask.is_some() => vec![("Enter/y", "confirm"), ("Esc/n", "cancel")],
        Screen::Xbps if app.xbps.typing() => vec![
            ("Enter", "done"),
            ("Esc", "cancel"),
            ("Ctrl-U", "clear box"),
        ],
        Screen::Xbps => {
            let mut v = vec![("Left/Right", "tab")];
            v.extend(match app.xbps.tab {
                XbpsTab::Overview => vec![("b", "bootstrap"), ("c", "clone"), ("p", "path")],
                XbpsTab::Packages => vec![("b", "build"), ("E", "edit"), ("/", "filter")],
                XbpsTab::Generator => vec![("e", "edit"), ("a", "advanced"), ("s", "save")],
                XbpsTab::Builds => vec![("x", "cancel"), ("h", "history"), ("End", "follow")],
            });
            v.push(("r", "refresh"));
            v
        }
        Screen::Logs if app.logs.editing => {
            vec![
                ("Enter", "accept"),
                ("Esc", "clear"),
                ("Ctrl-U", "clear box"),
            ]
        }
        Screen::Settings if app.settings.edit.is_some() => {
            vec![
                ("Enter", "save"),
                ("Esc", "cancel"),
                ("Ctrl-U", "clear box"),
            ]
        }
        Screen::Settings => vec![
            ("Up/Down", "select"),
            ("Enter", "edit"),
            ("Esc", "services"),
        ],
        Screen::Snapshots if app.snapshots.input.is_some() => {
            let mut v = vec![("Enter", "next"), ("Esc", "cancel")];
            if app.snapshots.input.as_ref().is_some_and(|i| i.at.is_none()) {
                v.push(("Tab", "important on/off"));
            }
            v
        }
        Screen::Snapshots if app.snapshots.viewer.is_some() => {
            vec![("Up/Down", "scroll"), ("Esc", "back to the list")]
        }
        Screen::Snapshots if app.snapshots.support.is_some() => vec![
            ("r", "load"),
            ("c", "create"),
            ("p", "packages"),
            ("f", "files"),
            ("E", "rename"),
            ("!", "important"),
            ("x", "delete"),
            ("B", "roll back"),
            ("Esc", "services"),
        ],
        Screen::Logs => vec![
            ("/", "search"),
            ("n/N", "match"),
            ("Space", "pause"),
            ("[ ]", "older/newer"),
            ("Up/Down", "scroll"),
            ("End", "follow"),
            ("Esc", "back"),
        ],
        Screen::Config => vec![
            ("Up/Down", "file"),
            ("j/k", "scroll"),
            ("r", "reload"),
            ("Esc", "back"),
        ],
        Screen::Details => vec![
            ("l", "logs"),
            ("C", "config"),
            ("u/d/R", "start/stop/restart"),
            ("e/D", "enable/disable"),
            ("Esc", "back"),
        ],
        _ => vec![("Esc", "services"), ("r", "refresh")],
    };
    if !typing {
        v.extend(tail);
    }
    v
}

// ---- badges and formatting shared by the screens --------------------------------------------

/// Linked in the default runlevel (system) or in the user's svdir (user).
pub fn is_enabled(s: &Service) -> bool {
    let present = |l: &Link| !matches!(l, Link::Absent);
    match s.id.scope {
        Scope::System => present(&s.enabled.default_rl),
        Scope::User { .. } => present(&s.enabled.user),
    }
}

/// `(text, style)` for the enabled column. Independent of the running state.
pub fn enabled_badge(s: &Service) -> (&'static str, Style) {
    let link = match s.id.scope {
        Scope::System => &s.enabled.default_rl,
        Scope::User { .. } => &s.enabled.user,
    };
    match link {
        Link::Symlink { dangling: true, .. } => ("! broken", BAD),
        Link::Absent if matches!(s.id.scope, Scope::System) && s.enabled.active != Link::Absent => {
            ("~ active only", WARN)
        }
        Link::Absent => ("- disabled", DIM),
        _ => ("+ enabled", OK),
    }
}

/// `(text, style)` for the running column.
pub fn run_badge(run: &RunState) -> (&'static str, Style) {
    match run {
        RunState::Running { paused: true, .. } => ("= paused", WARN),
        RunState::Running { .. } => ("+ running", OK),
        RunState::Finishing { .. } => ("~ finishing", WARN),
        RunState::Down { .. } => ("- stopped", Style::new()),
        RunState::Unsupervised => (". no supervisor", DIM),
        RunState::Unknown(Unknown::NoPermission) => ("? no access", WARN),
        RunState::Unknown(_) => ("? unknown", BAD),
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

/// Cells `s` takes on the terminal.
pub fn width(s: &str) -> usize {
    Span::raw(s).width()
}

fn char_width(c: char) -> usize {
    let mut b = [0; 4];
    width(c.encode_utf8(&mut b))
}

/// `s` cut to `max` cells, with `…` as the last one when something was dropped.
pub fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = char_width(c);
        if used + w + 1 > max {
            break;
        }
        out.push(c);
        used += w;
    }
    if max > 0 {
        out.push('…');
    }
    out
}

/// Pads or cuts `s` to exactly `cols` cells (cut with `…`).
pub fn fit(s: &str, cols: usize) -> String {
    let t = truncate(s, cols);
    let pad = cols.saturating_sub(width(&t));
    format!("{t}{}", " ".repeat(pad))
}

/// Word-wraps `spans` to `cols` cells. Continuation lines start with `indent` spaces (hanging
/// indent); a word longer than a line is split. Styles are kept.
pub fn wrap(spans: Vec<Span<'static>>, indent: usize, cols: usize) -> Vec<Line<'static>> {
    let cols = cols.max(indent + 1);
    let mut words: Vec<Vec<(String, Style)>> = Vec::new();
    let mut open = false;
    for sp in spans {
        for piece in sp.content.split_inclusive(' ') {
            if !open {
                words.push(Vec::new());
            }
            if let Some(w) = words.last_mut() {
                w.push((piece.to_string(), sp.style));
            }
            open = !piece.ends_with(' ');
        }
    }
    let mut lines = Vec::new();
    let mut cur: Vec<Span<'static>> = Vec::new();
    let (mut used, mut content) = (0, false);
    let mut flush = |cur: &mut Vec<Span<'static>>, used: &mut usize, content: &mut bool| {
        if let Some(last) = cur.last_mut() {
            let t = last.content.trim_end_matches(' ').to_string();
            last.content = t.into();
        }
        lines.push(Line::from(std::mem::take(cur)));
        cur.push(Span::raw(" ".repeat(indent)));
        *used = indent;
        *content = false;
    };
    for word in words {
        let total: usize = word.iter().map(|(t, _)| width(t)).sum();
        let trail: usize = word
            .last()
            .map_or(0, |(t, _)| t.len() - t.trim_end_matches(' ').len());
        let need = total - trail;
        // A word that fits on a fresh line moves there; a longer one is split where it is.
        if content && used + need > cols && need <= cols - indent {
            flush(&mut cur, &mut used, &mut content);
        }
        for (text, style) in word {
            for c in text.chars() {
                let w = char_width(c);
                if used + w > cols {
                    if c == ' ' {
                        continue;
                    }
                    if content {
                        flush(&mut cur, &mut used, &mut content);
                    }
                }
                match cur.last_mut() {
                    Some(last) if last.style == style => last.content.to_mut().push(c),
                    _ => cur.push(Span::styled(c.to_string(), style)),
                }
                used += w;
                content |= c != ' ';
            }
        }
    }
    lines.push(Line::from(cur));
    lines
}

/// Style of a problem line: the "files not owned by root" class is expected under `--root`
/// (fixtures belong to the user), so it is dimmed there.
pub fn problem_style(app: &App, p: Problem) -> Style {
    if expected_untrusted(app, p) { DIM } else { BAD }
}

/// Label with a note for the dimmed class.
pub fn problem_text(app: &App, p: Problem) -> String {
    if expected_untrusted(app, p) {
        format!("{} (expected under --root)", problem_label(p))
    } else {
        problem_label(p).to_string()
    }
}

fn expected_untrusted(app: &App, p: Problem) -> bool {
    p == Problem::Untrusted && app.paths.root != std::path::Path::new("/")
}

pub fn scope_label(s: &Scope) -> &'static str {
    match s {
        Scope::System => "System",
        Scope::User { .. } => "User",
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use runkit_core::{Event, Operation};

    use super::*;
    use crate::app::testutil::{app, plan_for};

    fn render(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        t.backend().to_string()
    }

    fn keys(app: &mut App, s: &str) {
        for c in s.chars() {
            app.handle_key(KeyEvent::from(KeyCode::Char(c)));
        }
    }

    fn both(name: &str, app: &App) {
        insta::assert_snapshot!(format!("{name}_80x24"), render(app, 80, 24));
        insta::assert_snapshot!(format!("{name}_120x40"), render(app, 120, 40));
    }

    fn texts(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.to_string()).collect()
    }

    #[test]
    fn truncate_and_fit_use_an_ellipsis() {
        assert_eq!(truncate("abcdef", 6), "abcdef");
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abcdef", 0), "");
        assert_eq!(fit("ab", 4), "ab  ");
        assert_eq!(width(&fit("日本語日本語", 7)), 7);
    }

    #[test]
    fn wrap_hangs_continuations_and_splits_long_words() {
        let l = wrap(
            vec![Span::raw("  1. svc: sv -w 7 down /var/service/x")],
            5,
            20,
        );
        assert_eq!(
            texts(&l),
            ["  1. svc: sv -w 7", "     down", "     /var/service/x"]
        );
        let l = wrap(vec![Span::raw("abcdefghij")], 2, 6);
        assert_eq!(texts(&l), ["abcdef", "  ghij"]);
        // A word too long for any line starts right after the label, not on a line of its own.
        let l = wrap(vec![Span::raw("ab /very/long/path")], 2, 8);
        assert_eq!(texts(&l), ["ab /very", "  /long/", "  path"]);
        assert_eq!(texts(&wrap(vec![], 2, 10)), [""]);
        // Styles survive the wrap.
        let l = wrap(vec![Span::styled("aa bb ", BOLD), Span::raw("cc")], 0, 5);
        assert_eq!(texts(&l), ["aa bb", "cc"]);
        assert_eq!(l[0].spans[0].style, BOLD);
    }

    #[test]
    fn hints_drop_by_priority_and_never_split() {
        let h = [
            ("Enter", "details"),
            ("/", "search"),
            ("q", "quit"),
            ("Tab", "next screen"),
            ("?", "help"),
        ];
        let all = pack_hints(&h, 200, 1);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].len(), 5);
        let narrow = pack_hints(&h, 32, 1);
        let flat: Vec<_> = narrow.iter().flatten().collect();
        assert_eq!(
            flat.last(),
            Some(&&("?", "help")),
            "help stays, and is last"
        );
        assert!(flat.len() < 5);
        for row in &narrow {
            assert!(row.iter().map(hint_width).sum::<usize>() <= 32);
        }
        assert!(pack_hints(&h, 80, 2).len() <= 2);
    }

    #[test]
    fn the_cursor_row_has_a_marker_and_untrusted_is_dim_under_root() {
        let (mut app, _rx) = app();
        let out = render(&app, 80, 24);
        let rows: Vec<&str> = out.lines().filter(|l| l.contains('›')).collect();
        assert_eq!(rows.len(), 1, "exactly one cursor row: {out}");
        assert!(rows[0].contains("chronyd"));
        let mut svc = app
            .service(&app.cursor_service().unwrap().id.clone())
            .unwrap()
            .clone();
        svc.problems = vec![Problem::Untrusted];
        assert_eq!(
            problem_style(&app, Problem::Untrusted),
            DIM,
            "fixture root is not /"
        );
        app.paths.root = "/".into();
        assert_eq!(problem_style(&app, Problem::Untrusted), BAD);
        assert_eq!(problem_style(&app, Problem::CrashLoop), BAD);
    }

    #[test]
    fn no_color_removes_every_colour_but_keeps_the_cursor_cues() {
        let (mut app, _rx) = app();
        app.no_color = true;
        let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
        t.draw(|f| draw(f, &app)).unwrap();
        let buf = t.backend().buffer();
        assert!(
            buf.content
                .iter()
                .all(|c| c.fg == Color::Reset && c.bg == Color::Reset)
        );
        let cursor = buf.content.iter().find(|c| c.symbol() == "›").unwrap();
        assert!(cursor.modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn left_and_right_switch_the_filter_like_f() {
        use ratatui::crossterm::event::KeyCode;
        let (mut app, _rx) = app();
        app.screen = Screen::Services;
        let start = app.filter;
        app.handle_key(KeyCode::Right.into());
        let next = app.filter;
        app.handle_key(KeyCode::Left.into());
        assert!(next != start && app.filter == start);
        app.handle_key(KeyCode::Char('f').into());
        assert_eq!(app.filter, next);
        // typed into the search box, they change nothing
        app.handle_key(KeyCode::Char('/').into());
        app.handle_key(KeyCode::Right.into());
        assert_eq!(app.filter, next);
    }

    #[test]
    fn the_filter_labels_differ_at_80_columns() {
        let (app, _rx) = app();
        let out = render(&app, 80, 24);
        assert!(
            out.contains("System on") && out.contains("My own on"),
            "{out}"
        );
        assert_eq!(out.matches("System on").count(), 1);
    }

    #[test]
    fn the_description_column_shows_when_it_fits() {
        let (app, _rx) = app();
        assert!(!render(&app, 80, 24).contains("DESCRIPTION"));
        assert!(render(&app, 100, 30).contains("DESCRIPTION"));
        let wide = render(&app, 120, 40);
        assert!(
            wide.contains("DESCRIPTION") && wide.contains("NTP client/server"),
            "{wide}"
        );
        assert!(
            wide.contains('…'),
            "a long description is cut with an ellipsis"
        );
    }

    #[test]
    fn uptime_format() {
        assert_eq!(fmt_uptime(Duration::from_secs(42)), "42s");
        assert_eq!(fmt_uptime(Duration::from_secs(307)), "5m07s");
        assert_eq!(fmt_uptime(Duration::from_secs(11_520)), "3h12m");
        assert_eq!(fmt_uptime(Duration::from_secs(93_784)), "1d02h");
    }

    #[test]
    fn services_default() {
        let (app, _rx) = app();
        both("services_default", &app);
    }

    #[test]
    fn services_every_filter() {
        let (mut app, _rx) = app();
        for (i, name) in [
            "system",
            "user",
            "available",
            "running",
            "stopped",
            "problems",
            "all",
        ]
        .iter()
        .enumerate()
        {
            keys(&mut app, "f");
            insta::assert_snapshot!(format!("filter_{i}_{name}_80x24"), render(&app, 80, 24));
        }
        insta::assert_snapshot!("filter_all_120x40", render(&app, 120, 40));
    }

    #[test]
    fn services_search_sort_select() {
        let (mut app, _rx) = app();
        keys(&mut app, "S /c");
        both("services_search_sorted_selected", &app);
    }

    #[test]
    fn unknown_and_escaped_names() {
        let (mut app, _rx) = app();
        keys(&mut app, "jjjj");
        let out = render(&app, 80, 24);
        assert!(
            !out.contains('\x1b'),
            "escape bytes must never reach the screen"
        );
        assert!(out.contains("\\x1b"));
        both("unknown_row_escaped_name", &app);
    }

    #[test]
    fn confirm_dialog_with_script_and_typed_confirm() {
        let (mut app, _rx) = app();
        keys(&mut app, "jjjd");
        let id = app.cursor_service().unwrap().id.clone();
        let mut plan = plan_for(&id, Operation::Stop);
        plan.needs_typed_confirm = Some("sshd".into());
        plan.warnings = vec!["Stopping sshd ends your remote session".into()];
        plan.script = Some(runkit_core::Script {
            text: "set -u\nsv -w 7 down /var/service/sshd\n".into(),
            nonce: "0".repeat(32),
            steps: vec!["stop sshd".into()],
            actions: vec![],
        });
        app.on_event(Event::Planned(Ok(plan)));
        keys(&mut app, "ss");
        both("confirm_protected_script", &app);
    }

    #[test]
    fn confirm_dialog_wraps_steps_with_a_hanging_indent() {
        let (mut app, _rx) = app();
        keys(&mut app, "d");
        let id = app.cursor_service().unwrap().id.clone();
        let mut plan = plan_for(&id, Operation::Stop);
        plan.warnings = vec![
            "A long warning that needs more than one line of an eighty column terminal to show"
                .into(),
        ];
        plan.direct = (1..=3)
            .map(|i| {
                (
                    id.clone(),
                    runkit_core::DirectStep::Sv {
                        args: [
                            "-w",
                            "7",
                            "down",
                            "/var/service/a-rather-long-service-directory-name-number",
                        ]
                        .map(|a| format!("{a}{i}").into())
                        .into(),
                        svdir_env: None,
                    },
                )
            })
            .collect();
        plan.script = Some(runkit_core::Script {
            text: "set -u\nsv -w 7 kill /var/service/a-rather-long-service-directory-name-for-the-script-line-1 /var/service/another\n".into(),
            nonce: "0".repeat(32),
            steps: vec!["kill".into()],
            actions: vec![],
        });
        app.on_event(Event::Planned(Ok(plan)));
        let out = render(&app, 80, 24);
        for orphan in ["1.\n", "2.\n"] {
            assert!(!out.contains(orphan), "{out}");
        }
        insta::assert_snapshot!("confirm_wrapped_80x24", out);
        insta::assert_snapshot!("confirm_wrapped_160x45", render(&app, 160, 45));
        let small = render(&app, 80, 14);
        assert!(small.contains("Up/Down scroll"), "{small}");
    }

    #[test]
    fn placeholder_screens_and_help() {
        let (mut app, _rx) = app();
        for (k, n) in [
            ('1', "dashboard"),
            ('6', "diagnostics"),
            ('7', "settings"),
            ('?', "help"),
        ] {
            keys(&mut app, &k.to_string());
            both(&format!("screen_{n}"), &app);
            if k == '?' {
                app.handle_key(KeyEvent::from(KeyCode::Esc));
            }
        }
        keys(&mut app, "2l");
        both("screen_logs", &app);
    }

    #[test]
    fn too_small_terminal_does_not_panic() {
        let (app, _rx) = app();
        assert!(render(&app, 20, 5).contains("too small"));
        let _ = render(&app, 60, 12);
    }
}
