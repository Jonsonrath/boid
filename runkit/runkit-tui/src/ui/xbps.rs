//! xbps-src screen: Overview, Packages, Generator and Builds tabs (state and keys in
//! `crate::xbps`). Everything read from the checkout, templates and logs is untrusted text and
//! goes through `display_safe` before it is drawn.

use std::path::Path;
use std::time::{Duration, SystemTime};

use ratatui::Frame;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Tabs, Wrap};
use runkit_core::display_safe;
use runkit_core::xbps_src::{BuildOutcome, BuildState, LogEntry, VOID_PACKAGES_URL};

use super::{ACCENT, BAD, BOLD, CURSOR, DIM, MARK, NO_MARK, OK, WARN, fmt_uptime, truncate, wrap};
use crate::app::App;
use crate::xbps::{Ask, FIELDS, LogView, Tab, XbpsState};

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    let used = app.xbps.key(key, app.confirm_guard);
    app.drain_xbps_notice();
    used
}

fn safe(p: &Path) -> String {
    display_safe(&p.to_string_lossy()).into_owned()
}

fn file_name(p: &Path) -> String {
    p.file_name().map_or(String::new(), |n| {
        display_safe(&n.to_string_lossy()).into_owned()
    })
}

fn row(label: &str, mut value: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![Span::styled(format!("{label:<11}"), DIM)];
    spans.append(&mut value);
    Line::from(spans)
}

fn ok_or_warn(ok: bool, good: String, bad: String) -> Span<'static> {
    if ok {
        Span::styled(format!("+ {good}"), OK)
    } else {
        Span::styled(format!("! {bad}"), WARN)
    }
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let x = &app.xbps;
    let [tabs, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    let titles: Vec<String> = Tab::ALL
        .iter()
        .map(|t| match t {
            Tab::Builds if x.running() => format!("{} (running)", t.title()),
            t => t.title().to_owned(),
        })
        .collect();
    let at = Tab::ALL.iter().position(|t| *t == x.tab).unwrap_or(0);
    f.render_widget(
        Tabs::new(titles)
            .select(at)
            .highlight_style(CURSOR.add_modifier(Modifier::BOLD))
            .divider(" "),
        tabs,
    );
    match x.tab {
        Tab::Overview => overview(f, body, app),
        Tab::Packages => packages(f, body, x),
        Tab::Generator => generator(f, body, x),
        Tab::Builds => builds(f, body, app),
    }
    if let Some(a) = &x.ask {
        dialog(f, area, a);
    }
}

// ---- overview --------------------------------------------------------------------------------

/// `(label, style)` of a finished or unfinished build log.
fn outcome(o: Option<&BuildOutcome>) -> (String, Style) {
    match o {
        Some(BuildOutcome::Completed) => ("+ ok".into(), OK),
        Some(BuildOutcome::Failed(c)) => (format!("x failed ({})", display_safe(c)), BAD),
        Some(BuildOutcome::Cancelled) => ("- cancelled".into(), WARN),
        None => ("? unfinished".into(), DIM),
    }
}

fn age(app: &App, e: &LogEntry) -> String {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(e.timestamp);
    let d = app.now().duration_since(at).unwrap_or_default();
    format!("{} ago", fmt_uptime(d))
}

fn tools_line(x: &XbpsState) -> Line<'static> {
    row(
        "Tools",
        vec![ok_or_warn(
            x.missing.is_empty(),
            "git, xbps-install, xbps-uhelper found".into(),
            format!("missing on PATH: {}", x.missing.join(", ")),
        )],
    )
}

fn overview(f: &mut Frame, area: Rect, app: &App) {
    let x = &app.xbps;
    let mut l: Vec<Line> = Vec::new();
    let path = safe(&x.path);
    let Some(st) = &x.status else {
        l.push(Line::styled("! No void-packages checkout found", BAD));
        l.push(row("Tried", vec![Span::raw(path.clone())]));
        if let Some(e) = &x.error {
            l.push(row("Reason", vec![Span::raw(display_safe(e).into_owned())]));
        }
        l.push(Line::raw(""));
        l.push(Line::styled("Options", BOLD));
        l.push(Line::from(vec![
            Span::styled("  p  ", ACCENT),
            Span::raw("set another path (this session). Or start runkit with --void-packages PATH, or set RUNKIT_VOID_PACKAGES."),
        ]));
        if x.cloning.is_some() {
            l.push(Line::styled("  cloning, please wait...", WARN));
        } else if !x.path.exists() {
            l.push(Line::from(vec![
                Span::styled("  c  ", ACCENT),
                Span::raw(format!(
                    "clone {VOID_PACKAGES_URL} into {path} (git clone --depth 1)"
                )),
            ]));
        }
        l.push(Line::raw(""));
        l.push(tools_line(x));
        return block(f, area, " Repository ", l, x.path_edit.as_ref());
    };
    l.push(row("Path", vec![Span::raw(path)]));
    let branch = st
        .branch
        .as_deref()
        .map_or("unknown".into(), |b| display_safe(b).into_owned());
    let dirty = match st.dirty {
        Some(true) => Span::styled("! dirty (uncommitted changes)", WARN),
        Some(false) => Span::styled("+ clean", OK),
        None => Span::raw(""),
    };
    l.push(row("Branch", vec![Span::raw(format!("{branch}  ")), dirty]));
    l.push(row(
        "Bootstrap",
        vec![match &st.masterdir {
            Some(m) => Span::styled(format!("+ bootstrapped ({})", safe(m)), OK),
            None => Span::styled("- not bootstrapped: press b to bootstrap", WARN),
        }],
    ));
    l.push(row("Templates", vec![Span::raw(st.templates.to_string())]));
    let bins = if st.binpkgs.is_empty() {
        "none yet".to_owned()
    } else {
        st.binpkgs
            .iter()
            .map(|p| safe(p))
            .collect::<Vec<_>>()
            .join(", ")
    };
    l.push(row("Binpkgs", vec![Span::raw(bins)]));
    l.push(tools_line(x));
    let failed = x
        .history
        .iter()
        .filter(|e| matches!(e.outcome, Some(BuildOutcome::Failed(_))))
        .count();
    l.push(Line::raw(""));
    l.push(Line::styled(
        format!("Recent builds ({failed} failed of {})", x.history.len()),
        BOLD,
    ));
    if x.history.is_empty() {
        l.push(Line::styled("  none yet", DIM));
    }
    for e in x.history.iter().take(8) {
        let (word, style) = outcome(e.outcome.as_ref());
        l.push(Line::from(vec![
            Span::styled(format!("  {word:<15}"), style),
            Span::raw(format!("{:<24}", display_safe(&e.pkg))),
            Span::styled(age(app, e), DIM),
        ]));
    }
    block(f, area, " Repository ", l, x.path_edit.as_ref());
}

/// Paragraph in a bordered block; a path box, when open, replaces the last line.
fn block(
    f: &mut Frame,
    area: Rect,
    title: &str,
    mut lines: Vec<Line<'static>>,
    edit: Option<&String>,
) {
    if let Some(e) = edit {
        lines.push(Line::raw(""));
        lines.push(Line::from(vec![
            Span::styled("Path: ", BOLD),
            Span::raw(format!("{}_", display_safe(e))),
            Span::styled("   Enter apply  Esc cancel", DIM),
        ]));
    }
    f.render_widget(
        Paragraph::new(lines)
            .block(Block::bordered().title(title.to_owned()))
            .wrap(Wrap { trim: false }),
        area,
    );
}

// ---- packages --------------------------------------------------------------------------------

fn packages(f: &mut Frame, area: Rect, x: &XbpsState) {
    let left_w = if area.width < 70 { 24 } else { 30 };
    let [left, right] =
        Layout::horizontal([Constraint::Length(left_w), Constraint::Min(0)]).areas(area);
    let vis = x.visible();
    let block = Block::bordered().title(format!(" Packages {}/{} ", vis.len(), x.pkgs.len()));
    let inner = block.inner(left);
    f.render_widget(block, left);
    let [filter, list] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    let q = display_safe(&x.filter);
    f.render_widget(
        Paragraph::new(if x.filtering {
            Line::from(vec![Span::styled("/", ACCENT), Span::raw(format!("{q}_"))])
        } else if x.filter.is_empty() {
            Line::styled("/ filter", DIM)
        } else {
            Line::from(vec![Span::styled("/", ACCENT), Span::raw(q.into_owned())])
        }),
        filter,
    );
    let rows = usize::from(list.height).max(1);
    let start = (x.cursor + 1).saturating_sub(rows);
    let lines: Vec<Line> = vis
        .iter()
        .enumerate()
        .skip(start)
        .take(rows)
        .map(|(i, p)| {
            let sel = i == x.cursor;
            let text = truncate(&display_safe(p), usize::from(list.width).saturating_sub(2));
            Line::styled(
                format!("{}{text}", if sel { MARK } else { NO_MARK }),
                if sel { CURSOR } else { Style::new() },
            )
        })
        .collect();
    if lines.is_empty() {
        let msg = if x.repo.is_none() {
            "no checkout"
        } else {
            "no match"
        };
        f.render_widget(Paragraph::new(Line::styled(msg, DIM)), list);
    } else {
        f.render_widget(Paragraph::new(lines), list);
    }
    detail(f, right, x);
}

fn detail(f: &mut Frame, area: Rect, x: &XbpsState) {
    let name = x.selected();
    let title = name
        .as_deref()
        .map_or(" Details ".into(), |n| format!(" {} ", display_safe(n)));
    let mut l: Vec<Line> = Vec::new();
    match (&x.info, &name) {
        (Some(Ok(i)), Some(n)) => {
            let s = |v: &str| {
                Span::raw(if v.is_empty() {
                    "-".into()
                } else {
                    display_safe(v).into_owned()
                })
            };
            l.push(row(
                "Version",
                vec![s(&format!("{}_{}", i.version, i.revision))],
            ));
            l.push(row("Summary", vec![s(&i.short_desc)]));
            l.push(row("Style", vec![s(&i.build_style)]));
            l.push(row("License", vec![s(&i.license)]));
            l.push(row("Depends", vec![s(&i.depends)]));
            l.push(row("Makedeps", vec![s(&i.makedepends)]));
            l.push(row("Hostmake", vec![s(&i.hostmakedepends)]));
            if x.repo.is_some() {
                l.push(row(
                    "Template",
                    vec![Span::raw(format!("srcpkgs/{}/template", display_safe(n)))],
                ));
            }
            let last = match x.last_build(n) {
                Some(e) => {
                    let (w, st) = outcome(e.outcome.as_ref());
                    Span::styled(w, st)
                }
                None => Span::styled("never built here", DIM),
            };
            l.push(row("Last build", vec![last]));
            if x.binpkgs.is_empty() {
                l.push(row("Binpkgs", vec![Span::styled("none", DIM)]));
            }
            for b in &x.binpkgs {
                l.push(row("Binpkg", vec![Span::raw(file_name(b))]));
            }
            l.push(Line::raw(""));
            l.push(Line::styled(
                "Templates are shell code: read before you build.",
                WARN,
            ));
            l.push(Line::styled("b build  E edit in $EDITOR  / filter", DIM));
        }
        (Some(Err(e)), _) => l.push(Line::styled(format!("! {}", display_safe(e)), BAD)),
        _ => l.push(Line::styled("No package selected.", DIM)),
    }
    f.render_widget(
        Paragraph::new(l)
            .block(Block::bordered().title(title))
            .wrap(Wrap { trim: false }),
        area,
    );
}

// ---- generator -------------------------------------------------------------------------------

fn generator(f: &mut Frame, area: Rect, x: &XbpsState) {
    let form = &x.form;
    let [fields, problems] = Layout::vertical([
        Constraint::Length(form.rows() as u16 + 3),
        Constraint::Min(0),
    ])
    .areas(area);
    let mut l: Vec<Line> = Vec::new();
    for (i, (key, _)) in FIELDS.iter().enumerate().take(form.rows()) {
        let sel = i == form.cursor;
        let val = if *key == "build_style" {
            format!("{}  (Enter cycles)", form.style_name())
        } else if sel && form.editing {
            format!("{}_", display_safe(&form.vals[i]))
        } else {
            display_safe(&form.vals[i]).into_owned()
        };
        let mut spans = vec![
            Span::styled(
                format!("{}{key:<16}", if sel { MARK } else { NO_MARK }),
                if sel { CURSOR } else { Style::new() },
            ),
            Span::raw(" "),
        ];
        spans.push(if val.is_empty() {
            Span::styled("(empty)", DIM)
        } else {
            Span::raw(val)
        });
        l.push(Line::from(spans));
    }
    l.push(Line::styled(
        if form.editing {
            "Enter/Esc done  Ctrl-U clear".to_owned()
        } else {
            format!(
                "e edit  a {} advanced  s save{}",
                if form.advanced { "hide" } else { "show" },
                if x.editor.is_some() {
                    " (then $EDITOR)"
                } else {
                    ""
                }
            )
        },
        DIM,
    ));
    f.render_widget(
        Paragraph::new(l).block(Block::bordered().title(" New template ")),
        fields,
    );
    let probs = form.spec().validate();
    let inner_w = usize::from(problems.width).saturating_sub(2);
    let rows = usize::from(problems.height).saturating_sub(2);
    let mut lines: Vec<Line> = if probs.is_empty() {
        vec![Line::styled("+ no problems: s saves it", OK)]
    } else {
        probs
            .iter()
            .flat_map(|p| {
                wrap(
                    vec![
                        Span::styled("x ", BAD),
                        Span::raw(display_safe(p).into_owned()),
                    ],
                    2,
                    inner_w,
                )
            })
            .collect()
    };
    if lines.len() > rows && rows > 0 {
        let more = lines.len() - (rows - 1);
        lines.truncate(rows - 1);
        lines.push(Line::styled(format!("... {more} more lines"), DIM));
    }
    f.render_widget(
        Paragraph::new(lines)
            .block(Block::bordered().title(format!(" Problems ({}) ", probs.len()))),
        problems,
    );
}

// ---- builds ----------------------------------------------------------------------------------

fn state_label(s: &BuildState) -> (String, Style) {
    match s {
        BuildState::Idle => ("- Idle".into(), DIM),
        BuildState::Preparing => ("> Preparing (fetch, extract, patch)".into(), ACCENT),
        BuildState::ResolvingDependencies => ("> Resolving dependencies".into(), ACCENT),
        BuildState::Building => ("> Building".into(), ACCENT),
        BuildState::Packaging => ("> Packaging".into(), ACCENT),
        BuildState::Completed => ("+ Completed".into(), OK),
        BuildState::Failed(why) => (format!("x Failed: {}", display_safe(why)), BAD),
        BuildState::Cancelled => ("- Cancelled".into(), WARN),
    }
}

fn builds(f: &mut Frame, area: Rect, app: &App) {
    let x = &app.xbps;
    let status_h = if x.build.as_ref().is_some_and(|b| b.finished.is_some()) {
        6 + u16::from(x.build.as_ref().is_some_and(|b| !b.binpkgs.is_empty()))
    } else {
        5
    };
    let [top, rest] =
        Layout::vertical([Constraint::Length(status_h), Constraint::Min(0)]).areas(area);
    let mut l: Vec<Line> = Vec::new();
    match &x.build {
        None => {
            l.push(Line::styled("No build yet in this session.", DIM));
            l.push(Line::styled(
                "b on a package (Packages tab) builds it; b on Overview bootstraps.",
                DIM,
            ));
        }
        Some(b) => {
            let (word, style) = state_label(&b.state);
            l.push(row(
                "Build",
                vec![
                    Span::styled(display_safe(&b.pkg).into_owned(), BOLD),
                    Span::raw("  "),
                    Span::styled(word, style),
                ],
            ));
            l.push(row("Elapsed", vec![Span::raw(fmt_uptime(b.elapsed))]));
            if let Some((status, d)) = b.finished {
                let code = status.map_or("killed by a signal".to_owned(), |c| format!("exit {c}"));
                l.push(row(
                    "Result",
                    vec![Span::raw(format!("{code}, took {}", fmt_uptime(d)))],
                ));
                if !b.binpkgs.is_empty() {
                    let n = b
                        .binpkgs
                        .iter()
                        .map(|p| {
                            p.file_name().map_or(String::new(), |n| {
                                display_safe(&n.to_string_lossy()).into_owned()
                            })
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    l.push(row("Binpkgs", vec![Span::raw(n)]));
                }
            } else {
                l.push(row(
                    "Result",
                    vec![Span::styled("running... x cancels", DIM)],
                ));
            }
            l.push(row("Log file", vec![Span::raw(safe(&b.log_path))]));
        }
    }
    f.render_widget(
        Paragraph::new(l)
            .block(Block::bordered().title(" Build "))
            .wrap(Wrap { trim: false }),
        top,
    );
    if x.show_history {
        let h = (x.history.len() as u16 + 2).clamp(3, 8);
        let [list, view] =
            Layout::vertical([Constraint::Length(h), Constraint::Min(0)]).areas(rest);
        history(f, list, app);
        match &x.hist_view {
            Some((name, v)) => log(f, view, &format!(" {name} "), v),
            None => f.render_widget(
                Paragraph::new(Line::styled("Enter opens the selected log.", DIM))
                    .block(Block::bordered().title(" Log ")),
                view,
            ),
        }
    } else if let Some(b) = &x.build {
        let t = if b.log.follow {
            " Log (following; h history) ".to_owned()
        } else {
            format!(" Log (scrolled up {}; End follows) ", b.log.scroll)
        };
        log(f, rest, &t, &b.log);
    } else {
        f.render_widget(
            Paragraph::new(Line::styled("h shows the build history.", DIM))
                .block(Block::bordered().title(" Log ")),
            rest,
        );
    }
}

fn history(f: &mut Frame, area: Rect, app: &App) {
    let x = &app.xbps;
    let rows = usize::from(area.height).saturating_sub(2).max(1);
    let start = (x.hist_cursor + 1).saturating_sub(rows);
    let mut l: Vec<Line> = x
        .history
        .iter()
        .enumerate()
        .skip(start)
        .take(rows)
        .map(|(i, e)| {
            let (word, style) = outcome(e.outcome.as_ref());
            let sel = i == x.hist_cursor;
            Line::from(vec![
                Span::styled(
                    format!(
                        "{}{:<24}",
                        if sel { MARK } else { NO_MARK },
                        truncate(&display_safe(&e.pkg), 22)
                    ),
                    if sel { CURSOR } else { Style::new() },
                ),
                Span::styled(format!(" {word:<15}"), style),
                Span::styled(age(app, e), DIM),
            ])
        })
        .collect();
    if l.is_empty() {
        l.push(Line::styled("No builds yet.", DIM));
    }
    f.render_widget(
        Paragraph::new(l).block(Block::bordered().title(" History (Enter opens, h back) ")),
        area,
    );
}

fn log(f: &mut Frame, area: Rect, title: &str, v: &LogView) {
    let block = Block::bordered().title(title.to_owned());
    let inner = block.inner(area);
    let w = usize::from(inner.width);
    let lines: Vec<Line> = v
        .window(usize::from(inner.height))
        .iter()
        .map(|s| Line::raw(truncate(s, w)))
        .collect();
    f.render_widget(Paragraph::new(lines).block(block), area);
}

// ---- confirmation ----------------------------------------------------------------------------

fn dialog(f: &mut Frame, area: Rect, a: &Ask) {
    let w = area.width.saturating_sub(4).clamp(10, 70);
    let inner_w = usize::from(w.saturating_sub(2)).max(1);
    let body = wrap(vec![Span::raw(a.text.clone())], 0, inner_w);
    let h = (body.len() as u16 + 3).min(area.height);
    let rect = Rect::new(
        area.x + area.width.saturating_sub(w) / 2,
        area.y + area.height.saturating_sub(h) / 2,
        w.min(area.width),
        h,
    );
    f.render_widget(Clear, rect);
    let mut lines = body;
    lines.push(Line::styled("Enter/y confirm   Esc/n cancel", ACCENT));
    f.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(" Confirm ").border_style(WARN)),
        rect,
    );
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};
    use runkit_core::xbps_src::BuildState;

    use super::*;
    use crate::app::Screen;
    use crate::app::testutil::app;
    use crate::xbps::BuildView;
    use crate::xbps::tests::{fixture, state};

    /// Draws the frame; the random tempdir is replaced by a name of the same length so the
    /// layout does not change.
    fn render(app: &App, w: u16, h: u16, root: &Path) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| crate::ui::draw(f, app)).unwrap();
        let r = root.to_string_lossy();
        let fixed = format!("{:X<1$}", "/tmp/.tmpFIXED", r.len());
        t.backend().to_string().replace(r.as_ref(), &fixed)
    }

    fn both(name: &str, app: &App, root: &Path) {
        insta::assert_snapshot!(format!("{name}_80x24"), render(app, 80, 24, root));
        insta::assert_snapshot!(format!("{name}_120x40"), render(app, 120, 40, root));
    }

    fn with_repo() -> (tempfile::TempDir, App) {
        let (root, repo) = fixture();
        fs::create_dir_all(repo.join("masterdir/usr")).unwrap();
        fs::create_dir_all(repo.join("hostdir/binpkgs")).unwrap();
        fs::write(repo.join("hostdir/binpkgs/foo-1.2.3_2.x86_64.xbps"), "").unwrap();
        let (mut app, _rx) = app();
        app.xbps = state(&repo, root.path());
        let logs = app.xbps.log_dir.clone();
        fs::create_dir_all(&logs).unwrap();
        fs::write(
            logs.join("foo-999000.log"),
            "x\n# result: completed duration=5\n",
        )
        .unwrap();
        fs::write(
            logs.join("bar-baz-998000.log"),
            "x\n# result: failed 1 duration=3\n",
        )
        .unwrap();
        app.xbps.refresh();
        app.xbps.missing = vec![];
        app.screen = Screen::Xbps;
        (root, app)
    }

    fn press(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.handle_key(KeyEvent::from(KeyCode::Char(c)));
        }
    }

    #[test]
    fn overview_without_a_repo_says_what_to_do() {
        let (mut app, _rx) = app();
        app.xbps.refresh();
        app.xbps.missing = vec!["xbps-install", "xbps-uhelper"];
        app.screen = Screen::Xbps;
        both("xbps_overview_no_repo", &app, Path::new("/nonexistent"));
        // `c` asks first; nothing is cloned until it is confirmed.
        press(&mut app, "c");
        assert!(app.xbps.ask.is_some() && app.xbps.cloning.is_none());
        insta::assert_snapshot!(
            "xbps_clone_confirm_80x24",
            render(&app, 80, 24, Path::new("/nonexistent"))
        );
    }

    #[test]
    fn overview_with_a_repo() {
        let (root, app) = with_repo();
        both("xbps_overview", &app, root.path());
    }

    #[test]
    fn packages_list_and_detail() {
        let (root, mut app) = with_repo();
        app.xbps.tab = Tab::Packages;
        app.xbps.cursor = 1;
        app.xbps.refresh();
        both("xbps_packages", &app, root.path());
        press(&mut app, "b");
        insta::assert_snapshot!(
            "xbps_build_confirm_80x24",
            render(&app, 80, 24, root.path())
        );
    }

    #[test]
    fn generator_shows_validation_problems() {
        let (root, mut app) = with_repo();
        app.xbps.tab = Tab::Generator;
        app.xbps.form.vals[1] = "1_0".into();
        both("xbps_generator", &app, root.path());
        app.xbps.form.advanced = true;
        insta::assert_snapshot!(
            "xbps_generator_advanced_80x24",
            render(&app, 80, 24, root.path())
        );
    }

    #[test]
    fn build_in_progress_and_finished() {
        let (root, mut app) = with_repo();
        app.xbps.tab = Tab::Builds;
        let mut b = BuildView {
            pkg: "foo".into(),
            state: BuildState::Building,
            elapsed: Duration::from_secs(62),
            log: LogView::new(
                (1..=30)
                    .map(|i| format!("=> foo-1.2.3_2: line {i}"))
                    .collect(),
            ),
            log_path: "/state/xbps-src/logs/foo-1000000.log".into(),
            finished: None,
            binpkgs: vec![],
        };
        app.xbps.build = Some(b.clone());
        both("xbps_build_running", &app, root.path());
        b.state = BuildState::Completed;
        b.finished = Some((Some(0), Duration::from_secs(70)));
        b.binpkgs = vec!["/x/foo-1.2.3_2.x86_64.xbps".into()];
        app.xbps.build = Some(b);
        app.xbps.show_history = true;
        insta::assert_snapshot!(
            "xbps_build_finished_history_80x24",
            render(&app, 80, 24, root.path())
        );
    }

    #[test]
    fn keys_reach_the_screen_and_typing_blocks_globals() {
        let (_root, mut app) = with_repo();
        app.screen = Screen::Services;
        press(&mut app, "8");
        assert_eq!(app.screen, Screen::Xbps);
        app.xbps.tab = Tab::Packages;
        press(&mut app, "/");
        press(&mut app, "q1");
        assert!(
            !app.quit && app.screen == Screen::Xbps,
            "typing owns every key"
        );
        assert_eq!(app.xbps.filter, "q1");
        app.handle_key(KeyEvent::from(KeyCode::Esc));
        press(&mut app, "q");
        assert!(app.quit);
    }
}
