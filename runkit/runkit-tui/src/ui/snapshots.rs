//! Snapshots screen: lists the snapper snapshots of `/`, creates, renames, marks and deletes them,
//! compares one with the running system and rolls back. Everything needs root (`/.snapshots` is
//! private), so each action opens the confirmation dialog with its script, and nothing is read
//! before the user asks for it.

use std::cell::Cell;
use std::time::Instant;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use runkit_core::snapshots::{
    self, Action, Entry, FILES_MAX, Kind, PackageChange, Ref, Support, check_description,
};
use runkit_core::{Outcome, Plan, ScriptReport, display_safe};

use super::{ACCENT, BAD, BOLD, CURSOR, DIM, MARK, NO_MARK, OK, WARN, fit, wrap};
use crate::app::{App, Confirm, Level};
use crate::privileged;

/// The text box: a new snapshot (`at` is `None`) or a new description for one.
#[derive(Debug, Clone, Default)]
pub struct Input {
    pub at: Option<Ref>,
    pub text: String,
    pub important: bool,
}

/// Result of a comparison, shown instead of the list until Esc.
#[derive(Debug, Clone)]
pub struct Viewer {
    pub title: String,
    /// Display-safe lines; the first character (`+`, `-`, `~` or none) picks the colour.
    pub lines: Vec<String>,
    pub scroll: usize,
}

#[derive(Debug, Clone, Default)]
pub struct SnapshotsState {
    pub support: Option<Support>,
    /// The running root is this snapshot.
    pub booted: Option<u32>,
    /// `None` until the list was read (as root) for the first time.
    pub entries: Option<Vec<Entry>>,
    pub selected: usize,
    /// The screen must consume every key while `Some`.
    pub input: Option<Input>,
    pub viewer: Option<Viewer>,
    /// The action in the dialog or being run; its script's output belongs to this screen.
    pub action: Option<Action>,
    /// A rollback finished: the restored root is used from the next boot.
    pub reboot_to: Option<u32>,
}

/// Called when the screen opens: cheap checks that need no root.
pub fn enter(app: &mut App) {
    app.snapshots.support = snapshots::detect(&app.paths);
    app.snapshots.booted = snapshots::booted_snapshot(&app.paths);
}

fn selected(app: &App) -> Option<&Entry> {
    app.snapshots.entries.as_ref()?.get(app.snapshots.selected)
}

/// Opens the confirmation dialog for `action`.
fn request(app: &mut App, action: Action) {
    let Some(support) = app.snapshots.support else {
        return;
    };
    if app.escalator().is_none() {
        app.set_status(
            Level::Warn,
            "no privilege escalator available (off with --root): snapshots need root",
        );
        return;
    }
    let script = match snapshots::script(&action, support, &app.paths) {
        Ok(s) => s,
        Err(e) => {
            app.set_status(Level::Error, &runkit_core::plan_error_text(&e));
            return;
        }
    };
    let entry = selected(app);
    let (mut warnings, mut typed) = (vec![], None);
    match &action {
        a if a.read_only() => warnings.push("Read-only: changes nothing.".into()),
        Action::Delete(at) => {
            warnings.push(format!(
                "Snapshot {} cannot be restored afterwards.",
                at.number
            ));
            if entry.is_some_and(|e| e.important) {
                warnings.push("It is marked important.".into());
                typed = Some(format!("delete {}", at.number));
            }
        }
        Action::Rollback(at) => {
            warnings.push(format!(
                "The system goes back to {} at the next boot. Packages and settings changed since \
                 then are gone from the new root.",
                at.date
            ));
            warnings.push(
                "Your files in /home, and /nix and /var/log, are not rolled back. The current \
                 root is kept as a backup for a while."
                    .into(),
            );
            typed = Some(format!("rollback {}", at.number));
        }
        _ => {}
    }
    app.snapshots.action = Some(action);
    app.confirm = Some(Confirm {
        plan: Plan {
            request: vec![],
            direct: vec![],
            script: Some(script),
            warnings,
            needs_typed_confirm: typed,
            generation: 0,
            created_at: Instant::now(),
        },
        typed: String::new(),
        scroll: 0,
        opened: Instant::now(),
        max_scroll: Cell::new(0),
    });
}

/// Takes the outcome of the action that just ran.
pub fn done(app: &mut App, action: Action, report: &ScriptReport) {
    let (summary, ok) = privileged::summarize(report);
    let output = report.overlay.as_deref().unwrap_or_default();
    if !ok {
        let changed = matches!(report.outcome, Outcome::Failed { .. })
            && report.warnings.iter().any(|(_, w)| w == "failed: changed");
        if changed {
            app.note(
                Level::Error,
                "nothing was changed: that snapshot is not the one in the list any more, press r",
            );
        } else {
            app.note(Level::Error, &format!("{}: {summary}", action.title()));
        }
        return;
    }
    match &action {
        Action::Packages(at) => {
            let lines: Vec<String> = snapshots::parse_packages(output)
                .iter()
                .map(package_line)
                .collect();
            open_viewer(
                app,
                format!("Packages: snapshot {} -> now", at.number),
                lines,
            );
        }
        Action::Files(at) => {
            // `+..... /path` created, `-..... /path` deleted, anything else changed
            let lines: Vec<String> = output
                .lines()
                .map(|l| match l.chars().next() {
                    Some('+' | '-') | None => l.to_owned(),
                    Some(_) => format!("~{}", l.get(1..).unwrap_or_default()),
                })
                .collect();
            let cut = if lines.len() >= FILES_MAX {
                format!(", first {FILES_MAX}")
            } else {
                String::new()
            };
            open_viewer(
                app,
                format!("Files: snapshot {} -> now{cut}", at.number),
                lines,
            );
        }
        _ => {
            match snapshots::parse_list(output) {
                Ok(list) => set_entries(app, list),
                Err(e) => {
                    app.note(Level::Error, &format!("{} done, but {e}", action.title()));
                    return;
                }
            }
            if let Action::Rollback(at) = &action {
                app.snapshots.reboot_to = Some(at.number);
            }
            if report.warnings.is_empty() {
                app.note(Level::Info, &format!("{}: done", action.title()));
            } else {
                app.note(
                    Level::Warn,
                    &format!(
                        "{}: done, but the boot menu was not refreshed",
                        action.title()
                    ),
                );
            }
        }
    }
}

fn set_entries(app: &mut App, list: Vec<Entry>) {
    let keep = selected(app).map(Entry::reference);
    let at = keep.and_then(|k| list.iter().position(|e| e.reference() == k));
    let last = list.len().saturating_sub(1);
    app.snapshots.selected = at.unwrap_or(app.snapshots.selected.min(last));
    app.snapshots.entries = Some(list);
}

fn package_line(c: &PackageChange) -> String {
    let safe = |s: &str| display_safe(s).into_owned();
    match c {
        PackageChange::Added { name, version } => format!("+ {} {}", safe(name), safe(version)),
        PackageChange::Removed { name, version } => format!("- {} {}", safe(name), safe(version)),
        PackageChange::Changed { name, from, to } => {
            format!("~ {} {} -> {}", safe(name), safe(from), safe(to))
        }
    }
}

fn open_viewer(app: &mut App, title: String, mut lines: Vec<String>) {
    let title = format!("{title} ({} differences)", lines.len());
    if lines.is_empty() {
        lines.push("No differences.".into());
    }
    app.status = None;
    app.snapshots.viewer = Some(Viewer {
        title,
        lines,
        scroll: 0,
    });
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let st = &app.snapshots;
    let cols = usize::from(area.width).saturating_sub(2);
    let rows = usize::from(area.height).saturating_sub(2);
    if let Some(v) = &st.viewer {
        let lines: Vec<Line> = v
            .lines
            .iter()
            .skip(v.scroll)
            .take(rows)
            .map(|l| {
                let style = match l.chars().next() {
                    Some('+') => OK,
                    Some('-') => BAD,
                    Some('~') => WARN,
                    _ => DIM,
                };
                Line::styled(fit(l, cols), style)
            })
            .collect();
        let block = Block::bordered().title(format!(" {} ", v.title));
        f.render_widget(Paragraph::new(lines).block(block), area);
        return;
    }
    let mut top: Vec<Line> = vec![];
    if let Some(n) = st.booted {
        top.extend(wrap(
            vec![Span::styled(
                format!(
                    " ! You booted snapshot {n}: it is read-only. Roll back to it (B) to keep it."
                ),
                WARN.add_modifier(Modifier::BOLD),
            )],
            3,
            cols,
        ));
    }
    if let Some(n) = st.reboot_to {
        top.extend(wrap(
            vec![Span::styled(
                format!(
                    " ! Rolled back to snapshot {n}: reboot to use it. Changes made now are lost."
                ),
                WARN.add_modifier(Modifier::BOLD),
            )],
            3,
            cols,
        ));
    }
    if let Some(i) = &st.input {
        let what = match &i.at {
            Some(at) => format!(" New description for snapshot {}: ", at.number),
            None if i.important => " New important snapshot, description: ".into(),
            None => " New snapshot, description: ".into(),
        };
        top.extend(wrap(
            vec![
                Span::styled(what, BOLD),
                Span::styled(format!("{}_", display_safe(&i.text)), ACCENT),
            ],
            3,
            cols,
        ));
    }
    let title = match (&st.support, &st.entries) {
        (None, _) => {
            top.push(Line::raw(
                " Not available: this needs snapper with a config for /",
            ));
            top.push(Line::raw(" (/etc/snapper/configs/root), on a Btrfs root."));
            " Snapshots ".into()
        }
        (Some(_), None) => {
            top.push(Line::raw(
                " Only root can read snapshots. Press r to load the list,",
            ));
            top.push(Line::raw(
                " or c to create one. runkit asks first, as always.",
            ));
            " Snapshots ".into()
        }
        (Some(_), Some(l)) if l.is_empty() => {
            top.push(Line::raw(" No snapshots yet. Press c to create one."));
            " Snapshots (0) ".into()
        }
        (Some(_), Some(l)) => {
            top.push(Line::styled(
                fit(
                    &format!("  {:>5}  {:<19}  {:<9} Description", "No.", "Taken", "Type"),
                    cols,
                ),
                BOLD,
            ));
            format!(" Snapshots ({}, newest first; ! important) ", l.len())
        }
    };
    let room = rows.saturating_sub(top.len());
    if let Some(list) = &st.entries {
        let first = (st.selected + 1).saturating_sub(room.max(1));
        for (i, e) in list.iter().enumerate().skip(first).take(room) {
            let kind = match (e.kind, e.pre) {
                (Kind::Single, _) => "single".into(),
                (Kind::Pre, _) => "before".into(),
                (Kind::Post, Some(n)) => format!("after {n}"),
                (Kind::Post, None) => "after".into(),
            };
            let text = format!(
                "{}{}{:>4}  {:<19}  {kind:<9} {}",
                if i == st.selected { MARK } else { NO_MARK },
                if e.important { '!' } else { ' ' },
                e.number,
                display_safe(&e.date),
                display_safe(&e.description),
            );
            let line = Line::raw(fit(&text, cols));
            top.push(if i == st.selected {
                line.style(CURSOR)
            } else {
                line
            });
        }
    }
    f.render_widget(
        Paragraph::new(top).block(Block::bordered().title(title)),
        area,
    );
}

/// Page size of the last frame.
fn page(app: &App) -> usize {
    usize::from(app.view.get().1).saturating_sub(3).max(1)
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    if app.snapshots.input.is_some() {
        input_key(app, key);
        return true;
    }
    if app.snapshots.viewer.is_some() {
        return viewer_key(app, key);
    }
    if app.snapshots.support.is_none() {
        return false;
    }
    let last = app
        .snapshots
        .entries
        .as_ref()
        .map_or(0, |l| l.len().saturating_sub(1));
    let page = page(app);
    let sel = &mut app.snapshots.selected;
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => *sel = sel.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => *sel = (*sel + 1).min(last),
        KeyCode::PageUp => *sel = sel.saturating_sub(page),
        KeyCode::PageDown => *sel = (*sel + page).min(last),
        KeyCode::Home | KeyCode::Char('g') => *sel = 0,
        KeyCode::End | KeyCode::Char('G') => *sel = last,
        KeyCode::Char('r') => request(app, Action::List),
        KeyCode::Char('c') => app.snapshots.input = Some(Input::default()),
        KeyCode::Char(c @ ('E' | '!' | 'x' | 'B' | 'f' | 'p')) => on_selected(app, c),
        KeyCode::Enter => on_selected(app, 'p'),
        _ => return false,
    }
    true
}

fn on_selected(app: &mut App, c: char) {
    let Some(e) = selected(app).cloned() else {
        app.set_status(
            Level::Warn,
            "no snapshot selected: press r to load the list",
        );
        return;
    };
    let at = e.reference();
    let action = match c {
        'E' => {
            app.snapshots.input = Some(Input {
                at: Some(at),
                text: e.description,
                important: e.important,
            });
            return;
        }
        '!' => Action::SetImportant {
            at,
            important: !e.important,
        },
        'x' => Action::Delete(at),
        'B' if app.snapshots.support.is_some_and(|s| !s.rollback) => {
            app.set_status(
                Level::Warn,
                "rolling back needs void-rollback, which is not installed",
            );
            return;
        }
        'B' => Action::Rollback(at),
        'f' => Action::Files(at),
        _ => Action::Packages(at),
    };
    request(app, action);
}

fn viewer_key(app: &mut App, key: KeyEvent) -> bool {
    let page = page(app);
    let Some(v) = app.snapshots.viewer.as_mut() else {
        return false;
    };
    let max = v.lines.len().saturating_sub(page);
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => v.scroll = v.scroll.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => v.scroll = (v.scroll + 1).min(max),
        KeyCode::PageUp => v.scroll = v.scroll.saturating_sub(page),
        KeyCode::PageDown => v.scroll = (v.scroll + page).min(max),
        KeyCode::Home | KeyCode::Char('g') => v.scroll = 0,
        KeyCode::End | KeyCode::Char('G') => v.scroll = max,
        KeyCode::Esc => app.snapshots.viewer = None,
        _ => return false,
    }
    true
}

fn input_key(app: &mut App, key: KeyEvent) {
    let Some(i) = app.snapshots.input.as_mut() else {
        return;
    };
    match key.code {
        KeyCode::Esc => app.snapshots.input = None,
        KeyCode::Tab if i.at.is_none() => i.important = !i.important,
        KeyCode::Backspace => {
            i.text.pop();
        }
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => i.text.clear(),
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => i.text.push(c),
        KeyCode::Enter => {
            let description = i.text.trim().to_owned();
            if let Err(e) = check_description(&description) {
                app.set_status(Level::Warn, &e);
                return;
            }
            let Some(i) = app.snapshots.input.take() else {
                return;
            };
            let action = match i.at {
                Some(at) => Action::Describe { at, description },
                None => Action::Create {
                    description,
                    important: i.important,
                },
            };
            request(app, action);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use runkit_core::{EscKind, Escalator, Event};

    use super::*;
    use crate::app::Screen;
    use crate::app::testutil::{app, snapshot};

    const LIST: &str = r#"{"root": [
      {"number": 0, "type": "single", "pre-number": null, "date": "", "cleanup": "", "description": "current", "userdata": null},
      {"number": 1, "type": "single", "pre-number": null, "date": "2026-12-21 23:40:11", "cleanup": "number", "description": "installer baseline", "userdata": {"important": "yes"}},
      {"number": 2, "type": "pre", "pre-number": null, "date": "2026-12-22 08:00:00", "cleanup": "number", "description": "xbps-install -Su", "userdata": {"important": "yes"}},
      {"number": 3, "type": "post", "pre-number": 2, "date": "2026-12-22 08:05:00", "cleanup": "number", "description": "xbps-install -Su", "userdata": null},
      {"number": 4, "type": "single", "pre-number": null, "date": "2026-12-22 09:30:00", "cleanup": "number", "description": "evil \u001b[31m text", "userdata": null}
    ]}"#;

    fn report(outcome: Outcome, warnings: Vec<(usize, String)>, out: &str) -> ScriptReport {
        ScriptReport {
            outcome,
            steps_ok: vec![1],
            warnings,
            skipped: vec![],
            exit: Some(0),
            stdout: String::new(),
            stderr: String::new(),
            overlay: Some(out.into()),
            duration: Duration::ZERO,
        }
    }

    /// The Snapshots screen on a system with snapper, `void-rollback` and sudo.
    fn ready() -> App {
        let (mut app, _rx) = app();
        let mut snap = snapshot();
        snap.escalator = Some(Escalator {
            kind: EscKind::Sudo,
            path: "/usr/bin/sudo".into(),
        });
        app.on_event(Event::Snapshot(Arc::new(snap)));
        app.goto(Screen::Snapshots);
        assert_eq!(app.snapshots.support, None, "the test root has no snapper");
        app.snapshots.support = Some(Support {
            rollback: true,
            boot_sync: true,
        });
        app
    }

    fn loaded() -> App {
        let mut app = ready();
        done(
            &mut app,
            Action::List,
            &report(Outcome::Success, vec![], LIST),
        );
        app.status = None;
        app
    }

    fn keys(app: &mut App, s: &str) {
        for c in s.chars() {
            app.handle_key(KeyEvent::from(KeyCode::Char(c)));
        }
    }

    fn enter(app: &mut App) {
        app.handle_key(KeyEvent::from(KeyCode::Enter));
    }

    fn draw(app: &App) -> String {
        let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        let mut out = t.backend().to_string();
        // the script's random nonce
        if let Some(i) = out.find("| N=").map(|i| i + 4) {
            out.replace_range(i..i + 32, &"0".repeat(32));
        }
        out
    }

    #[test]
    fn nothing_is_read_before_the_user_confirms() {
        let mut app = ready();
        assert!(draw(&app).contains("Press r to load the list"));
        keys(&mut app, "r");
        assert_eq!(app.snapshots.action, Some(Action::List));
        assert!(app.take_script_job().is_none());
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(app.snapshots.action, None, "cancelling forgets the action");
        keys(&mut app, "ry");
        assert!(app.take_script_job().is_some());
    }

    #[test]
    fn list_and_comparison_views() {
        let mut app = loaded();
        insta::assert_snapshot!("list", draw(&app));
        let at = selected(&app).unwrap().reference();
        done(
            &mut app,
            Action::Packages(at),
            &report(
                Outcome::Success,
                vec![],
                "< ii bash-5.2_1 x\n< ii old-1.0_1 x\n> ii bash-5.3_1 x\n> ii new-2.0_1 x",
            ),
        );
        insta::assert_snapshot!("packages", draw(&app));
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        assert!(app.snapshots.viewer.is_none() && app.screen == Screen::Snapshots);
    }

    #[test]
    fn rollback_and_deleting_an_important_one_need_the_typed_text() {
        let mut app = loaded();
        keys(&mut app, "GB"); // the oldest, number 1
        insta::assert_snapshot!("rollback_dialog", draw(&app));
        enter(&mut app);
        assert!(app.take_script_job().is_none(), "not typed yet");
        keys(&mut app, "rollback 1");
        enter(&mut app);
        assert!(app.take_script_job().is_some());
        let action = app.snapshots.action.take().unwrap();
        done(&mut app, action, &report(Outcome::Success, vec![], LIST));
        assert!(draw(&app).contains("reboot to use it"));

        let mut app = loaded();
        keys(&mut app, "x"); // number 4 is not important
        assert_eq!(app.confirm.take().unwrap().plan.needs_typed_confirm, None);
        keys(&mut app, "Gx");
        let typed = app
            .confirm
            .as_ref()
            .unwrap()
            .plan
            .needs_typed_confirm
            .clone();
        assert_eq!(typed.as_deref(), Some("delete 1"));
    }

    #[test]
    fn create_takes_text_and_every_key_while_typing() {
        let mut app = ready();
        keys(&mut app, "cq?1 x");
        assert!(!app.quit && app.screen == Screen::Snapshots);
        app.handle_key(KeyEvent::from(KeyCode::Tab));
        enter(&mut app);
        assert!(app.snapshots.input.is_some(), "? is refused");
        for _ in 0.."q?1 x".len() {
            app.handle_key(KeyEvent::from(KeyCode::Backspace));
        }
        keys(&mut app, "before games");
        enter(&mut app);
        assert_eq!(
            app.snapshots.action,
            Some(Action::Create {
                description: "before games".into(),
                important: true
            })
        );
    }

    #[test]
    fn a_reused_number_and_other_failures_keep_the_list() {
        let mut app = loaded();
        let at = selected(&app).unwrap().reference();
        done(
            &mut app,
            Action::Delete(at.clone()),
            &report(
                Outcome::Failed { step: 1, rc: -1 },
                vec![(1, "failed: changed".into())],
                "",
            ),
        );
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .text
                .contains("nothing was changed")
        );
        done(
            &mut app,
            Action::Delete(at),
            &report(Outcome::NotRun, vec![], ""),
        );
        assert_eq!(app.status.as_ref().unwrap().level, Level::Error);
        assert_eq!(app.snapshots.entries.as_ref().unwrap().len(), 4);
    }

    #[test]
    fn the_selection_follows_its_snapshot() {
        let mut app = loaded();
        keys(&mut app, "j"); // number 3
        let shorter = LIST.replace("\"number\": 4", "\"number\": 0");
        done(
            &mut app,
            Action::List,
            &report(Outcome::Success, vec![], &shorter),
        );
        assert_eq!(selected(&app).unwrap().number, 3);
    }
}
