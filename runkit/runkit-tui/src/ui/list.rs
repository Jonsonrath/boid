//! The service list: filter tabs, query bar, table, and the keys that act on rows.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table, TableState, Tabs};
use runkit_core::{Filter, Operation, RunState, Service, Target, display_safe};

use super::{BAD, BOLD, CURSOR, DIM, MARK, WARN, fit, problem_style, truncate, width, wrap};
use crate::app::{App, FILTERS, Level, Screen, pid, since};

/// Full names need about 96 columns; narrower terminals get the short form.
const FULL_TABS_WIDTH: u16 = 100;
/// Narrowest useful description column, in cells.
const DESC_MIN: usize = 14;
/// Cells of the fixed columns: marker 2, scope 6, enabled 13, state 15, pid 7, uptime 7.
const FIXED: usize = 2 + 6 + 13 + 15 + 7 + 7;
/// The name column never takes more than this when a description competes for the room.
const NAME_MAX: usize = 28;
const NAME_FLOOR: usize = 16;

pub fn filter_name(f: Filter) -> &'static str {
    match f {
        Filter::All => "All Services",
        Filter::SystemEnabled => "System on",
        Filter::UserEnabled => "My own on",
        Filter::Available => "Available",
        Filter::Running => "Running",
        Filter::Stopped => "Stopped",
        Filter::Problems => "Failed/Problems",
    }
}

/// Distinct at 80 columns: the enabled filters keep the word that tells them apart.
fn short_name(f: Filter) -> &'static str {
    match f {
        Filter::All => "All",
        Filter::SystemEnabled => "System on",
        Filter::UserEnabled => "My own on",
        Filter::Problems => "Problems",
        other => filter_name(other),
    }
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let hidden = app.filter.hidden_unknown(app.services());
    let [tabs, query, table, note] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(u16::from(hidden > 0)),
    ])
    .areas(area);

    let wide = area.width >= FULL_TABS_WIDTH;
    // The active tab is bracketed so it stands out without colour.
    let titles: Vec<String> = FILTERS
        .iter()
        .map(|f| {
            let n = if wide {
                filter_name(*f)
            } else {
                short_name(*f)
            };
            if *f == app.filter {
                format!("[{n}]")
            } else {
                n.to_string()
            }
        })
        .collect();
    let at = FILTERS.iter().position(|f| *f == app.filter).unwrap_or(0);
    f.render_widget(
        Tabs::new(titles)
            .select(at)
            .highlight_style(CURSOR.patch(BOLD))
            .divider(""),
        tabs,
    );
    f.render_widget(Paragraph::new(query_line(app)), query);

    if app.snapshot().is_none() {
        f.render_widget(Paragraph::new(" Loading services..."), table);
    } else if app.visible.is_empty() {
        let msg = format!(
            " No services match filter \"{}\"{}. {}f/F change the filter.",
            filter_name(app.filter),
            if app.search.is_empty() {
                String::new()
            } else {
                format!(" and search \"{}\"", display_safe(&app.search))
            },
            if app.search.is_empty() {
                ""
            } else {
                "Esc clears the search; "
            },
        );
        let lines = wrap(vec![Span::styled(msg, DIM)], 2, usize::from(table.width));
        f.render_widget(Paragraph::new(lines), table);
    } else {
        render_table(f, table, app);
    }
    if hidden > 0 {
        let text = format!(
            " {hidden} services with unknown state are hidden (supervise/ is not readable)"
        );
        let text = truncate(&text, usize::from(note.width));
        f.render_widget(Paragraph::new(text).style(WARN), note);
    }
}

fn query_line(app: &App) -> Line<'static> {
    let search = if app.searching {
        Span::styled(format!("/{}_", display_safe(&app.search)), BOLD)
    } else if app.search.is_empty() {
        Span::styled("(press /)", DIM)
    } else {
        Span::raw(format!("\"{}\"", display_safe(&app.search)))
    };
    let arrow = if app.sort_desc { "desc" } else { "asc" };
    Line::from(vec![
        Span::raw(" search: "),
        search,
        Span::raw(format!("  sort: {} {arrow}", app.sort.label())),
        Span::raw(format!("  selected: {}", app.selected.len())),
        Span::styled(
            format!("  {}/{}", app.visible.len(), app.services().len()),
            DIM,
        ),
    ])
}

fn render_table(f: &mut Frame, area: Rect, app: &App) {
    let now = app.now();
    let total = usize::from(area.width);
    let longest = app
        .visible
        .iter()
        .map(|&i| width(&display_safe(&app.services()[i].id.name)))
        .max()
        .unwrap_or(0);
    // Highlight marker (2) and one cell between columns come off the top.
    let room = total.saturating_sub(2 + FIXED + 7);
    let name_wanted = longest.clamp(10, NAME_MAX);
    // A long name gives way to the description, down to `NAME_FLOOR` cells.
    let desc_fits = room >= name_wanted.min(NAME_FLOOR) + DESC_MIN;
    let (name_w, desc) = if desc_fits {
        let name_w = name_wanted.min(room - DESC_MIN);
        (name_w, Some(room - name_w))
    } else {
        (total.saturating_sub(2 + FIXED + 6).max(10), None)
    };
    let mut widths = vec![
        Constraint::Length(2),
        Constraint::Length(name_w as u16),
        Constraint::Length(6),
        Constraint::Length(13),
        Constraint::Length(15),
        Constraint::Length(7),
        Constraint::Length(7),
    ];
    let mut head = vec!["", "NAME", "SCOPE", "ENABLED", "STATE", "PID", "UPTIME"];
    if let Some(d) = desc {
        widths.push(Constraint::Length(d as u16));
        head.push("DESCRIPTION");
    }
    let rows: Vec<Row> = app
        .visible
        .iter()
        .map(|&i| row(&app.services()[i], app, now, name_w, desc))
        .collect();
    let table = Table::new(rows, widths)
        .header(Row::new(head).style(BOLD))
        .highlight_symbol(MARK)
        .highlight_spacing(HighlightSpacing::Always)
        .row_highlight_style(CURSOR);
    let mut state = TableState::default().with_selected(Some(app.cursor));
    f.render_stateful_widget(table, area, &mut state);
}

fn row<'a>(
    s: &Service,
    app: &App,
    now: std::time::SystemTime,
    name_w: usize,
    desc: Option<usize>,
) -> Row<'a> {
    let marker = format!(
        "{}{}",
        if app.selected.contains(&s.id) {
            '*'
        } else {
            ' '
        },
        if s.problems.is_empty() { ' ' } else { '!' }
    );
    let marker_style = if s.problems.iter().all(|p| problem_style(app, *p) == DIM) {
        DIM
    } else {
        BAD
    };
    let (en, en_style) = super::enabled_badge(s);
    let (st, st_style) = super::run_badge(&s.run);
    let uptime = match s.run {
        RunState::Running { .. } | RunState::Finishing { .. } => since(&s.run)
            .and_then(|t| now.duration_since(t).ok())
            .map(super::fmt_uptime),
        _ => None,
    };
    let dash = || "-".to_string();
    let mut cells = vec![
        Cell::from(marker).style(if s.problems.is_empty() {
            Style::new()
        } else {
            marker_style
        }),
        Cell::from(fit(&display_safe(&s.id.name), name_w)),
        Cell::from(super::scope_label(&s.id.scope)),
        Cell::from(en).style(en_style),
        Cell::from(st).style(st_style),
        Cell::from(pid(&s.run).map_or_else(dash, |p| p.to_string())),
        Cell::from(uptime.unwrap_or_else(dash)),
    ];
    if let Some(d) = desc {
        let text = s.description.as_deref().map(display_safe);
        cells.push(match text {
            Some(t) => Cell::from(truncate(&t, d)),
            None => Cell::from("-").style(DIM),
        });
    }
    Row::new(cells)
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    if app.searching {
        match key.code {
            KeyCode::Enter => app.searching = false,
            KeyCode::Esc => {
                app.searching = false;
                app.search.clear();
            }
            KeyCode::Backspace => {
                app.search.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                app.search.clear();
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                app.search.push(c);
            }
            _ => return true,
        }
        app.rebuild();
        return true;
    }
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => app.move_cursor(-1),
        KeyCode::Down | KeyCode::Char('j') => app.move_cursor(1),
        KeyCode::PageUp => app.move_cursor(-10),
        KeyCode::PageDown => app.move_cursor(10),
        KeyCode::Home | KeyCode::Char('g') => app.cursor = 0,
        KeyCode::End | KeyCode::Char('G') => app.cursor = app.visible.len().saturating_sub(1),
        KeyCode::Enter | KeyCode::Char('i') => app.goto(Screen::Details),
        KeyCode::Char('l') => app.goto(Screen::Logs),
        KeyCode::Char('C') => app.goto(Screen::Config),
        KeyCode::Char('/') => app.searching = true,
        KeyCode::Char('f') | KeyCode::Right => app.cycle_filter(true),
        KeyCode::Char('F') | KeyCode::Left => app.cycle_filter(false),
        KeyCode::Char('s') => app.cycle_sort(),
        KeyCode::Char('S') => {
            app.sort_desc = !app.sort_desc;
            app.rebuild();
        }
        KeyCode::Char(' ') => toggle_select(app),
        KeyCode::Char('*') => select_all(app),
        KeyCode::Esc if !app.search.is_empty() => {
            app.search.clear();
            app.rebuild();
        }
        KeyCode::Esc if !app.selected.is_empty() => app.selected.clear(),
        KeyCode::Char('P') => show_path(app),
        // Manual, one escalation: the privileged status snapshot.
        KeyCode::Char('U') => crate::privileged::request_status(app),
        KeyCode::Char(c) => match operation(c) {
            Some(op) => app.request_op(op),
            None => return false,
        },
        _ => return false,
    }
    true
}

/// Operation keys, mnemonic after `sv`: Up, Down, Restart, HUP (reload), Once, Pause, Continue,
/// Kill, Enable, Disable.
fn operation(c: char) -> Option<Operation> {
    Some(match c {
        'u' => Operation::Start,
        'd' => Operation::Stop,
        'R' => Operation::Restart,
        'H' => Operation::Reload,
        'O' => Operation::Once,
        'p' => Operation::Pause,
        'c' => Operation::Cont,
        'K' => Operation::Kill,
        'e' => Operation::Enable(Target::Default),
        'D' => Operation::Disable(Target::Default),
        _ => return None,
    })
}

/// Bulk selection excludes protected and infrastructure rows: the planner refuses them in bulk.
fn toggle_select(app: &mut App) {
    let Some(s) = app.cursor_service() else {
        app.set_status(Level::Warn, "no service selected");
        return;
    };
    let (id, safe) = (s.id.clone(), !s.protected && !s.infra);
    if !safe {
        app.set_status(
            Level::Warn,
            "protected and infrastructure services are acted on one at a time",
        );
    } else if !app.selected.remove(&id) {
        app.selected.insert(id);
    }
}

fn select_all(app: &mut App) {
    let all: Vec<_> = app
        .visible
        .iter()
        .map(|&i| &app.services()[i])
        .filter(|s| !s.protected && !s.infra)
        .map(|s| s.id.clone())
        .collect();
    if app.selected.len() == all.len() {
        app.selected.clear();
    } else {
        app.selected.extend(all);
    }
}

/// "Open service directory": runkit shows the path and never spawns a file manager or editor
/// (a spawned program would inherit the privileged session's environment and the terminal).
fn show_path(app: &mut App) {
    let msg = match app.cursor_service().and_then(|s| s.dir.as_ref()) {
        Some(p) => format!("service directory: {}", p.display()),
        None if app.cursor_service().is_none() => "no service selected".into(),
        None => "this service has no resolvable directory".into(),
    };
    app.set_status(Level::Info, &msg);
}
