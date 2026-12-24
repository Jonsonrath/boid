//! Help screen and the documented global key map.
//!
//! Global keys (any screen unless a text box has focus):
//!
//! | key | action |
//! |-----|--------|
//! | `1`..`9` | Dashboard, Services, Details, Logs, Config, Diagnostics, Settings, xbps-src, Snapshots |
//! | `Tab` / `Shift-Tab` | next / previous screen |
//! | `?` / `F1` | this help (Esc returns) |
//! | `Esc` | back to Services (from Help: to the previous screen) |
//! | `r` | refresh now (the engine also polls every `poll_ms`) |
//! | `q`, `Ctrl-C` | quit |
//!
//! The Services keys are handled in `ui/list.rs`; the dialog keys in `ui/confirm.rs`.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph};

use super::{ACCENT, BOLD, wrap};
use crate::app::App;

const SECTIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "Everywhere",
        &[
            (
                "1-9, Tab",
                "switch screen: Dashboard, Services, Details, Logs, Config, Diagnostics, Settings, xbps-src, Snapshots",
            ),
            ("?  F1", "this help"),
            ("Esc", "back (to Services, or from Help to where you were)"),
            ("r", "refresh now; the list also refreshes by itself"),
            ("q  Ctrl-C", "quit"),
        ],
    ),
    (
        "Services list",
        &[
            (
                "Up/Down j/k",
                "move; PgUp/PgDn jump 10; Home/End or g/G first/last",
            ),
            (
                "Enter  i",
                "details of the row;  l logs;  C configuration files",
            ),
            (
                "/",
                "search by name (Enter keeps it, Esc clears it, Ctrl-U empties the box)",
            ),
            ("f  F", "next / previous filter (also Right / Left)"),
            (
                "On",
                "enabled: System on starts at boot, My own on is your service folder",
            ),
            ("s  S", "next sort column / reverse the order"),
            (
                "Space  *",
                "select the row / select all rows (protected services are excluded)",
            ),
            ("Esc", "clear the search, then the selection"),
            (
                "P",
                "show the service directory path (runkit never opens other programs)",
            ),
            (
                "U",
                "status snapshot as root for unreadable rows (asks first)",
            ),
        ],
    ),
    (
        "Operations (act on the selection, else the row)",
        &[
            ("u  d", "start (up) / stop (down)"),
            ("R  H", "restart / reload (HUP)"),
            ("O  p  c", "once / pause / continue"),
            ("K", "kill: stops first, the service stays down"),
            (
                "e  D",
                "enable / disable (default runlevel, or the user svdir)",
            ),
        ],
    ),
    (
        "Config and Settings screens",
        &[
            (
                "Up/Down",
                "Config: previous / next file (also Left/Right); j/k, PgUp/PgDn scroll; r re-reads",
            ),
            (
                "Enter",
                "Settings: edit the value, or cycle the escalator (auto, sudo, doas, pkexec)",
            ),
            (
                "Enter  Esc",
                "while editing: save and apply / cancel; Ctrl-U empties the box",
            ),
        ],
    ),
    (
        "xbps-src screen (8)",
        &[
            ("Left/Right", "tab: Overview, Packages, Generator, Builds"),
            (
                "Overview",
                "b bootstrap, c clone void-packages, p set the checkout path, r reload",
            ),
            (
                "Packages",
                "Up/Down move, / filter, b build, E open the template in $EDITOR",
            ),
            (
                "Generator",
                "Up/Down field, e edit (Enter/Esc done), Enter cycles build_style, a advanced, s save",
            ),
            (
                "Builds",
                "Up/Down/PgUp/PgDn scroll, End follow, x cancel, h history (Enter opens a log)",
            ),
            (
                "Note",
                "builds run as your user, one at a time, and are cancelled when runkit quits; templates are shell code",
            ),
        ],
    ),
    (
        "Snapshots screen (9; needs snapper; every action asks first)",
        &[
            ("r  c", "load the list / create a snapshot (Tab: important)"),
            (
                "Enter p  f",
                "what changed since the snapshot: packages / files",
            ),
            ("E  !", "change the description / mark important or not"),
            (
                "x  B",
                "delete / roll the system back to it (used from the next boot)",
            ),
        ],
    ),
    (
        "Confirmation dialog",
        &[
            ("Enter  y", "run exactly what is shown"),
            ("Esc  n", "cancel, nothing changes"),
            ("Up/Down", "scroll the script"),
            (
                "name + Enter",
                "protected services and risky snapshot actions: type the text shown",
            ),
        ],
    ),
    (
        "Symbols",
        &[
            (
                "+ - = ~ . ?",
                "running, stopped, paused, finishing, no supervisor, unknown",
            ),
            (
                "*  !",
                "row selected / problem heuristic fired (see Details)",
            ),
            (
                "Filters",
                "enabled and running are independent: a service can be either, both or neither",
            ),
        ],
    ),
];

/// Key column: two spaces and 14 cells; a wrapped description hangs under its own start.
const KEY_COLS: usize = 16;

fn lines(cols: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for (title, keys) in SECTIONS {
        out.push(Line::styled((*title).to_string(), BOLD));
        for (k, d) in *keys {
            out.extend(wrap(
                vec![
                    ratatui::text::Span::styled(format!("  {k:<14}"), ACCENT),
                    ratatui::text::Span::raw((*d).to_string()),
                ],
                KEY_COLS,
                cols,
            ));
        }
        out.push(Line::raw(""));
    }
    out
}

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered().title(" Help: keys ");
    let all = lines(usize::from(area.width).saturating_sub(2));
    let max = all
        .len()
        .saturating_sub(usize::from(area.height).saturating_sub(2));
    let p = Paragraph::new(all)
        .block(block)
        .scroll((app.help_scroll.min(max as u16), 0));
    f.render_widget(p, area);
}

/// Furthest the help can scroll at the size of the last frame.
fn scroll_max(app: &App) -> u16 {
    let (w, h) = app.view.get();
    let total = lines(usize::from(w).saturating_sub(2)).len();
    total
        .saturating_sub(usize::from(h).saturating_sub(2))
        .min(usize::from(u16::MAX)) as u16
}

pub fn handle_key(app: &mut App, key: KeyEvent) -> bool {
    let max = scroll_max(app);
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => app.help_scroll = app.help_scroll.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => app.help_scroll = (app.help_scroll + 1).min(max),
        KeyCode::PageUp => app.help_scroll = app.help_scroll.saturating_sub(10),
        KeyCode::PageDown => app.help_scroll = (app.help_scroll + 10).min(max),
        KeyCode::Home => app.help_scroll = 0,
        KeyCode::End => app.help_scroll = max,
        _ => return false,
    }
    true
}
