//! Dashboard screen: counts, runit environment and a preview of the services with problems.

use ratatui::Frame;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use runkit_core::{Filter, Service, display_safe};

use super::{
    ACCENT, BAD, BOLD, DIM, OK, WARN, fit, problem_style, problem_text, run_badge, scope_label,
    wrap,
};
use crate::app::App;

fn count(app: &App, f: Filter) -> usize {
    app.services().iter().filter(|s| f.matches(s)).count()
}

fn stat(label: &str, n: usize, style: Style) -> Vec<Span<'static>> {
    vec![
        Span::styled(format!("{label} "), DIM),
        Span::styled(format!("{n:<5}"), style),
    ]
}

fn row(label: &str, mut value: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![Span::styled(format!("{label:<16}"), DIM)];
    spans.append(&mut value);
    Line::from(spans)
}

fn overview(app: &App) -> Vec<Line<'static>> {
    let total = app.services().iter().filter(|s| !s.infra).count();
    let problems = count(app, Filter::Problems);
    let mut counts = stat("total", total, BOLD);
    counts.extend(stat("system on", count(app, Filter::SystemEnabled), OK));
    counts.extend(stat("my own on", count(app, Filter::UserEnabled), OK));
    // the rest of the total: installed, or still running, but in neither group
    let rest = app
        .services()
        .iter()
        .filter(|s| !s.infra)
        .filter(|s| !Filter::SystemEnabled.matches(s) && !Filter::UserEnabled.matches(s))
        .count();
    counts.extend(stat("not on", rest, Style::new()));
    let mut state = stat("+ running", count(app, Filter::Running), OK);
    state.extend(stat("- stopped", count(app, Filter::Stopped), Style::new()));
    state.extend(stat(
        "! problems",
        problems,
        if problems > 0 { BAD } else { OK },
    ));
    let mut lines = vec![
        row("Services", counts),
        row(
            "",
            vec![Span::styled(
                "on = enabled; my own = from your service folder",
                DIM,
            )],
        ),
        row("State", state),
    ];

    let snap = app.snapshot();
    let runsvdir = match snap.and_then(|s| s.active_runlevel.as_deref()) {
        Some(rl) => vec![
            Span::styled(display_safe(rl).into_owned(), ACCENT),
            Span::styled("  (default runlevel: default)", DIM),
        ],
        None => vec![Span::styled("none: runit is not init here", WARN)],
    };
    lines.push(row("Active runsvdir", runsvdir));

    let user_mgr = match snap.map(|s| s.user_svdirs.as_slice()).unwrap_or(&[]) {
        [] => vec![Span::styled("none detected", DIM)],
        dirs => {
            let live = dirs.iter().any(|(_, l)| *l);
            let names: Vec<String> = dirs
                .iter()
                .map(|(d, l)| {
                    let state = if *l { "supervised" } else { "no runsvdir" };
                    format!("{} ({state})", display_safe(&d.display().to_string()))
                })
                .collect();
            vec![Span::styled(names.join(", "), if live { OK } else { WARN })]
        }
    };
    lines.push(row("User manager", user_mgr));

    let esc = match app.escalator() {
        Some(e) => Span::styled(
            format!(
                "{:?} at {}",
                e.kind,
                display_safe(&e.path.display().to_string())
            ),
            OK,
        ),
        None => Span::styled("none (privileged operations unavailable)", WARN),
    };
    lines.push(row("Escalator", vec![esc]));

    let hidden = Filter::Running.hidden_unknown(app.services());
    if hidden > 0 {
        lines.push(Line::styled(
            format!("? {hidden} services have unreadable state: not counted as running or stopped"),
            WARN,
        ));
    }
    lines
}

/// `name_w` cells for the name; the reason wraps under itself.
fn problem_lines(app: &App, s: &Service, name_w: usize, cols: usize) -> Vec<Line<'static>> {
    let why = s.problems.first().map_or_else(
        || "state unreadable or invalid".to_string(),
        |p| problem_text(app, *p),
    );
    let tone = s
        .problems
        .first()
        .map_or(super::BAD, |p| problem_style(app, *p));
    let (badge, style) = run_badge(&s.run);
    let head = 2 + name_w + 1 + 6 + 1 + 16 + 1;
    wrap(
        vec![
            Span::styled("! ", tone),
            Span::styled(fit(&display_safe(&s.id.name), name_w), BOLD),
            Span::raw(format!(" {:<6} ", scope_label(&s.id.scope))),
            Span::styled(format!("{badge:<16} "), style),
            Span::raw(why),
        ],
        head.min(cols.saturating_sub(20)),
        cols,
    )
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    if app.snapshot().is_none() {
        f.render_widget(
            Paragraph::new("Discovering services...").block(Block::bordered().title(" Dashboard ")),
            area,
        );
        return;
    }
    let cols = usize::from(area.width).saturating_sub(2);
    let lines: Vec<Line> = overview(app)
        .into_iter()
        .flat_map(|l| wrap(l.spans, 16, cols))
        .collect();
    let [top, bottom] = Layout::vertical([
        Constraint::Length(lines.len() as u16 + 2),
        Constraint::Min(3),
    ])
    .areas(area);
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" Dashboard ")),
        top,
    );

    let problems: Vec<&Service> = app
        .services()
        .iter()
        .filter(|s| Filter::Problems.matches(s))
        .collect();
    let name_w = problems
        .iter()
        .map(|s| super::width(&display_safe(&s.id.name)))
        .max()
        .unwrap_or(8)
        .clamp(8, 24)
        .min(cols.saturating_sub(2 + 1 + 6 + 1 + 16 + 1 + 20).max(8));
    let groups: Vec<Vec<Line>> = problems
        .iter()
        .map(|s| problem_lines(app, s, name_w, cols))
        .collect();
    let shown = bottom.height.saturating_sub(2) as usize;
    let total: usize = groups.iter().map(Vec::len).sum();
    let mut body: Vec<Line> = Vec::new();
    if groups.is_empty() {
        body.push(Line::styled("+ no problems detected", OK));
    } else if total <= shown {
        body.extend(groups.into_iter().flatten());
    } else {
        let mut left = problems.len();
        for g in groups {
            if body.len() + g.len() + 1 > shown {
                break;
            }
            body.extend(g);
            left -= 1;
        }
        body.push(Line::styled(
            format!("... and {left} more: see Diagnostics (6)"),
            DIM,
        ));
    }
    f.render_widget(
        Paragraph::new(body)
            .block(Block::bordered().title(format!(" Problems ({}) ", problems.len()))),
        bottom,
    );
}

pub fn handle_key(_app: &mut App, _key: KeyEvent) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use runkit_core::{Link, RunState};

    use super::*;
    use crate::app::testutil::{app, running, snapshot, svc};
    use runkit_core::Scope;

    fn number(line: &str, label: &str) -> usize {
        let rest = line
            .split_once(label)
            .unwrap_or_else(|| panic!("{label}: {line}"))
            .1;
        rest.split_whitespace().next().unwrap().parse().unwrap()
    }

    #[test]
    fn the_enabled_groups_and_the_rest_add_up_to_the_total() {
        let (mut app, _rx) = app();
        let link = || Link::Symlink {
            target: "/etc/sv/x".into(),
            dangling: false,
        };
        let off = |name| svc(name, RunState::Unsupervised, false);
        let mut pipewire = off("pipewire");
        pipewire.id.scope = Scope::User {
            svdir: "/home/u/service".into(),
        };
        pipewire.enabled.user = link();
        // installed, not enabled; disabled but still running; only in another runlevel or only
        // in the active one
        let docker = off("docker");
        let orphan = svc("orphan", running(9, 0), false);
        let mut rescue = off("rescue");
        rescue.enabled.other = vec!["single".into()];
        let mut tonight = off("tonight");
        tonight.enabled.active = link();
        let sshd = svc("sshd", RunState::Unsupervised, true);
        let mut rows = vec![sshd, pipewire, docker, orphan, rescue, tonight];
        let mut infra = svc("turnstile-ready", RunState::Unsupervised, false);
        infra.infra = true;
        rows.push(infra);
        let mut snap = snapshot();
        snap.services = rows;
        app.on_event(runkit_core::Event::Snapshot(snap.into()));
        let text: String = overview(&app)[0]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        let n = |l| number(&text, l);
        assert_eq!(
            (n("total"), n("system on"), n("my own on"), n("not on")),
            (6, 1, 1, 4)
        );
        assert_eq!(n("total"), n("system on") + n("my own on") + n("not on"));
    }
}
