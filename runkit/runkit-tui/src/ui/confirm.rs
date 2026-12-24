//! The confirmation dialog: target, operation, warnings, direct steps and the privileged script
//! verbatim. Protected services need their name typed.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use runkit_core::{PLAN_TTL, Scope, display_safe, display_safe_text};

use super::{ACCENT, BAD, BOLD, DIM, WARN, truncate, width, wrap};
use crate::app::{App, Confirm, Level};

/// Widest dialog, in cells including the border.
const MAX_WIDTH: usize = 100;

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let Some(c) = &app.confirm else { return };
    let max_w = usize::from(area.width.saturating_sub(2)).clamp(10, MAX_WIDTH);
    let lines = body_lines(app, c, max_w - 2);
    let typed = c.plan.needs_typed_confirm.as_ref().map(|name| {
        let line = Line::from(vec![
            Span::styled(
                format!(
                    "{}ype \"{}\" to confirm: ",
                    if c.plan.request.is_empty() {
                        "T"
                    } else {
                        "Protected service: t"
                    },
                    display_safe(name)
                ),
                BAD.add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{}_", display_safe(&c.typed)), BOLD),
        ]);
        wrap(line.spans, 4, max_w - 2)
    });
    let hint = format!(
        "{}   Esc/n cancel   Up/Down scroll",
        if typed.is_some() {
            "Enter confirm (text must match)"
        } else {
            "Enter/y confirm"
        }
    );
    let content_w = lines
        .iter()
        .chain(typed.iter().flatten())
        .map(Line::width)
        .chain([width(&hint)])
        .max()
        .unwrap_or(0);
    let w = (content_w + 2).clamp(30.min(max_w), max_w) as u16;
    let typed_h = typed.as_ref().map_or(0, Vec::len) as u16;
    let want = lines.len() as u16 + typed_h + 1 + 2;
    let h = want
        .min(area.height.saturating_sub(2))
        .max(5.min(area.height));
    let rect = Rect::new(
        area.x + (area.width.saturating_sub(w)) / 2,
        area.y + (area.height.saturating_sub(h)) / 2,
        w.min(area.width),
        h.min(area.height),
    );
    f.render_widget(Clear, rect);
    let block = Block::bordered()
        .title(Span::styled(" Confirm ", BOLD))
        .border_style(WARN);
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let [body, input, hints] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(typed_h.min(inner.height.saturating_sub(2))),
        Constraint::Length(1),
    ])
    .areas(inner);
    let max_scroll = (lines.len() as u16).saturating_sub(body.height);
    c.max_scroll.set(max_scroll);
    f.render_widget(
        Paragraph::new(lines).scroll((c.scroll.min(max_scroll), 0)),
        body,
    );
    if let Some(t) = typed {
        f.render_widget(Paragraph::new(t), input);
    }
    f.render_widget(
        Paragraph::new(truncate(&hint, usize::from(inner.width))).style(DIM),
        hints,
    );
}

fn body_lines(app: &App, c: &Confirm, cols: usize) -> Vec<Line<'static>> {
    let mut out = vec![Line::styled("Operation and target:", BOLD)];
    for (id, op) in &c.plan.request {
        let scope = match &id.scope {
            Scope::System => "System".to_string(),
            Scope::User { svdir } => format!("User, {}", display_safe(&svdir.to_string_lossy())),
        };
        out.extend(wrap(
            vec![
                Span::styled(
                    format!("  {}", runkit_core::op_name(op)),
                    ACCENT.add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("  {}  ({scope})", display_safe(&id.name))),
            ],
            4,
            cols,
        ));
    }
    if let Some(a) = &app.snapshots.action {
        out.push(Line::styled(
            format!("  {}", a.title()),
            ACCENT.add_modifier(Modifier::BOLD),
        ));
    }
    if !c.plan.warnings.is_empty() {
        out.push(Line::raw(""));
        out.push(Line::styled("Warnings:", WARN.add_modifier(Modifier::BOLD)));
        for w in &c.plan.warnings {
            out.extend(wrap(
                vec![Span::styled(format!("  ! {}", display_safe(w)), WARN)],
                4,
                cols,
            ));
        }
    }
    if !c.plan.direct.is_empty() {
        out.push(Line::raw(""));
        out.push(Line::styled("Steps run as your user:", BOLD));
        for (i, (id, step)) in c.plan.direct.iter().enumerate() {
            let head = format!("  {}. ", i + 1);
            let indent = head.len();
            out.extend(wrap(
                vec![Span::raw(format!(
                    "{head}{}: {}",
                    display_safe(&id.name),
                    runkit_core::describe_step(step)
                ))],
                indent,
                cols,
            ));
        }
    }
    out.push(Line::raw(""));
    match &c.plan.script {
        Some(script) => {
            let esc = app.escalator().map_or("the escalator", |e| e.kind.name());
            out.extend(wrap(
                vec![Span::styled(
                    format!("Privileged: runs as root through {esc}, exactly this script:"),
                    BOLD,
                )],
                2,
                cols,
            ));
            for l in display_safe_text(&script.text).lines() {
                out.extend(wrap(
                    vec![Span::styled(format!("  | {l}"), ACCENT)],
                    6,
                    cols,
                ));
            }
        }
        None => out.push(Line::styled(
            "No privileged step: nothing runs as root.",
            DIM,
        )),
    }
    out
}

/// The dialog consumes every key while it is open.
pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    let typed = app
        .confirm
        .as_ref()
        .is_some_and(|c| c.plan.needs_typed_confirm.is_some());
    match key.code {
        KeyCode::Enter => accept(app),
        KeyCode::Esc => app.confirm_cancel(),
        KeyCode::Up => scroll(app, -1),
        KeyCode::Down => scroll(app, 1),
        KeyCode::PageUp => scroll(app, -10),
        KeyCode::PageDown => scroll(app, 10),
        KeyCode::Backspace if typed => {
            if let Some(c) = app.confirm.as_mut() {
                c.typed.pop();
            }
        }
        KeyCode::Char(ch) if typed && !key.modifiers.contains(KeyModifiers::CONTROL) => {
            if let Some(c) = app.confirm.as_mut() {
                c.typed.push(ch);
            }
        }
        KeyCode::Char('y') => accept(app),
        KeyCode::Char('n') => app.confirm_cancel(),
        _ => {}
    }
    true
}

/// A status snapshot (`U`) has no operations, so an expired one cannot be re-planned like an
/// operation: drop it and ask for a new `U`.
fn accept(app: &mut App) {
    let expired = app
        .confirm
        .as_ref()
        .is_some_and(|c| c.plan.request.is_empty() && c.plan.created_at.elapsed() > PLAN_TTL);
    if expired {
        app.confirm = None;
        if app.snapshots.action.take().is_some() {
            app.set_status(
                Level::Warn,
                "the dialog was open too long: press the key again",
            );
        } else {
            app.set_status(Level::Warn, "snapshot expired: press U again");
        }
    } else {
        app.confirm_accept();
    }
}

fn scroll(app: &mut App, by: i32) {
    if let Some(c) = app.confirm.as_mut() {
        c.scroll = c
            .scroll
            .saturating_add_signed(by.clamp(-100, 100) as i16)
            .min(c.max_scroll.get());
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    use runkit_core::Plan;

    use super::*;
    use crate::app::testutil::app;

    #[test]
    fn an_expired_status_plan_asks_for_u_again() {
        let Some(old) = Instant::now().checked_sub(PLAN_TTL + Duration::from_secs(1)) else {
            return; // monotonic clock too young to build a stale plan
        };
        let (mut app, rx) = app();
        let _ = rx.try_iter().count();
        app.confirm = Some(Confirm {
            plan: Plan {
                request: vec![],
                direct: vec![],
                script: None,
                warnings: vec![],
                needs_typed_confirm: None,
                generation: 1,
                created_at: old,
            },
            typed: String::new(),
            scroll: 0,
            opened: Instant::now(),
            max_scroll: Cell::new(0),
        });
        accept(&mut app);
        assert!(app.confirm.is_none());
        let status = app.status.as_ref().unwrap();
        assert_eq!(status.level, Level::Warn);
        assert_eq!(status.text, "snapshot expired: press U again");
        assert!(app.take_script_job().is_none() && rx.try_recv().is_err());
    }
}
