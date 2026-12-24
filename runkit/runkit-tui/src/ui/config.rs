//! Configuration viewer: every file runkit may show for the target (`run`, `finish`, `check`,
//! `conf`, `down`, `log/*`, `control/*`), with its metadata and text. Nothing is executed or read
//! here: the engine lists and reads the files (bounded, no-follow, display-safe) on request and
//! this screen only draws the answers.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use runkit_core::{FileEntry, FileKind, display_safe};

use crate::app::App;
use crate::ui::{ACCENT, BOLD, CURSOR, DIM, MARK, NO_MARK, WARN, fit, truncate, width, wrap};

const PAGE: u16 = 10;
/// The file list never takes more than this many cells (marker included).
const LIST_MAX: usize = 26;

/// `ls -F` style name: `@` marks a symlink, `?` anything else that is not a file.
fn label(e: &FileEntry) -> String {
    let tag = match e.kind {
        FileKind::File => "",
        FileKind::Dir => "/",
        FileKind::Symlink { .. } => "@",
        FileKind::Other => "?",
    };
    format!("{}{tag}", display_safe(&e.rel))
}

fn rwx(mode: u32) -> String {
    "rwxrwxrwx"
        .chars()
        .enumerate()
        .map(|(i, c)| if mode & (0o400 >> i) != 0 { c } else { '-' })
        .collect()
}

fn meta_lines(e: &FileEntry, cols: usize) -> Vec<Line<'static>> {
    let kind = match &e.kind {
        FileKind::File => "regular file",
        FileKind::Dir => "directory",
        FileKind::Symlink { .. } => "symlink",
        FileKind::Other => "special file (not read)",
    };
    let line = format!(
        " {}: {kind}, {} {:04o}, uid {} gid {}, {} bytes",
        display_safe(&e.rel),
        rwx(e.mode),
        e.mode & 0o7777,
        e.uid,
        e.gid,
        e.size
    );
    let mut out = vec![Line::styled(truncate(&line, cols), BOLD)];
    if let FileKind::Symlink { target, inside } = &e.kind {
        let note = if *inside {
            "stays inside the service directory: its target is shown"
        } else {
            "points outside the service directory: not followed, no text"
        };
        let t = truncate(&format!(" -> {} ({note})", display_safe(target)), cols);
        out.push(Line::styled(t, if *inside { DIM } else { WARN }));
    }
    out
}

/// Text of the selected file, wrapped (a continuation is indented two cells).
fn text_lines(app: &App, cols: usize) -> Vec<Line<'static>> {
    let Some(e) = app.config.entries.get(app.config.selected) else {
        return vec![];
    };
    let note = |t: &str| wrap(vec![Span::styled(format!(" {t}"), DIM)], 2, cols);
    match app.config.views.get(&e.rel) {
        None => note("loading..."),
        Some(Err(why)) => wrap(
            vec![Span::styled(
                format!(" cannot show it: {}", display_safe(why)),
                WARN,
            )],
            2,
            cols,
        ),
        Some(Ok(v)) => match &v.text {
            Some(t) if t.is_empty() => note("(empty file)"),
            Some(t) => t
                .lines()
                .flat_map(|l| wrap(vec![Span::raw(l.to_string())], 2, cols))
                .collect(),
            None => {
                note("no text: not a regular file, or a link that leaves the service directory")
            }
        },
    }
}

/// Widths of the list and the text column inside the border.
fn columns(inner_w: usize, app: &App) -> (usize, usize) {
    let longest = app
        .config
        .entries
        .iter()
        .map(|e| width(&label(e)))
        .max()
        .unwrap_or(8);
    let list = (longest + 3).clamp(12, LIST_MAX).min(inner_w / 3);
    (list, inner_w.saturating_sub(list + 1))
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered().title(" Configuration ");
    let Some(s) = app.target_service() else {
        f.render_widget(
            Paragraph::new(" No service selected. Press 2 and pick one.").block(block),
            area,
        );
        return;
    };
    let inner = block.inner(area);
    f.render_widget(block, area);
    let [head, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Service ", DIM),
            Span::styled(display_safe(&s.id.name).into_owned(), BOLD),
            Span::styled("  files are only read, never executed", DIM),
        ])),
        head,
    );
    if !app.config.listed {
        f.render_widget(Paragraph::new(Line::styled(" loading...", DIM)), body);
        return;
    }
    if app.config.entries.is_empty() {
        f.render_widget(
            Paragraph::new(Line::styled(
                " none of run, finish, check, conf, down, log/*, control/* exists in this service",
                DIM,
            )),
            body,
        );
        return;
    }
    let Some(e) = app.config.entries.get(app.config.selected) else {
        return;
    };
    let meta = meta_lines(e, usize::from(body.width));
    let [meta_area, sep, body] = Layout::vertical([
        Constraint::Length(meta.len() as u16),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(body);
    f.render_widget(Paragraph::new(meta), meta_area);
    let (list_w, text_w) = columns(usize::from(body.width), app);
    let [list, _, text] = Layout::horizontal([
        Constraint::Length(list_w as u16),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(body);
    // Keep the selected row on screen.
    let rows = usize::from(list.height);
    let first = (app.config.selected + 1).saturating_sub(rows);
    let items: Vec<Line> = app
        .config
        .entries
        .iter()
        .enumerate()
        .skip(first)
        .take(rows)
        .map(|(i, e)| {
            let on = i == app.config.selected;
            let text = fit(&label(e), list_w - 2);
            if on {
                Line::styled(format!("{MARK}{text}"), CURSOR.add_modifier(Modifier::BOLD))
            } else {
                Line::raw(format!("{NO_MARK}{text}"))
            }
        })
        .collect();
    f.render_widget(Paragraph::new(items), list);

    let content = text;
    f.render_widget(
        Paragraph::new(Line::styled("-".repeat(usize::from(sep.width)), DIM)),
        sep,
    );
    let all = text_lines(app, text_w);
    let max = all.len().saturating_sub(usize::from(content.height));
    let at = usize::from(app.config.scroll).min(max);
    let more = if max > 0 {
        format!(" {}/{} ", at + 1, max + 1)
    } else {
        String::new()
    };
    f.render_widget(Paragraph::new(all).scroll((at as u16, 0)), content);
    if !more.is_empty() {
        let w = width(&more) as u16;
        let r = Rect::new(
            sep.x + sep.width.saturating_sub(w),
            sep.y,
            w.min(sep.width),
            1,
        );
        f.render_widget(
            Paragraph::new(Span::styled(truncate(&more, usize::from(w)), ACCENT)),
            r,
        );
    }
}

/// How far the text can scroll, from the geometry of the last frame.
fn scroll_max(app: &App) -> u16 {
    let (w, h) = app.view.get();
    let inner_w = usize::from(w).saturating_sub(2);
    let (_, text_w) = columns(inner_w, app);
    let meta = app
        .config
        .entries
        .get(app.config.selected)
        .map_or(0, |e| meta_lines(e, inner_w).len());
    let visible = usize::from(h).saturating_sub(2 + 1 + meta + 1);
    let all = text_lines(app, text_w).len();
    u16::try_from(all.saturating_sub(visible)).unwrap_or(u16::MAX)
}

fn switch(app: &mut App, forward: bool) {
    let n = app.config.entries.len();
    if n == 0 {
        return;
    }
    let at = app.config.selected.min(n - 1);
    app.config.selected = (at + if forward { 1 } else { n - 1 }) % n;
    app.config.scroll = 0;
    app.read_selected_file();
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    let max = scroll_max(app);
    let at = app.config.scroll;
    match key.code {
        // the files are a vertical list beside the text: Up/Down choose, `j`/`k` scroll the text
        KeyCode::Down | KeyCode::Right | KeyCode::Char('h') => switch(app, true),
        KeyCode::Up | KeyCode::Left | KeyCode::Char('H') => switch(app, false),
        KeyCode::Char('k') => app.config.scroll = at.saturating_sub(1),
        KeyCode::Char('j') => app.config.scroll = (at + 1).min(max),
        KeyCode::PageUp => app.config.scroll = at.saturating_sub(PAGE),
        KeyCode::PageDown => app.config.scroll = (at + PAGE).min(max),
        KeyCode::Home | KeyCode::Char('g') => app.config.scroll = 0,
        KeyCode::End | KeyCode::Char('G') => app.config.scroll = max,
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use runkit_core::{Event, FileView, Request};

    use super::*;
    use crate::app::testutil::app;

    fn shot(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        format!("{}", t.backend())
    }

    fn entry(rel: &str, kind: FileKind, mode: u32) -> FileEntry {
        FileEntry {
            rel: rel.into(),
            kind,
            size: 12,
            mode,
            uid: 0,
            gid: 0,
        }
    }

    fn open() -> (App, std::sync::mpsc::Receiver<Request>) {
        let (mut app, rx) = app();
        app.handle_key(KeyCode::Char('C').into());
        let id = app.target.clone().unwrap();
        let entries = vec![
            entry("run", FileKind::File, 0o755),
            entry("conf", FileKind::File, 0o644),
            entry(
                "log/run",
                FileKind::Symlink {
                    target: "../run".into(),
                    inside: true,
                },
                0o777,
            ),
            entry(
                "control/t",
                FileKind::Symlink {
                    target: "/etc/passwd".into(),
                    inside: false,
                },
                0o777,
            ),
        ];
        app.on_event(Event::Files {
            id: id.clone(),
            entries: entries.clone(),
        });
        let run = (1..=40)
            .map(|i| format!("echo line {i}\n"))
            .collect::<String>();
        for (e, text) in entries.into_iter().zip([
            Some(format!("#!/bin/sh\n{run}")),
            Some("OPTS=-n\n".to_string()),
            Some("#!/bin/sh\nexec svlogd -tt main\n".to_string()),
            None,
        ]) {
            app.on_event(Event::FileRead {
                id: id.clone(),
                rel: e.rel.clone(),
                result: Ok(FileView { entry: e, text }),
            });
        }
        (app, rx)
    }

    #[test]
    fn entering_lists_and_selecting_reads() {
        let (mut app, rx) = app();
        app.handle_key(KeyCode::Char('C').into());
        let reqs: Vec<_> = rx.try_iter().collect();
        assert!(reqs.iter().any(|r| matches!(r, Request::ListFiles(_))));
        let id = app.target.clone().unwrap();
        app.on_event(Event::Files {
            id,
            entries: vec![
                entry("run", FileKind::File, 0o755),
                entry("conf", FileKind::File, 0o644),
            ],
        });
        let reqs: Vec<_> = rx.try_iter().collect();
        assert!(matches!(&reqs[..], [Request::ReadFile { rel, .. }] if rel == "run"));
        app.handle_key(KeyCode::Right.into());
        assert!(matches!(rx.try_recv(), Ok(Request::ReadFile { rel, .. }) if rel == "conf"));
        // Going back does not ask twice.
        app.handle_key(KeyCode::Left.into());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn panes_and_scroll() {
        let (mut app, _rx) = open();
        app.view.set((80, 20));
        app.handle_key(KeyCode::End.into());
        let max = app.config.scroll;
        assert!(max > 20, "a 41 line file scrolls: {max}");
        app.handle_key(KeyCode::Char('j').into());
        assert_eq!(app.config.scroll, max);
        app.handle_key(KeyCode::Right.into());
        assert_eq!((app.config.selected, app.config.scroll), (1, 0));
        app.handle_key(KeyCode::Left.into());
        app.handle_key(KeyCode::Left.into());
        assert_eq!(app.config.selected, 3);
        // Unhandled keys fall through to the global map.
        assert!(!handle_key(&mut app, KeyCode::Char('q').into()));
    }

    #[test]
    fn up_and_down_choose_the_file_and_other_keys_scroll_it() {
        let (mut app, _rx) = open();
        app.view.set((80, 20));
        let press = |app: &mut App, c: KeyCode| {
            app.handle_key(c.into());
            (app.config.selected, app.config.scroll)
        };
        assert_eq!(press(&mut app, KeyCode::Down), (1, 0));
        assert_eq!(press(&mut app, KeyCode::Up), (0, 0));
        assert_eq!(press(&mut app, KeyCode::Char('j')), (0, 1));
        assert_eq!(press(&mut app, KeyCode::Char('k')), (0, 0));
        assert!(press(&mut app, KeyCode::PageDown).1 > 1);
        assert_eq!(press(&mut app, KeyCode::Right), (1, 0));
        assert_eq!(press(&mut app, KeyCode::Left), (0, 0));
    }

    #[test]
    fn config_snapshots() {
        let (mut app, _rx) = open();
        insta::assert_snapshot!("config_80x24", shot(&app, 80, 24));
        insta::assert_snapshot!("config_120x40", shot(&app, 120, 40));
        app.handle_key(KeyCode::Left.into());
        insta::assert_snapshot!("config_outside_link_80x24", shot(&app, 80, 24));
    }

    #[test]
    fn metadata_is_one_full_width_line_above_the_body() {
        let (mut app, _rx) = open();
        app.handle_key(KeyCode::Right.into());
        app.handle_key(KeyCode::Right.into());
        let out = shot(&app, 80, 24);
        let meta = out
            .lines()
            .find(|l| l.contains("log/run: symlink"))
            .unwrap();
        assert!(meta.contains("bytes"), "{meta}");
    }

    #[test]
    fn nothing_listed_says_so() {
        let (mut app, _rx) = app();
        app.handle_key(KeyCode::Char('C').into());
        let id = app.target.clone().unwrap();
        assert!(shot(&app, 80, 24).contains("loading"));
        app.on_event(Event::Files {
            id,
            entries: vec![],
        });
        assert!(shot(&app, 80, 24).contains("none of run"));
    }
}
