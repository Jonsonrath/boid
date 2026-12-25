//! Diagnostics screen: environment checks and per-service problems, with explanations.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use runkit_core::{Filter, Problem, RunState, Unknown, display_safe};

use super::{BAD, BOLD, DIM, OK, WARN, problem_style, problem_text, scope_label, wrap};
use crate::app::{App, Level};

/// A check line; the symbol and word carry the status, colour only reinforces it.
fn check(ok: bool, warn_only: bool, text: String) -> Line<'static> {
    let (sym, style) = match (ok, warn_only) {
        (true, _) => ("+ OK    ", OK),
        (false, true) => ("! WARN  ", WARN),
        (false, false) => ("x FAIL  ", BAD),
    };
    Line::from(vec![Span::styled(sym, style), Span::raw(text)])
}

/// Width of the `+ OK    ` style prefix: continuation lines of a check hang under its text.
const CHECK_INDENT: usize = 8;

/// Wraps every line to `cols`: checks and messages hang under their text, indented lines keep
/// their indent.
fn wrap_all(lines: Vec<Line<'static>>, cols: usize) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .flat_map(|l| {
            let first = l.spans.first().map_or("", |s| s.content.as_ref());
            let indent = if first.len() == CHECK_INDENT && first.ends_with("  ") {
                CHECK_INDENT
            } else if first.starts_with("    ") {
                4
            } else if first == "! " {
                2
            } else {
                0
            };
            wrap(l.spans, indent, cols)
        })
        .collect()
}

fn names_of(app: &App, p: Problem) -> Vec<String> {
    app.services()
        .iter()
        .filter(|s| s.problems.contains(&p))
        .map(|s| display_safe(&s.id.name).into_owned())
        .collect()
}

fn list(v: &[String]) -> String {
    const MAX: usize = 5;
    let mut s = v.iter().take(MAX).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > MAX {
        s += &format!(" and {} more", v.len() - MAX);
    }
    s
}

/// All lines of the screen; the key handler uses the length to clamp the scroll.
fn lines(app: &App, cols: usize) -> Vec<Line<'static>> {
    let mut out = vec![Line::styled("Environment", BOLD)];
    let Some(snap) = app.snapshot() else {
        out.push(Line::styled("Waiting for the first snapshot...", DIM));
        return out;
    };
    let out = &mut out;
    let no_runit = app
        .services()
        .iter()
        .any(|s| s.run == RunState::Unknown(Unknown::NoRunit));
    out.push(if snap.active_runlevel.is_some() && !no_runit {
        check(true, true, "runit is the running init".into())
    } else {
        check(
            false,
            true,
            "runit is not the init here (chroot or container): status may be unavailable".into(),
        )
    });
    match snap.active_runlevel.as_deref() {
        Some("default") => out.push(check(true, true, "active runlevel is default".into())),
        Some(rl) => out.push(check(
            false,
            true,
            format!(
                "active runlevel is {}, not default: enabling targets the default runlevel and may only apply at next boot",
                display_safe(rl)
            ),
        )),
        None => {}
    }
    for (dir, live) in &snap.user_svdirs {
        let d = display_safe(&dir.display().to_string()).into_owned();
        out.push(check(
            *live,
            true,
            if *live {
                format!("user supervisor is running for {d}")
            } else {
                format!("no runsvdir supervises {d}: user services there will not run")
            },
        ));
    }
    if snap.user_svdirs.is_empty() {
        out.push(check(
            false,
            true,
            "no user service directory detected".into(),
        ));
    }
    out.push(match &snap.escalator {
        Some(e) => check(
            true,
            true,
            format!(
                "privilege escalator {:?} at {}",
                e.kind,
                display_safe(&e.path.display().to_string())
            ),
        ),
        None => check(
            false,
            true,
            "no sudo, doas or pkexec found (or fixture root): privileged operations are unavailable"
                .into(),
        ),
    });
    let denied = Filter::Running.hidden_unknown(app.services());
    out.push(check(
        denied == 0,
        true,
        if denied == 0 {
            "supervise state readable for every service".into()
        } else {
            format!(
                "{denied} services have unreadable supervise state (permission): not counted as running or stopped; control them through the escalator"
            )
        },
    ));

    out.push(Line::raw(""));
    out.push(Line::styled("Links and supervision", BOLD));
    let procs_hidden = app.snapshot().is_some_and(|s| s.procs_hidden);
    for (p, what) in [
        (Problem::DanglingLink, "broken or dangling links"),
        (
            Problem::NoSupervisor,
            "enabled services without a supervisor",
        ),
        (Problem::Orphaned, "orphaned supervisors"),
    ] {
        let v = names_of(app, p);
        // none found proves nothing when the processes cannot be seen
        if p == Problem::Orphaned && v.is_empty() && procs_hidden {
            continue;
        }
        out.push(check(
            v.is_empty(),
            false,
            if v.is_empty() {
                format!("no {what}")
            } else {
                format!("{} {what}: {}", v.len(), list(&v))
            },
        ));
    }

    let mut old: Vec<String> = app
        .outdated
        .iter()
        .map(|o| display_safe(&o.service).into_owned())
        .collect();
    old.dedup();
    if procs_hidden {
        out.push(check(
            false,
            true,
            "/proc hides other users' processes (hidepid): whether their services need a restart, or run although not enabled, is not known"
                .into(),
        ));
    }
    // an empty list proves nothing then
    out.extend((!procs_hidden || !old.is_empty()).then(|| check(
        old.is_empty(),
        true,
        if old.is_empty() {
            "no service runs a program that was replaced since it started".into()
        } else {
            format!(
                "{} services run a program that was replaced since they started, restart them: {}",
                old.len(),
                list(&old)
            )
        },
    )));

    out.push(Line::raw(""));
    let with_problems: Vec<_> = app
        .services()
        .iter()
        .filter(|s| Filter::Problems.matches(s))
        .collect();
    out.push(Line::styled(
        format!(
            "Problems ({}): heuristics, runit stores no exit codes",
            with_problems.len()
        ),
        BOLD,
    ));
    if with_problems.is_empty() {
        out.push(check(
            true,
            true,
            "no service has a detected problem".into(),
        ));
    }
    for s in with_problems {
        let tone = s.problems.first().map_or(BAD, |p| problem_style(app, *p));
        out.push(Line::from(vec![
            Span::styled("! ", tone),
            Span::styled(display_safe(&s.id.name).into_owned(), BOLD),
            Span::styled(format!(" ({})", scope_label(&s.id.scope)), DIM),
        ]));
        for p in &s.problems {
            out.push(Line::styled(
                format!("    {}", problem_text(app, *p)),
                problem_style(app, *p).remove_modifier(ratatui::style::Modifier::BOLD),
            ));
        }
        if s.problems.is_empty() {
            out.push(Line::raw(
                "    supervise state is invalid or unreadable (I/O error)",
            ));
        }
    }

    out.push(Line::raw(""));
    out.push(Line::styled("Recent messages", BOLD));
    if app.messages.is_empty() {
        out.push(Line::styled("none", DIM));
    }
    for m in app.messages.iter().rev().take(10) {
        let (sym, style) = match m.level {
            Level::Info => ("INFO  ", DIM),
            Level::Warn => ("WARN  ", WARN),
            Level::Error => ("ERROR ", BAD),
        };
        out.push(Line::from(vec![
            Span::styled(sym, style),
            Span::raw(display_safe(&m.text).into_owned()),
        ]));
    }
    wrap_all(std::mem::take(out), cols)
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let all = lines(app, usize::from(area.width).saturating_sub(2));
    let inner = area.height.saturating_sub(2) as usize;
    let max = all.len().saturating_sub(inner);
    let scroll = (app.diagnostics.scroll as usize).min(max);
    let title = if max > 0 {
        format!(
            " Diagnostics  (Up/Down to scroll, {}/{}) ",
            scroll + 1,
            max + 1
        )
    } else {
        " Diagnostics ".into()
    };
    f.render_widget(
        Paragraph::new(all)
            .scroll((scroll as u16, 0))
            .block(Block::bordered().title(title)),
        area,
    );
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    let (w, h) = app.view.get();
    let total = lines(app, usize::from(w).saturating_sub(2)).len();
    let max = total
        .saturating_sub(usize::from(h).saturating_sub(2))
        .min(u16::MAX as usize) as u16;
    let s = &mut app.diagnostics.scroll;
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => *s = s.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => *s = (*s + 1).min(max),
        KeyCode::PageUp => *s = s.saturating_sub(10),
        KeyCode::PageDown => *s = (*s + 10).min(max),
        KeyCode::Home | KeyCode::Char('g') => *s = 0,
        KeyCode::End | KeyCode::Char('G') => *s = max,
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyModifiers;

    use super::*;
    use crate::app::testutil::app;

    #[test]
    fn scroll_keys_clamp_and_unknown_keys_fall_through() {
        let (mut app, _rx) = app();
        let k = |c| KeyEvent::new(c, KeyModifiers::NONE);
        assert!(handle_key(&mut app, k(KeyCode::Up)));
        assert_eq!(app.diagnostics.scroll, 0);
        assert!(handle_key(&mut app, k(KeyCode::End)));
        let total = lines(&app, 78).len();
        assert_eq!(app.diagnostics.scroll as usize, total - 18);
        assert!(handle_key(&mut app, k(KeyCode::Home)));
        assert_eq!(app.diagnostics.scroll, 0);
        assert!(!handle_key(&mut app, k(KeyCode::Char(0x71 as char))));
    }

    #[test]
    fn reports_crash_loop_without_escapes() {
        let (app, _rx) = app();
        let text: String = lines(&app, 78)
            .iter()
            .map(|l| l.to_string() + "\n")
            .collect();
        assert!(text.contains("crashy"));
        assert!(text.contains("crash loop"));
        assert!(!text.contains(0x1b as char));
    }
}

#[cfg(test)]
mod hidden_tests {
    use super::*;
    use crate::app::testutil::app;

    #[test]
    fn hidden_processes_are_said_instead_of_no_restart_needed() {
        let (mut app, _rx) = app();
        let text = |app: &App| {
            let all: Vec<String> = lines(app, 200).iter().map(Line::to_string).collect();
            all.join("\n")
        };
        assert!(text(&app).contains("no service runs a program that was replaced"));
        assert!(text(&app).contains("no orphaned supervisors"));
        let mut snap = crate::app::testutil::snapshot();
        snap.procs_hidden = true;
        app.on_event(runkit_core::Event::Snapshot(std::sync::Arc::new(snap)));
        assert!(!text(&app).contains("no service runs a program that was replaced"));
        assert!(!text(&app).contains("no orphaned supervisors"));
        assert!(text(&app).contains("is not known"));
    }
}
