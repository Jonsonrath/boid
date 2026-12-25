//! Logs screen: the followed log of the target service. Lines arrive display-safe from the engine
//! with the timestamp already converted to `YYYY-MM-DD_HH:MM:SS.fffff`; the timestamp is drawn
//! dim and the message plain, so the two stay apart without relying on colour alone.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};
use runkit_core::{Request, display_safe};

use crate::app::App;
use crate::ui::{ACCENT, BOLD, CURSOR, DIM, WARN, wrap};

const PAGE: usize = 10;
/// Continuation rows of a wrapped line start this far in.
const INDENT: usize = 2;

/// Splits a line into its timestamp (when it has one) and the message.
fn split_stamp(line: &str) -> (&str, &str) {
    // a service's own log, and the shorter front of the system log
    for shape in [&b"dddd-dd-dd_dd:dd:dd.ddddd"[..], b"dd-dd dd:dd:dd"] {
        let ok = line.len() >= shape.len()
            && shape.iter().zip(line.bytes()).all(|(s, c)| {
                if *s == b'd' {
                    c.is_ascii_digit()
                } else {
                    *s == c
                }
            });
        if ok {
            return line.split_at(shape.len());
        }
    }
    ("", line)
}

/// `text` as spans, with case-insensitive matches of `query` highlighted.
fn highlight(text: &str, query: &str, base: ratatui::style::Style) -> Vec<Span<'static>> {
    if query.is_empty() {
        return vec![Span::styled(text.to_string(), base)];
    }
    // ASCII lowercasing keeps byte offsets valid for any UTF-8 text.
    let (hay, needle) = (text.to_ascii_lowercase(), query.to_ascii_lowercase());
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = hay[at..].find(&needle) {
        let (s, e) = (at + i, at + i + needle.len());
        out.push(Span::styled(text[at..s].to_string(), base));
        out.push(Span::styled(
            text[s..e].to_string(),
            CURSOR.add_modifier(Modifier::BOLD),
        ));
        at = e;
    }
    out.push(Span::styled(text[at..].to_string(), base));
    out
}

/// The heading of system log lines, wrapped to `cols`; nothing for a service's own log.
fn heading(app: &App, cols: usize) -> Vec<Line<'static>> {
    let text = app.logs.origin.as_ref().and_then(|o| o.heading.clone());
    text.map_or_else(Vec::new, |h| wrap(vec![Span::styled(h, WARN)], 0, cols))
}

/// The screen rows of one line: a followed log cannot scroll sideways, so it wraps.
fn rows(line: &str, query: &str, cols: usize) -> Vec<Line<'static>> {
    // `❤` + U+FE0F is two cells, but `wrap` counts it char by char as one: drop the selector
    let line = line.replace('\u{fe0f}', "");
    let (stamp, msg) = split_stamp(&line);
    let mut spans = highlight(stamp, query, DIM);
    spans.extend(highlight(msg, query, ratatui::style::Style::new()));
    wrap(spans, INDENT, cols)
}

/// Columns and rows of the log itself in the last frame, for the keys.
fn view(app: &App) -> (usize, usize) {
    let (w, h) = app.view.get();
    // the borders and the status line, then the heading inside them with its margin
    let chrome = 3 + heading(app, usize::from(w.saturating_sub(4))).len() as u16;
    (
        usize::from(w.saturating_sub(2)),
        usize::from(h.saturating_sub(chrome)).max(1),
    )
}

fn status_line(app: &App, shown: usize) -> Line<'static> {
    let l = &app.logs;
    let mode = if let Some(p) = l.pager.page() {
        Span::styled(
            format!("<< OLDER {} ", p.file),
            WARN.add_modifier(Modifier::BOLD),
        )
    } else if l.origin.as_ref().is_some_and(|o| o.heading.is_none()) {
        Span::styled("- NOTHING TO FOLLOW ", DIM)
    } else if l.paused {
        Span::styled("|| PAUSED ", WARN.add_modifier(Modifier::BOLD))
    } else if l.scroll == 0 && l.sub == 0 {
        Span::styled("> FOLLOWING ", ACCENT.add_modifier(Modifier::BOLD))
    } else if l.scroll == 0 {
        Span::styled("^ scrolled up ", BOLD)
    } else {
        Span::styled(format!("^ scrolled {} up ", l.scroll), BOLD)
    };
    let search = if l.editing {
        Span::styled(format!(" /{}_", display_safe(&l.search)), BOLD)
    } else if l.search.is_empty() {
        Span::styled(" (press / to search)", DIM)
    } else {
        Span::raw(format!(
            " search \"{}\" (n/N next/prev)",
            display_safe(&l.search)
        ))
    };
    Line::from(vec![
        mode,
        search,
        Span::styled(
            format!("  {shown} line{}", if shown == 1 { "" } else { "s" }),
            DIM,
        ),
    ])
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let name = app
        .logs
        .target
        .as_ref()
        .map_or("-".into(), |t| display_safe(&t.name).into_owned());
    let block = Block::bordered().title(format!(" Logs: {name} "));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let origin = app.logs.origin.as_ref();
    let heading = heading(app, usize::from(inner.width.saturating_sub(2)));
    let [head, note, body] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(heading.len() as u16),
        Constraint::Min(0),
    ])
    .areas(inner);
    let lines = app.logs.visible();
    f.render_widget(Paragraph::new(status_line(app, lines.len())), head);
    f.render_widget(Paragraph::new(heading), note.inner(Margin::new(1, 0)));
    if lines.is_empty() {
        let why = origin.map_or_else(
            || runkit_core::empty_note(app.inspect.as_ref().map(|i| &i.log)),
            |o| &o.empty,
        );
        f.render_widget(
            Paragraph::new(why).wrap(Wrap { trim: true }),
            body.inner(Margin::new(1, 0)),
        );
        return;
    }
    // from the lowest line upwards, only as many as fill the view
    let (query, cols) = (&app.logs.search, usize::from(body.width));
    let height = usize::from(body.height);
    let bottom = lines.len() - 1 - app.logs.scroll.min(lines.len() - 1);
    let mut shown = rows(&lines[bottom], query, cols);
    shown.truncate(shown.len() - app.logs.sub.min(shown.len() - 1));
    for line in lines[..bottom].iter().rev() {
        if shown.len() >= height {
            break;
        }
        let mut above = rows(line, query, cols);
        above.append(&mut shown);
        shown = above;
    }
    shown.drain(..shown.len().saturating_sub(height));
    f.render_widget(Paragraph::new(shown), body);
}

/// Moves the view so the next (or previous) match is in the middle of the view, as tall as the
/// last frame drew it. The match before or after the last one centred (else the middle row).
fn jump(app: &mut App, forward: bool) {
    let (cols, height) = view(app);
    let l = &app.logs;
    let lines = l.visible();
    let len = lines.len();
    if l.search.is_empty() || len == 0 {
        return;
    }
    let q = l.search.to_ascii_lowercase();
    let here = l.last_hit.unwrap_or_else(|| {
        let mut i = len - 1 - l.scroll.min(len - 1);
        let mut seen = rows(&lines[i], "", cols).len().saturating_sub(l.sub);
        while i > 0 && seen <= height / 2 {
            i -= 1;
            seen += rows(&lines[i], "", cols).len();
        }
        i
    });
    let hit = |s: &String| s.to_ascii_lowercase().contains(&q);
    // the first jump may land on the middle line itself: a long one can hide its match
    let first = usize::from(l.last_hit.is_none());
    let found = if forward {
        let from = (here + 1 - first).min(len);
        lines[from..].iter().position(hit).map(|i| from + i)
    } else {
        lines[..(here + first).min(len)].iter().rposition(hit)
    };
    let Some(i) = found else {
        let text = if forward {
            "no later match"
        } else {
            "no earlier match"
        };
        app.set_status(crate::app::Level::Info, text);
        return;
    };
    // the matching row of the line at the bottom, then half a view further down
    let wrapped = rows(&lines[i], &l.search, cols);
    let mark = CURSOR.add_modifier(Modifier::BOLD);
    let at = wrapped
        .iter()
        .position(|r| r.spans.iter().any(|s| s.style == mark))
        .unwrap_or(0);
    app.logs.scroll = len - 1 - i;
    app.logs.sub = wrapped.len() - 1 - at;
    scroll_by(app, false, height / 2);
    app.logs.last_hit = Some(i);
}

/// Moves the view by `n` screen rows. `scroll` counts lines, `sub` the rows within one.
fn scroll_by(app: &mut App, up: bool, n: usize) {
    app.logs.last_hit = None;
    let (cols, height) = view(app);
    let lines = app.logs.visible();
    let Some(last) = lines.len().checked_sub(1) else {
        return;
    };
    let tall = |scroll: usize| rows(&lines[last - scroll], "", cols).len();
    let mut scroll = app.logs.scroll.min(last);
    let mut h = tall(scroll);
    let mut sub = app.logs.sub.min(h - 1);
    for _ in 0..n {
        if up {
            // on the oldest line, stop when its first row is at the top
            if scroll == last && sub + height >= h {
                break;
            }
            if sub + 1 < h {
                sub += 1;
            } else {
                (scroll, sub) = (scroll + 1, 0);
                h = tall(scroll);
            }
        } else if sub > 0 {
            sub -= 1;
        } else if scroll > 0 {
            scroll -= 1;
            h = tall(scroll);
            sub = h - 1;
        } else {
            break;
        }
    }
    (app.logs.scroll, app.logs.sub) = (scroll, sub);
}

/// The oldest line, from its first row.
fn top(app: &mut App) {
    app.logs.last_hit = None;
    let (cols, height) = view(app);
    let lines = app.logs.visible();
    let Some(first) = lines.first() else {
        return;
    };
    let sub = rows(first, "", cols).len().saturating_sub(height);
    (app.logs.scroll, app.logs.sub) = (lines.len() - 1, sub);
}

fn older(app: &mut App) {
    let (Some(id), Some(before)) = (app.logs.target.clone(), app.logs.pager.older()) else {
        return;
    };
    app.send(Request::LogPage { id, before });
}

/// One page forward; from the newest page back to following the log.
fn newer(app: &mut App) {
    let Some(id) = app.logs.target.clone() else {
        return;
    };
    if app.logs.pager.page().is_none() {
        return;
    }
    let request = match app.logs.pager.newer() {
        Some(before) => Request::LogPage { id, before },
        None => Request::Logs { id, follow: true },
    };
    app.send(request);
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    if app.logs.editing {
        match key.code {
            KeyCode::Enter => app.logs.editing = false,
            KeyCode::Esc => {
                app.logs.editing = false;
                app.logs.search.clear();
            }
            KeyCode::Backspace => {
                app.logs.search.pop();
                app.logs.last_hit = None;
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                app.logs.search.clear();
                app.logs.last_hit = None;
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                app.logs.search.push(c);
                app.logs.last_hit = None;
            }
            _ => {}
        }
        return true;
    }
    match key.code {
        KeyCode::Char('/') => app.logs.editing = true,
        KeyCode::Char('n') => jump(app, true),
        KeyCode::Char('N') => jump(app, false),
        KeyCode::Char(' ') | KeyCode::Char('p') => app.logs.toggle_pause(),
        KeyCode::Char('[') => older(app),
        KeyCode::Char(']') => newer(app),
        KeyCode::Up | KeyCode::Char('k') => scroll_by(app, true, 1),
        KeyCode::Down | KeyCode::Char('j') => scroll_by(app, false, 1),
        KeyCode::PageUp => scroll_by(app, true, PAGE),
        KeyCode::PageDown => scroll_by(app, false, PAGE),
        KeyCode::Home | KeyCode::Char('g') => top(app),
        KeyCode::End | KeyCode::Char('G') => {
            (app.logs.scroll, app.logs.sub) = (0, 0);
            app.logs.last_hit = None;
        }
        KeyCode::Esc if !app.logs.search.is_empty() => app.logs.search.clear(),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use runkit_core::{Event, Inspect, LogSource, Request};

    use super::*;
    use crate::app::Screen;
    use crate::app::testutil::app;

    fn shot(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        format!("{}", t.backend())
    }

    fn open() -> App {
        let (mut app, _rx) = app();
        app.handle_key(KeyCode::Char('l').into());
        let id = app.logs.target.clone().unwrap();
        let lines = (0..30)
            .map(|i| format!("2026-01-02_03:04:{i:02}.00001 message {i}"))
            .collect();
        app.on_event(Event::LogLines {
            id,
            lines,
            reset: true,
        });
        app
    }

    fn type_str(app: &mut App, s: &str) {
        for c in s.chars() {
            app.handle_key(KeyCode::Char(c).into());
        }
    }

    #[test]
    fn stamp_is_split_from_message() {
        let (s, m) = split_stamp("2026-01-02_03:04:05.12345 hello");
        assert_eq!((s, m), ("2026-01-02_03:04:05.12345", " hello"));
        assert_eq!(split_stamp("plain"), ("", "plain"));
    }

    #[test]
    fn highlight_is_case_insensitive() {
        let spans = highlight("Foo foo", "FOO", ratatui::style::Style::new());
        let t: Vec<_> = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(t, ["", "Foo", " ", "foo", ""]);
    }

    #[test]
    fn scroll_pause_and_search_keys() {
        let mut app = open();
        app.handle_key(KeyCode::Up.into());
        assert_eq!(app.logs.scroll, 1);
        app.handle_key(KeyCode::End.into());
        assert_eq!(app.logs.scroll, 0);
        app.handle_key(KeyCode::Home.into());
        assert_eq!(app.logs.scroll, 29);
        app.handle_key(KeyCode::End.into());
        app.handle_key(KeyCode::Char(' ').into());
        assert!(app.logs.paused);
        // Editing consumes everything, including q and digits.
        type_str(&mut app, "/q1");
        assert!(app.logs.editing && !app.quit);
        assert_eq!(app.logs.search, "q1");
        app.handle_key(KeyCode::Esc.into());
        assert!(!app.logs.editing && app.logs.search.is_empty());
        type_str(&mut app, "/message 7");
        app.handle_key(KeyCode::Enter.into());
        app.handle_key(KeyCode::Char('N').into());
        // The match is centred: the view is 20 - 3 = 17 rows high here.
        assert_eq!(app.logs.scroll, 30 - (7 + 1 + 17 / 2));
        assert_eq!(app.logs.last_hit, Some(7));
        app.handle_key(KeyCode::Char('n').into());
        assert_eq!(app.logs.last_hit, Some(7), "no later match for this query");
        assert_eq!(app.screen, Screen::Logs);
    }

    #[test]
    fn leaving_stops_the_follow() {
        let (mut app, rx) = crate::app::testutil::app();
        app.handle_key(KeyCode::Char('l').into());
        app.handle_key(KeyCode::Esc.into());
        assert!(rx.try_iter().any(|r| matches!(r, Request::StopLogs)));
    }

    #[test]
    fn logs_snapshots() {
        let mut app = open();
        type_str(&mut app, "/message 1");
        app.handle_key(KeyCode::Enter.into());
        insta::assert_snapshot!("logs_80x24", shot(&app, 80, 24));
        insta::assert_snapshot!("logs_120x40", shot(&app, 120, 40));
    }

    /// The Logs screen with these lines, followed.
    fn with(lines: Vec<String>) -> App {
        let (mut app, _rx) = crate::app::testutil::app();
        app.handle_key(KeyCode::Char('l').into());
        let id = app.logs.target.clone().unwrap();
        app.on_event(Event::LogLines {
            id,
            lines,
            reset: true,
        });
        app
    }

    fn press(app: &mut App, key: KeyCode) -> String {
        app.handle_key(key.into());
        shot(app, 80, 24)
    }

    const NM: &str = "12-22 20:54:45 info NetworkManager: <info>  [1797972885.8547] device \
        (wlan0): state change: unmanaged -> unavailable (reason 'connection-assumed', \
        managed-type: 'external')";

    #[test]
    fn a_long_line_is_wrapped_not_cut() {
        let app = with(vec![NM.into()]);
        let s = shot(&app, 80, 24);
        assert!(s.contains("12-22 20:54:45 info NetworkManager:"), "{s}");
        assert!(
            s.contains("managed-type: 'external')") && !s.contains("…│") && !s.contains("… "),
            "{s}"
        );
        assert!(s.contains("│  "), "continuation rows are indented: {s}");
        insta::assert_snapshot!("logs_wrapped_80x24", s);
    }

    /// `w000 w001 …`, far more than a screen.
    fn words(n: usize) -> String {
        (0..n).map(|i| format!("w{i:03} ")).collect::<String>()
    }

    #[test]
    fn a_line_longer_than_the_screen_scrolls_by_rows() {
        let mut app = with(vec!["first".into(), words(600)]);
        let s = shot(&app, 80, 24);
        assert!(s.contains("w599") && !s.contains("w000"), "{s}");
        assert!(s.contains("FOLLOWING"));
        let s = press(&mut app, KeyCode::Up);
        assert!(!s.contains("w599") && s.contains("scrolled"), "{s}");
        // all the way up: the start of the oldest line
        let s = press(&mut app, KeyCode::Home);
        assert!(s.contains("first"), "{s}");
        let s = press(&mut app, KeyCode::Down);
        assert!(s.contains("w000"), "{s}");
        let s = press(&mut app, KeyCode::End);
        assert!(s.contains("w599") && s.contains("FOLLOWING"), "{s}");
        // the only line: its start is reachable
        let mut app = with(vec![words(600)]);
        shot(&app, 80, 24);
        let s = press(&mut app, KeyCode::Home);
        assert!(s.contains("w000") && !s.contains("w599"), "{s}");
    }

    #[test]
    fn a_search_hit_and_new_lines_keep_their_place_when_wrapped() {
        let long: Vec<String> = (0..2000)
            .map(|i| format!("line-{i:04} {}", words(40)))
            .collect();
        let mut app = with(long);
        shot(&app, 80, 24);
        type_str(&mut app, "/line-1000");
        app.handle_key(KeyCode::Enter.into());
        let s = press(&mut app, KeyCode::Char('N'));
        assert!(s.contains("line-1000"), "{s}");
        // a hit far inside a line longer than the screen
        let mut app = with(vec![words(600), "after".into()]);
        shot(&app, 80, 24);
        type_str(&mut app, "/w300");
        app.handle_key(KeyCode::Enter.into());
        let s = press(&mut app, KeyCode::Char('N'));
        assert!(s.contains("w300"), "{s}");
        // lines arriving while scrolled do not move the view
        let id = app.logs.target.clone().unwrap();
        app.on_event(Event::LogLines {
            id,
            lines: vec!["newer".into()],
            reset: false,
        });
        assert_eq!(
            shot(&app, 80, 24)
                .replace("3 lines", "2 lines")
                .replace("scrolled 2", "scrolled 1"),
            s
        );
    }

    #[test]
    fn a_paused_scrolled_view_stays_put() {
        let mut app = with((0..50).map(|i| format!("line-{i:02}")).collect());
        app.handle_key(KeyCode::Up.into());
        app.handle_key(KeyCode::Char(' ').into());
        let body = |app: &App| {
            let s = shot(app, 80, 24);
            s.lines()
                .filter(|l| l.contains("line-"))
                .collect::<String>()
        };
        let before = body(&app);
        let id = app.logs.target.clone().unwrap();
        app.on_event(Event::LogLines {
            id,
            lines: vec!["newer".into()],
            reset: false,
        });
        assert_eq!(body(&app), before);
        app.handle_key(KeyCode::Char(' ').into());
        assert_eq!(body(&app), before);
    }

    #[test]
    fn wide_and_escaped_characters_stay_inside() {
        let app = with(vec!["日本語".repeat(100) + &"\\x1b".repeat(60) + " end"]);
        let s = shot(&app, 80, 24);
        assert!(s.contains("end"), "{s}");
    }

    /// The test terminal clips a row that is too wide, so measure the rows themselves.
    #[test]
    fn wrapped_rows_fit_and_lose_nothing() {
        let lines = [
            "日本語".repeat(40),
            "\\x1b[2J ".repeat(30),
            "a 日本\\x1b 語 ".repeat(20),
            "x".repeat(301),
            "❤\u{fe0f}".repeat(60),
        ];
        let squeezed = |s: &str| s.replace(' ', "");
        for line in &lines {
            for cols in [40, 41, 77, 78] {
                let r = rows(line, "", cols);
                assert!(
                    r.iter().all(|l| l.width() <= cols),
                    "{cols}: {:?}",
                    r.iter().map(Line::width).collect::<Vec<_>>()
                );
                let text: String = r.iter().map(Line::to_string).collect();
                assert_eq!(
                    squeezed(&text),
                    squeezed(&line.replace('\u{fe0f}', "")),
                    "{cols}"
                );
            }
        }
    }

    fn origin(app: &mut App, heading: Option<&str>) {
        let id = app.logs.target.clone().unwrap();
        app.on_event(Event::LogOrigin {
            id,
            origin: runkit_core::LogOrigin {
                heading: heading.map(Into::into),
                empty: "No system log found.".into(),
            },
        });
    }

    #[test]
    fn without_a_log_nothing_is_followed() {
        let mut app = with(Vec::new());
        origin(&mut app, None);
        let s = shot(&app, 80, 24);
        assert!(!s.contains("FOLLOWING"), "{s}");
    }

    #[test]
    fn a_long_heading_is_not_cut() {
        let mut app = with(vec!["a line".into()]);
        let names = "a-rather-long-program-name, ".repeat(6);
        origin(&mut app, Some(&format!("filtered by {names}the-end")));
        let s = shot(&app, 80, 24);
        assert!(s.contains("the-end") && s.contains("a line"), "{s}");
    }

    #[test]
    fn system_log_snapshots() {
        let (mut app, _rx) = crate::app::testutil::app();
        app.handle_key(KeyCode::Char('l').into());
        let id = app.logs.target.clone().unwrap();
        let origin = |heading: Option<&str>, empty: &str| Event::LogOrigin {
            id: id.clone(),
            origin: runkit_core::LogOrigin {
                heading: heading.map(Into::into),
                empty: empty.into(),
            },
        };
        app.on_event(origin(
            None,
            "Cannot read /var/log/socklog: add your user to the group socklog, \
             then log in again.",
        ));
        insta::assert_snapshot!("logs_system_denied_80x24", shot(&app, 80, 24));
        app.on_event(origin(
            Some(
                "From the system log (/var/log/socklog), times in UTC, filtered by sshd, sshd-session, \
                 sshd-auth or the service's PID",
            ),
            "No matching line in the system log.",
        ));
        app.on_event(Event::LogLines {
            id: id.clone(),
            lines: vec!["01-02 03:04:05 info sshd: Server listening".into()],
            reset: true,
        });
        insta::assert_snapshot!("logs_system_80x24", shot(&app, 80, 24));
        // the next log opened starts without it
        app.handle_key(KeyCode::Esc.into());
        app.handle_key(KeyCode::Char('l').into());
        assert!(app.logs.origin.is_none());
    }

    #[test]
    fn no_logger_state() {
        let (mut app, _rx) = crate::app::testutil::app();
        app.handle_key(KeyCode::Char('l').into());
        let service = app.target_service().unwrap().clone();
        app.on_event(Event::Inspected(Inspect {
            service,
            run_text: None,
            conf_text: None,
            log_run_text: None,
            raw_status: None,
            log: LogSource::None,
        }));
        app.on_event(Event::LogOrigin {
            id: app.logs.target.clone().unwrap(),
            origin: runkit_core::LogOrigin {
                heading: None,
                empty: "No log/ service: output goes to the console. No system log found: \
                        install the package socklog-void and enable the service socklog-unix."
                    .into(),
            },
        });
        insta::assert_snapshot!("logs_no_logger_80x24", shot(&app, 80, 24));
    }

    #[test]
    fn brackets_page_through_older_lines_and_back_to_following() {
        let (mut app, rx) = app();
        app.handle_key(KeyCode::Char('l').into());
        let id = app.logs.target.clone().unwrap();
        let _ = rx.try_iter().count();

        app.handle_key(KeyCode::Char(']').into());
        assert_eq!(rx.try_iter().count(), 0, "nothing newer than the live log");
        app.handle_key(KeyCode::Char('[').into());
        assert!(matches!(
            rx.try_recv(),
            Ok(Request::LogPage { before: None, .. })
        ));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("@4000000000000001.s"), "long ago\n").unwrap();
        std::fs::write(dir.path().join("current"), "now\n").unwrap();
        let page = runkit_core::older_page(dir.path(), None).unwrap();
        app.on_event(Event::LogPage {
            id: id.clone(),
            page,
        });
        assert_eq!(app.logs.lines, ["long ago"]);
        assert!(shot(&app, 100, 24).contains("<< OLDER @4000000000000001.s"));

        app.handle_key(KeyCode::Char(']').into());
        assert!(matches!(
            rx.try_recv(),
            Ok(Request::Logs { follow: true, .. })
        ));
    }
}
