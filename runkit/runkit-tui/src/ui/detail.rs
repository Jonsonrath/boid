//! Details screen: everything known about the target service, without running any of its files.
//! The run script is only summarised from the text the engine already read (shebang, size).

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use runkit_core::{LogSource, Operation, RunState, Service, Target, display_safe};

use crate::app::{App, Screen, pid, since};
use crate::ui::{
    BOLD, DIM, WARN, enabled_badge, fmt_uptime, problem_style, problem_text, run_badge,
    scope_label, wrap,
};

const LABEL_WIDTH: usize = 14;

fn field(label: &str, value: impl Into<Span<'static>>) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!(" {label:<LABEL_WIDTH$}"), DIM),
        value.into(),
    ])
}

fn path_text(p: Option<&std::path::Path>) -> String {
    p.map_or("-".into(), |p| {
        display_safe(&p.to_string_lossy()).into_owned()
    })
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn logger_text(s: &Service, source: Option<&LogSource>) -> String {
    match source {
        Some(LogSource::None) => "none: no log dir, output goes to the console".into(),
        Some(LogSource::Dirs(d)) => format!(
            "svlogd -> {}",
            d.iter()
                .map(|p| path_text(Some(p)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Some(LogSource::Syslog { tag }) => format!(
            "syslog (logger{})",
            tag.as_ref()
                .map_or(String::new(), |t| format!(" -t {}", display_safe(t)))
        ),
        Some(LogSource::Dynamic(_)) => "log/run computes its target at runtime".into(),
        None if s.files.log => "log/ present (details loading)".into(),
        None => "none".into(),
    }
}

/// Shebang and size of the run script, from text the engine read; never executed.
fn run_meta(text: Option<&str>, s: &Service) -> String {
    let exec = if s.available {
        "executable"
    } else {
        "missing or not executable"
    };
    match text {
        Some(t) => {
            let shebang = t.lines().next().filter(|l| l.starts_with("#!"));
            format!(
                "{exec}, {} lines, {}",
                t.lines().count(),
                shebang.map_or("no shebang".into(), |l| format!(
                    "interpreter {}",
                    display_safe(l)
                ))
            )
        }
        None => exec.into(),
    }
}

fn live_source(s: &Service) -> &'static str {
    if s.from_proc {
        "live, from the process list (/proc)"
    } else {
        "live read"
    }
}

fn lines(app: &App, s: &Service) -> Vec<Line<'static>> {
    let inspect = app.inspect.as_ref().filter(|i| i.service.id == s.id);
    let (run, run_style) = run_badge(&s.run);
    let (en, en_style) = enabled_badge(s);
    let mut v = vec![
        field(
            "Service",
            Span::styled(display_safe(&s.id.name).into_owned(), BOLD),
        ),
        field("Scope", scope_label(&s.id.scope)),
        field(
            "Description",
            s.description
                .as_deref()
                .map_or("-".to_string(), |d| display_safe(d).into_owned()),
        ),
        field("Enabled", Span::styled(en, en_style)),
        field("State", Span::styled(run, run_style)),
        field("PID", pid(&s.run).map_or("-".into(), |p| p.to_string())),
        field(
            "Uptime",
            since(&s.run)
                .and_then(|t| app.now().duration_since(t).ok())
                .map_or("-".into(), fmt_uptime),
        ),
        field(
            "Status as of",
            s.status_as_of.map_or_else(
                || live_source(s).to_string(),
                |t| {
                    let ago = app.now().duration_since(t).unwrap_or_default();
                    format!("privileged snapshot, {} ago", fmt_uptime(ago))
                },
            ),
        ),
    ];
    if s.settling {
        v.push(field("", Span::styled("settling after an operation", WARN)));
    }
    for p in &s.problems {
        v.push(field(
            "Problem",
            Span::styled(
                format!("! {}", problem_text(app, *p)),
                problem_style(app, *p),
            ),
        ));
    }
    for u in &s.untrusted {
        v.push(field("Untrusted", Span::styled(path_text(Some(u)), WARN)));
    }
    if s.needs_root {
        v.push(field("Access", "controlling it needs privileges"));
    }
    v.extend([
        field("Directory", path_text(s.dir.as_deref())),
        field("Supervision", path_text(s.control_path.as_deref())),
        field(
            "run",
            run_meta(inspect.and_then(|i| i.run_text.as_deref()), s),
        ),
        field("check", yes_no(s.files.check)),
        field("finish", yes_no(s.files.finish)),
        field("Logger", logger_text(s, inspect.map(|i| &i.log))),
    ]);
    if let Some(l) = &s.log {
        let (t, st) = run_badge(l);
        let mut line = vec![Span::styled(t, st)];
        if let Some(p) = pid(l) {
            line.push(Span::raw(format!(", pid {p}")));
        }
        if let (RunState::Running { .. }, Some(t)) = (l, since(l))
            && let Ok(up) = app.now().duration_since(t)
        {
            line.push(Span::raw(format!(", up {}", fmt_uptime(up))));
        }
        line.insert(0, field("Logger state", "").spans.swap_remove(0));
        // otherwise "Status as of" above already says where the values come from
        if s.log_from_proc && !s.from_proc {
            line.push(Span::styled(" (process list)", DIM));
        }
        v.push(Line::from(line));
    }
    let conf: Vec<&str> = [(s.files.conf, "conf"), (s.files.control, "control/")]
        .into_iter()
        .filter_map(|(on, n)| on.then_some(n))
        .collect();
    v.push(field(
        "Config files",
        if conf.is_empty() {
            "none".into()
        } else {
            conf.join(", ")
        },
    ));
    if s.admin_down {
        v.push(field("down file", "present: does not start at boot"));
    }
    v
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered().title(" Details ");
    let Some(s) = app.target_service() else {
        f.render_widget(
            Paragraph::new(" No service selected. Press 2 and pick one.").block(block),
            area,
        );
        return;
    };
    let all = wrapped(app, s, usize::from(area.width).saturating_sub(2));
    let max = all
        .len()
        .saturating_sub(usize::from(area.height).saturating_sub(2));
    f.render_widget(
        Paragraph::new(all)
            .block(block)
            .scroll((app.details_scroll.min(max as u16), 0)),
        area,
    );
}

/// The fields wrapped to `cols`; a long value hangs under its own start.
fn wrapped(app: &App, s: &Service, cols: usize) -> Vec<Line<'static>> {
    lines(app, s)
        .into_iter()
        .flat_map(|l| wrap(l.spans, LABEL_WIDTH + 1, cols))
        .collect()
}

/// Scrolls by `by`, never past the last line of the last frame's size.
fn scroll(app: &mut App, by: i16) {
    let (w, h) = app.view.get();
    let max = app.target_service().map_or(0, |s| {
        wrapped(app, s, usize::from(w).saturating_sub(2))
            .len()
            .saturating_sub(usize::from(h).saturating_sub(2))
    });
    app.details_scroll = app
        .details_scroll
        .saturating_add_signed(by)
        .min(u16::try_from(max).unwrap_or(u16::MAX));
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    let c = match key.code {
        KeyCode::Down => {
            scroll(app, 1);
            return true;
        }
        KeyCode::Up => {
            scroll(app, -1);
            return true;
        }
        KeyCode::Char(c) => c,
        _ => return false,
    };
    let op = match c {
        'j' => {
            scroll(app, 1);
            return true;
        }
        'k' => {
            scroll(app, -1);
            return true;
        }
        'l' => return goto(app, Screen::Logs),
        'C' => return goto(app, Screen::Config),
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
        _ => return false,
    };
    app.request_op(op);
    true
}

fn goto(app: &mut App, s: Screen) -> bool {
    app.goto(s);
    true
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use runkit_core::{Event, Inspect, Problem, Request};

    use super::*;
    use crate::app::testutil::app;

    fn shot(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        format!("{}", t.backend())
    }

    fn open() -> (App, Receiver<Request>) {
        let (mut app, rx) = app();
        app.handle_key(KeyCode::Char('j').into());
        app.handle_key(KeyCode::Enter.into());
        (app, rx)
    }

    #[test]
    fn details_snapshots() {
        let (mut app, _rx) = open();
        let mut s = app.target_service().unwrap().clone();
        s.problems = vec![Problem::LogDown];
        s.files.finish = true;
        app.on_event(Event::Inspected(Inspect {
            service: s,
            run_text: Some("#!/bin/sh\nexec chronyd -n\n".into()),
            conf_text: None,
            log_run_text: None,
            raw_status: None,
            log: LogSource::None,
        }));
        insta::assert_snapshot!("details_80x24", shot(&app, 80, 24));
        insta::assert_snapshot!("details_120x40", shot(&app, 120, 40));
    }

    #[test]
    fn process_list_values_fill_state_pid_uptime_and_logger() {
        let (mut app, _rx) = open();
        let mut snap = app.snapshot().unwrap().clone();
        let id = app.target_service().unwrap().id.clone();
        let s = snap.services.iter_mut().find(|s| s.id == id).unwrap();
        let running = |pid| RunState::Running {
            pid,
            since: app.now() - std::time::Duration::from_secs(90),
            paused: false,
            want_up: false,
            got_term: false,
        };
        (s.run, s.log, s.from_proc) = (running(321), Some(running(322)), true);
        s.log_from_proc = true;
        app.on_event(Event::Snapshot(std::sync::Arc::new(snap)));
        let out = shot(&app, 120, 40);
        for want in [
            "+ running",
            "321",
            "from the process list",
            "pid 322, up 1m",
        ] {
            assert!(out.contains(want), "{want}: {out}");
        }
    }

    #[test]
    fn a_logger_from_the_process_list_says_so_beside_a_root_snapshot() {
        let (mut app, _rx) = open();
        let mut snap = app.snapshot().unwrap().clone();
        let id = app.target_service().unwrap().id.clone();
        let s = snap.services.iter_mut().find(|s| s.id == id).unwrap();
        s.log = Some(RunState::Unsupervised);
        (s.from_proc, s.log_from_proc) = (false, true);
        s.status_as_of = Some(app.now());
        app.on_event(Event::Snapshot(std::sync::Arc::new(snap)));
        let out = shot(&app, 120, 40);
        assert!(out.contains("privileged snapshot"), "{out}");
        assert!(out.contains("(process list)"), "{out}");
    }

    #[test]
    fn keys_switch_screens_and_request_ops() {
        let (mut app, rx) = open();
        assert_eq!(app.screen, Screen::Details);
        app.handle_key(KeyCode::Char('R').into());
        let reqs: Vec<_> = rx.try_iter().collect();
        assert!(matches!(reqs.last(), Some(Request::Plan(_))));
        app.handle_key(KeyCode::Char('l').into());
        assert_eq!(app.screen, Screen::Logs);
    }
}
