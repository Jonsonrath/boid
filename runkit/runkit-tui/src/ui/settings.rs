//! Settings screen: the poll interval, the escalator preference and the extra user service
//! directories can be edited. A change is validated, written to the config file with
//! `Config::save` and applied to the running engine with `Request::Reconfigure`; the outcome is
//! shown on the screen. `user_available` is shown only.

use std::path::PathBuf;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use runkit_core::{Config, EscKind, display_safe};

use super::{BAD, BOLD, CURSOR, DIM, MARK, NO_MARK, OK, WARN, fit, wrap};
use crate::app::{App, Level, Message};

const ROWS: usize = 4;
const POLL: usize = 0;
const ESCALATE: usize = 1;
const SVDIRS: usize = 2;

fn paths(v: &[PathBuf]) -> String {
    if v.is_empty() {
        return "(none)".into();
    }
    v.iter()
        .map(|p| display_safe(&p.display().to_string()).into_owned())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `(name, value, explanation)`. Values are shown in full here; the screen truncates them.
fn rows(app: &App) -> [(&'static str, String, &'static str); ROWS] {
    let esc = match (app.esc_override, app.cfg.escalate) {
        (Some(k), _) => format!("{} (forced by --escalate or RUNKIT_ESCALATE)", k.name()),
        (None, Some(k)) => k.name().to_string(),
        (None, None) => "auto-detect".into(),
    };
    [
        (
            "poll_ms",
            format!("{} ms", app.cfg.poll_ms),
            "automatic refresh interval, 100 to 60000. Enter edits.",
        ),
        (
            "escalate",
            esc,
            "sudo, doas or pkexec. Enter cycles: auto, sudo, doas, pkexec.",
        ),
        (
            "user_svdirs",
            paths(&app.cfg.user_svdirs),
            "extra user service directories, comma separated, absolute or ~/. Enter edits.",
        ),
        (
            "user_available",
            paths(&app.cfg.user_available),
            "where user service definitions live (read-only here: edit the file)",
        ),
    ]
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let cols = usize::from(area.width).saturating_sub(2);
    let rows = rows(app);
    let sel = app.settings.selected.min(ROWS - 1);
    let mut lines = wrap(
        vec![Span::raw(format!(
            " Config file: {}",
            display_safe(&app.paths.config_file().display().to_string())
        ))],
        14,
        cols,
    );
    if app.config_override {
        lines.extend(wrap(
            vec![Span::styled(
                " Started with --config: saving would write a different file, so editing is off. Edit that file and restart runkit.",
                WARN,
            )],
            1,
            cols,
        ));
    } else {
        lines.push(Line::styled(
            " Saving rewrites the file (comments are not kept) and applies the change now.",
            DIM,
        ));
    }
    lines.push(Line::raw(""));
    let name_w = 15;
    for (i, (name, value, help)) in rows.iter().enumerate() {
        let on = i == sel;
        let first = if on { MARK } else { NO_MARK };
        let room = cols.saturating_sub(2 + name_w + 2);
        let text = format!("{first}{name:<name_w$} {}", fit(value, room));
        lines.push(Line::styled(text, if on { CURSOR } else { BOLD }));
        if on && let Some(buf) = &app.settings.edit {
            lines.push(Line::from(vec![
                Span::styled("   edit> ", BOLD),
                Span::raw(format!("{}_", display_safe(buf))),
            ]));
        }
        lines.extend(wrap(vec![Span::styled(format!("   {help}"), DIM)], 3, cols));
    }
    lines.push(Line::raw(""));
    let (_, full, _) = &rows[sel];
    lines.extend(wrap(
        vec![Span::styled(" Full value: ", DIM), Span::raw(full.clone())],
        13,
        cols,
    ));
    if let Some(m) = &app.settings.feedback {
        let (tag, style) = match m.level {
            Level::Info => ("saved: ", OK),
            Level::Warn => ("note: ", WARN),
            Level::Error => ("not saved: ", BAD),
        };
        lines.push(Line::raw(""));
        lines.extend(wrap(
            vec![
                Span::styled(format!(" {tag}"), style.patch(BOLD)),
                Span::styled(m.text.clone(), style),
            ],
            2,
            cols,
        ));
    }
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" Settings ")),
        area,
    );
}

fn feedback(app: &mut App, level: Level, text: &str) {
    let text = display_safe(text).into_owned();
    app.settings.feedback = Some(Message { level, text });
}

/// Re-reads the file, applies `change`, saves it and tells the engine. The effective config is
/// the saved one plus the escalator forced on the command line or in the environment, which is
/// never written to the file.
fn commit(app: &mut App, what: &str, change: impl FnOnce(&mut Config) -> Result<(), String>) {
    if app.config_override {
        feedback(
            app,
            Level::Error,
            "started with --config: edit that file instead",
        );
        return;
    }
    let mut file = match Config::load(&app.paths) {
        Ok(c) => c,
        Err(e) => {
            feedback(
                app,
                Level::Error,
                &format!("cannot read the config file: {e}"),
            );
            return;
        }
    };
    if let Err(e) = change(&mut file) {
        feedback(app, Level::Error, &e);
        return;
    }
    if let Err(e) = file.save(&app.paths) {
        feedback(app, Level::Error, &e.to_string());
        return;
    }
    let mut effective = file;
    if let Some(k) = app.esc_override {
        effective.escalate = Some(k);
    }
    app.apply_config(effective);
    feedback(
        app,
        Level::Info,
        &format!("{what}; the config file was written and the change applied"),
    );
}

fn begin_edit(app: &mut App) {
    if app.config_override {
        feedback(
            app,
            Level::Error,
            "started with --config: edit that file instead",
        );
        return;
    }
    let start = match app.settings.selected {
        POLL => Some(app.cfg.poll_ms.to_string()),
        SVDIRS => Some(
            app.cfg
                .user_svdirs
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        ESCALATE => {
            cycle_escalator(app);
            None
        }
        _ => {
            feedback(
                app,
                Level::Warn,
                "user_available is read-only here: edit the config file",
            );
            None
        }
    };
    if start.is_some() {
        app.settings.feedback = None;
    }
    app.settings.edit = start;
}

/// auto, sudo, doas, pkexec, from what the file says.
fn cycle_escalator(app: &mut App) {
    commit(app, "escalator preference changed", |c| {
        c.escalate = match c.escalate {
            None => Some(EscKind::Sudo),
            Some(EscKind::Sudo) => Some(EscKind::Doas),
            Some(EscKind::Doas) => Some(EscKind::Pkexec),
            Some(EscKind::Pkexec) => None,
        };
        Ok(())
    });
}

fn finish_edit(app: &mut App) {
    let Some(text) = app.settings.edit.take() else {
        return;
    };
    let home = app.paths.home.clone();
    match app.settings.selected {
        POLL => match runkit_core::parse_poll(&text) {
            Ok(ms) => commit(app, &format!("poll_ms set to {ms}"), |c| {
                c.poll_ms = ms;
                Ok(())
            }),
            Err(e) => keep_editing(app, text, &e),
        },
        SVDIRS => match runkit_core::parse_dirs(&text, &home) {
            Ok(dirs) => commit(app, "user_svdirs changed", |c| {
                c.user_svdirs = dirs;
                Ok(())
            }),
            Err(e) => keep_editing(app, text, &e),
        },
        _ => {}
    }
}

/// A rejected value leaves the text box open so it can be fixed.
fn keep_editing(app: &mut App, text: String, why: &str) {
    feedback(app, Level::Error, why);
    app.settings.edit = Some(text);
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    if let Some(buf) = app.settings.edit.as_mut() {
        match key.code {
            KeyCode::Enter => finish_edit(app),
            KeyCode::Esc => app.settings.edit = None,
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => buf.clear(),
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                buf.push(c);
            }
            _ => {}
        }
        return true;
    }
    let s = &mut app.settings.selected;
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => *s = s.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => *s = (*s + 1).min(ROWS - 1),
        KeyCode::Enter | KeyCode::Char('e') => begin_edit(app),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use runkit_core::testkit::{FakeRunner, FixtureRoot};
    use runkit_core::{Event, Request};

    use super::*;
    use crate::app::testutil::app;

    fn k(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn typed(app: &mut App, s: &str) {
        for c in s.chars() {
            handle_key(app, k(KeyCode::Char(c)));
        }
    }

    /// An app on a fixture root, so saves land in the tempdir.
    fn on_fixture() -> (FixtureRoot, App, std::sync::mpsc::Receiver<Request>) {
        let fx = FixtureRoot::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let paths = fx.paths();
        let cfg = Config::defaults(&paths.home);
        let mut app = App::new(tx, paths, cfg);
        app.settings.selected = 0;
        (fx, app, rx)
    }

    #[test]
    fn selection_moves_within_bounds() {
        let (mut app, _rx) = app();
        assert!(handle_key(&mut app, k(KeyCode::Up)));
        assert_eq!(app.settings.selected, 0);
        for _ in 0..10 {
            handle_key(&mut app, k(KeyCode::Down));
        }
        assert_eq!(app.settings.selected, ROWS - 1);
        assert!(!handle_key(&mut app, k(KeyCode::Char('q'))));
    }

    #[test]
    fn editing_poll_saves_and_reconfigures() {
        let (fx, mut app, rx) = on_fixture();
        handle_key(&mut app, k(KeyCode::Enter));
        assert_eq!(app.settings.edit.as_deref(), Some("2000"));
        // Editing consumes every key, q included.
        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        typed(&mut app, "q 750");
        assert!(!app.quit);
        handle_key(&mut app, k(KeyCode::Enter));
        assert!(
            app.settings.edit.is_some(),
            "a bad value keeps the box open"
        );
        assert_eq!(app.settings.feedback.as_ref().unwrap().level, Level::Error);
        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        typed(&mut app, "750");
        handle_key(&mut app, k(KeyCode::Enter));
        assert!(app.settings.edit.is_none());
        assert_eq!(app.settings.feedback.as_ref().unwrap().level, Level::Info);
        assert_eq!(app.cfg.poll_ms, 750);
        assert!(matches!(rx.try_recv(), Ok(Request::Reconfigure(c)) if c.poll_ms == 750));
        let saved = Config::load(&fx.paths()).unwrap();
        assert_eq!(saved.poll_ms, 750);
    }

    #[test]
    fn escalator_cycles_but_a_forced_one_is_not_persisted() {
        let (fx, mut app, rx) = on_fixture();
        app.esc_override = Some(EscKind::Pkexec);
        app.settings.selected = ESCALATE;
        handle_key(&mut app, k(KeyCode::Enter));
        assert_eq!(
            Config::load(&fx.paths()).unwrap().escalate,
            Some(EscKind::Sudo)
        );
        // The forced escalator still wins in the running config.
        assert!(
            matches!(rx.try_recv(), Ok(Request::Reconfigure(c)) if c.escalate == Some(EscKind::Pkexec))
        );
        for _ in 0..3 {
            handle_key(&mut app, k(KeyCode::Enter));
        }
        // sudo, doas, pkexec, then back to auto-detect.
        assert_eq!(Config::load(&fx.paths()).unwrap().escalate, None);
    }

    #[test]
    fn svdirs_must_be_absolute_and_config_override_blocks_saving() {
        let (fx, mut app, _rx) = on_fixture();
        app.settings.selected = SVDIRS;
        handle_key(&mut app, k(KeyCode::Enter));
        typed(&mut app, "nope");
        handle_key(&mut app, k(KeyCode::Enter));
        assert_eq!(app.settings.feedback.as_ref().unwrap().level, Level::Error);
        handle_key(&mut app, k(KeyCode::Esc));
        assert!(app.settings.edit.is_none());
        assert!(!fx.paths().config_file().exists());
        app.config_override = true;
        handle_key(&mut app, k(KeyCode::Enter));
        assert!(app.settings.edit.is_none());
        assert!(
            app.settings
                .feedback
                .as_ref()
                .unwrap()
                .text
                .contains("--config")
        );
    }

    #[test]
    fn an_edit_reaches_a_real_engine() {
        let fx = FixtureRoot::new();
        let paths = fx.paths();
        let cfg = Config::defaults(&paths.home);
        let engine = runkit_core::spawn(
            cfg.clone(),
            paths.clone(),
            std::sync::Arc::new(FakeRunner::new()),
        );
        let mut app = App::new(engine.tx.clone(), paths, cfg);
        let wait = Duration::from_secs(5);
        while app.snapshot().is_none() {
            app.on_event(engine.rx.recv_timeout(wait).unwrap());
        }
        handle_key(&mut app, k(KeyCode::Enter));
        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        typed(&mut app, "900");
        handle_key(&mut app, k(KeyCode::Enter));
        // The engine rescans after a reconfigure: a new snapshot follows.
        let before = app.snapshot().map(|s| s.generation);
        loop {
            let ev = engine.rx.recv_timeout(wait).unwrap();
            let snap = matches!(ev, Event::Snapshot(_));
            app.on_event(ev);
            if snap && app.snapshot().map(|s| s.generation) != before {
                break;
            }
        }
        engine.shutdown(wait);
    }

    #[test]
    fn long_values_are_cut_with_an_ellipsis() {
        let (mut app, _rx) = app();
        app.cfg.user_svdirs = (0..8)
            .map(|i| format!("/srv/very/long/service/directory/{i}").into())
            .collect();
        app.settings.selected = SVDIRS;
        app.handle_key(KeyCode::Char('7').into());
        let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
        t.draw(|f| crate::ui::draw(f, &app)).unwrap();
        let out = t.backend().to_string();
        assert!(out.contains('…'), "{out}");
        assert!(out.contains("Full value"), "{out}");
    }
}
