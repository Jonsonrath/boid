//! Keyboard map (docs/keys.md, GUI section). Pure: a key plus the state gives an action, so it is
//! testable without a window. Global keys are swallowed while a text input has focus or a modal
//! is open; the dialog buttons handle Enter natively.

use dioxus::prelude::Key;
use runkit_core::{Operation, Target};

use crate::state::{GuiState, Screen};
use crate::theme::{Accent, Mode, Scheme};

/// The parts of a keyboard event the map needs.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyIn {
    pub key: Key,
    pub ctrl: bool,
    /// Alt or Meta: never ours (window manager and browser shortcuts).
    pub other_mod: bool,
}

impl KeyIn {
    #[cfg(test)]
    pub fn plain(key: Key) -> KeyIn {
        KeyIn {
            key,
            ctrl: false,
            other_mod: false,
        }
    }

    #[cfg(test)]
    pub fn ch(c: char) -> KeyIn {
        KeyIn::plain(Key::Character(c.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Goto(Screen),
    FocusSearch,
    OlderLogs,
    NewerLogs,
    Move(i32),
    /// First (false) or last (true) visible row.
    Edge(bool),
    OpenDetails,
    Back,
    Refresh,
    Help,
    /// Tick or untick the selected service.
    Mark,
    /// Tick every listed service, or none.
    MarkAll,
    /// Next sort column.
    CycleSort,
    ReverseSort,
    /// Next (1) or previous (-1) filter.
    Filter(isize),
    Op(Operation),
    CloseModal,
    /// Esc inside a text input: leave it.
    Blur,
    Quit,
    /// Appearance screen: preview theme `i`.
    ThemePreview(usize),
    ThemeApply,
    ThemeRevert,
    ThemeReset,
    /// Appearance screen: preview light/dark mode (themes with `Scheme::Auto`).
    ModePreview(Mode),
    /// Appearance screen: preview an accent colour (themes with `accents`).
    AccentPreview(Accent),
}

/// Operation keys, the same letters as the TUI.
pub fn op_for_key(c: char) -> Option<Operation> {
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

/// The TUI key for an operation (shown in the privilege notice).
pub fn key_for_op(op: &Operation) -> Option<char> {
    Some(match op {
        Operation::Start => 'u',
        Operation::Stop => 'd',
        Operation::Restart => 'R',
        Operation::Reload => 'H',
        Operation::Once => 'O',
        Operation::Pause => 'p',
        Operation::Cont => 'c',
        Operation::Kill => 'K',
        Operation::Enable(_) => 'e',
        Operation::Disable(_) => 'D',
        Operation::SetAdminDown(_) => return None,
    })
}

/// The next (or previous) item of `all` after `cur`, wrapping.
fn cycle<T: Copy + PartialEq>(all: &[T], cur: T, forward: bool) -> T {
    let n = all.len();
    let i = all.iter().position(|x| *x == cur).unwrap_or(0);
    all[if forward {
        (i + 1) % n
    } else {
        (i + n - 1) % n
    }]
}

pub fn key_action(s: &GuiState, k: &KeyIn) -> Option<Action> {
    if k.other_mod {
        return None;
    }
    if k.ctrl {
        return matches!(&k.key, Key::Character(c) if c.eq_ignore_ascii_case("q"))
            .then_some(Action::Quit);
    }
    if s.modal_open() {
        return (k.key == Key::Escape).then_some(Action::CloseModal);
    }
    if s.typing {
        return (k.key == Key::Escape).then_some(Action::Blur);
    }
    if s.screen == Screen::Appearance {
        let n = crate::theme::THEMES.len();
        let at = |d: isize| {
            Some(Action::ThemePreview(
                s.theme_cursor.saturating_add_signed(d).min(n - 1),
            ))
        };
        match &k.key {
            Key::ArrowDown => return at(1),
            Key::ArrowUp => return at(-1),
            Key::Enter => return Some(Action::ThemeApply),
            Key::Escape if s.theme_preview.is_some() => return Some(Action::ThemeRevert),
            Key::Character(c) if c == "j" => return at(1),
            Key::Character(c) if c == "k" => return at(-1),
            // m / M cycle the appearance mode, a / A the accent (only where the theme has them)
            Key::Character(c) if matches!(c.as_str(), "m" | "M") => {
                let t = s.theme();
                return (t.scheme == Scheme::Auto)
                    .then(|| Action::ModePreview(cycle(&Mode::ALL, s.mode(), c == "m")));
            }
            Key::Character(c) if matches!(c.as_str(), "a" | "A") => {
                return s
                    .theme()
                    .accents
                    .then(|| Action::AccentPreview(cycle(&Accent::ALL, s.accent(), c == "a")));
            }
            _ => {}
        }
    }
    // The lists and output there scroll natively: keep the arrows and j/k for them.
    if matches!(s.screen, Screen::Xbps | Screen::Snapshots)
        && matches!(
            &k.key,
            Key::ArrowDown | Key::ArrowUp | Key::PageDown | Key::PageUp | Key::Home | Key::End
        )
    {
        return None;
    }
    let service = s.selected.is_some();
    let on_service_screen = matches!(s.screen, Screen::Services | Screen::Details);
    match &k.key {
        Key::ArrowDown => Some(Action::Move(1)),
        Key::ArrowUp => Some(Action::Move(-1)),
        Key::PageDown => Some(Action::Move(10)),
        Key::PageUp => Some(Action::Move(-10)),
        // as in the TUI; a focused text field or a dialog was handled above
        Key::ArrowRight if s.screen == Screen::Services => Some(Action::Filter(1)),
        Key::ArrowLeft if s.screen == Screen::Services => Some(Action::Filter(-1)),
        Key::Home => Some(Action::Edge(false)),
        Key::End => Some(Action::Edge(true)),
        Key::Enter if s.screen == Screen::Services && service => Some(Action::OpenDetails),
        Key::Escape => Some(Action::Back),
        Key::F1 => Some(Action::Help),
        Key::Character(c) => {
            let ch = c.chars().next().filter(|_| c.chars().count() == 1)?;
            match ch {
                'j' | 'k' | 'g' | 'G' if matches!(s.screen, Screen::Xbps | Screen::Snapshots) => {
                    None
                }
                '0'..='9' => Screen::from_digit(ch)
                    .filter(|sc| service || !sc.needs_service())
                    .map(Action::Goto),
                '/' => Some(Action::FocusSearch),
                '?' => Some(Action::Help),
                'r' => Some(Action::Refresh),
                '[' if s.screen == Screen::Logs => Some(Action::OlderLogs),
                ']' if s.screen == Screen::Logs => Some(Action::NewerLogs),
                'j' => Some(Action::Move(1)),
                'k' => Some(Action::Move(-1)),
                'g' => Some(Action::Edge(false)),
                'G' => Some(Action::Edge(true)),
                ' ' if s.screen == Screen::Services => Some(Action::Mark),
                '*' if s.screen == Screen::Services => Some(Action::MarkAll),
                's' if s.screen == Screen::Services => Some(Action::CycleSort),
                'S' if s.screen == Screen::Services => Some(Action::ReverseSort),
                'f' => Some(Action::Filter(1)),
                'F' => Some(Action::Filter(-1)),
                'i' if on_service_screen && service => Some(Action::OpenDetails),
                'l' if on_service_screen && service => Some(Action::Goto(Screen::Logs)),
                'C' if on_service_screen && service => Some(Action::Goto(Screen::Config)),
                _ if on_service_screen
                    && (service || (s.screen == Screen::Services && !s.marked.is_empty())) =>
                {
                    op_for_key(ch).map(Action::Op)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use runkit_core::{Event, Operation};

    use super::*;
    use crate::state::testutil::state;
    use crate::state::{Blocked, apply};

    fn act(s: &GuiState, c: char) -> Option<Action> {
        key_action(s, &KeyIn::ch(c))
    }

    #[test]
    fn digits_switch_screens_but_service_screens_need_a_selection() {
        let mut s = state();
        assert_eq!(act(&s, '1'), Some(Action::Goto(Screen::Dashboard)));
        assert_eq!(act(&s, '7'), Some(Action::Goto(Screen::Settings)));
        assert_eq!(act(&s, '8'), Some(Action::Goto(Screen::Appearance)));
        assert_eq!(act(&s, '9'), Some(Action::Goto(Screen::Xbps)));
        assert_eq!(act(&s, '0'), Some(Action::Goto(Screen::Snapshots)));
        s.screen = Screen::Xbps;
        assert_eq!(act(&s, 'j'), None, "lists scroll natively there");
        s.screen = Screen::Services;
        assert_eq!(act(&s, '3'), None);
        assert_eq!(act(&s, 'u'), None, "no service, no operation");
        s.move_selection(1);
        assert_eq!(act(&s, '3'), Some(Action::Goto(Screen::Details)));
        assert_eq!(act(&s, 'u'), Some(Action::Op(Operation::Start)));
        assert_eq!(
            act(&s, 'D'),
            Some(Action::Op(Operation::Disable(Target::Default)))
        );
        assert_eq!(act(&s, 'l'), Some(Action::Goto(Screen::Logs)));
    }

    #[test]
    fn operation_keys_only_act_on_services_and_details() {
        let mut s = state();
        s.move_selection(1);
        s.screen = Screen::Dashboard;
        assert_eq!(act(&s, 'd'), None);
        s.screen = Screen::Details;
        assert_eq!(act(&s, 'd'), Some(Action::Op(Operation::Stop)));
    }

    #[test]
    fn typing_swallows_everything_but_escape_and_quit() {
        let mut s = state();
        s.typing = true;
        for c in ['1', 'q', '?', 'j', 'd', '/'] {
            assert_eq!(act(&s, c), None, "{c}");
        }
        assert_eq!(
            key_action(&s, &KeyIn::plain(Key::Escape)),
            Some(Action::Blur)
        );
        let ctrl_q = KeyIn {
            ctrl: true,
            ..KeyIn::ch('q')
        };
        assert_eq!(key_action(&s, &ctrl_q), Some(Action::Quit));
    }

    #[test]
    fn a_modal_swallows_everything_but_escape() {
        let mut s = state();
        s.move_selection(1);
        for open in [0, 1, 2] {
            s.help = open == 0;
            s.blocked = (open == 1).then(|| Blocked {
                what: "x".into(),
                key: None,
            });
            if open == 2 {
                let a = crate::state::testutil::id(&s, "alpha");
                s.request_op(Operation::Stop);
                apply(
                    &mut s,
                    Event::Planned(Ok(crate::state::testutil::plan_for(&a, Operation::Stop))),
                );
                assert!(s.confirm.is_some());
            }
            for c in ['1', 'd', 'j', '/', '?'] {
                assert_eq!(act(&s, c), None, "modal {open}, key {c}");
            }
            assert_eq!(key_action(&s, &KeyIn::plain(Key::Enter)), None);
            assert_eq!(
                key_action(&s, &KeyIn::plain(Key::Escape)),
                Some(Action::CloseModal)
            );
        }
    }

    #[test]
    fn navigation_keys_and_foreign_modifiers() {
        let mut s = state();
        s.move_selection(1);
        assert_eq!(
            key_action(&s, &KeyIn::plain(Key::ArrowDown)),
            Some(Action::Move(1))
        );
        assert_eq!(
            key_action(&s, &KeyIn::plain(Key::Enter)),
            Some(Action::OpenDetails)
        );
        assert_eq!(
            key_action(&s, &KeyIn::plain(Key::Escape)),
            Some(Action::Back)
        );
        assert_eq!(act(&s, '/'), Some(Action::FocusSearch));
        assert_eq!(act(&s, 'r'), Some(Action::Refresh));
        assert_eq!(act(&s, '?'), Some(Action::Help));
        assert_eq!(act(&s, 'z'), None);
        let alt = KeyIn {
            other_mod: true,
            ..KeyIn::ch('d')
        };
        assert_eq!(key_action(&s, &alt), None);
        let ctrl_c = KeyIn {
            ctrl: true,
            ..KeyIn::ch('c')
        };
        assert_eq!(
            key_action(&s, &ctrl_c),
            None,
            "Ctrl-C is copy, not Continue"
        );
    }

    #[test]
    fn appearance_keys_drive_the_gallery() {
        let mut s = state();
        s.screen = Screen::Appearance;
        let key = |s: &GuiState, k: Key| key_action(s, &KeyIn::plain(k));
        assert_eq!(act(&s, 'j'), Some(Action::ThemePreview(1)));
        assert_eq!(act(&s, 'k'), Some(Action::ThemePreview(0)));
        assert_eq!(key(&s, Key::Enter), Some(Action::ThemeApply));
        assert_eq!(
            key(&s, Key::Escape),
            Some(Action::Back),
            "nothing to revert"
        );
        s.perform(Action::ThemePreview(1));
        assert_eq!(key(&s, Key::Escape), Some(Action::ThemeRevert));
        assert_eq!(key(&s, Key::ArrowDown), Some(Action::ThemePreview(2)));
        s.theme_cursor = crate::theme::THEMES.len() - 1;
        assert_eq!(act(&s, 'j'), Some(Action::ThemePreview(s.theme_cursor)));
    }

    #[test]
    fn mode_and_accent_keys_need_a_theme_that_offers_them() {
        let mut s = state();
        s.screen = Screen::Appearance;
        assert_eq!(
            (act(&s, 'm'), act(&s, 'a')),
            (None, None),
            "Runkit has neither"
        );
        let lumen = crate::theme::THEMES
            .iter()
            .position(|t| t.id == "lumen")
            .unwrap();
        s.perform(Action::ThemePreview(lumen));
        assert_eq!(act(&s, 'm'), Some(Action::ModePreview(Mode::Light)));
        assert_eq!(act(&s, 'M'), Some(Action::ModePreview(Mode::Dark)));
        assert_eq!(act(&s, 'a'), Some(Action::AccentPreview(Accent::Purple)));
        assert_eq!(act(&s, 'A'), Some(Action::AccentPreview(Accent::Graphite)));
        s.screen = Screen::Dashboard;
        assert_eq!(act(&s, 'm'), None, "only on Appearance");
    }

    #[test]
    fn operation_key_table_round_trips() {
        for c in "udRHOpcKeD".chars() {
            assert_eq!(key_for_op(&op_for_key(c).unwrap()), Some(c));
        }
        assert_eq!(key_for_op(&Operation::SetAdminDown(true)), None);
    }
    #[test]
    fn left_and_right_switch_the_filter_on_the_services_page_only() {
        let mut s = state();
        let arrow = |s: &GuiState, k| key_action(s, &KeyIn::plain(k));
        assert_eq!(arrow(&s, Key::ArrowRight), Some(Action::Filter(1)));
        assert_eq!(arrow(&s, Key::ArrowLeft), Some(Action::Filter(-1)));
        s.typing = true;
        assert_eq!(arrow(&s, Key::ArrowRight), None);
        s.typing = false;
        s.help = true;
        assert_eq!(arrow(&s, Key::ArrowRight), None);
        s.help = false;
        for screen in [
            Screen::Dashboard,
            Screen::Details,
            Screen::Appearance,
            Screen::Xbps,
        ] {
            s.screen = screen;
            assert_eq!(arrow(&s, Key::ArrowRight), None, "{screen:?}");
        }
    }

    #[test]
    fn sort_keys_work_on_the_services_page_only() {
        let mut s = state();
        assert_eq!(act(&s, 's'), Some(Action::CycleSort));
        assert_eq!(act(&s, 'S'), Some(Action::ReverseSort));
        s.screen = Screen::Dashboard;
        assert_eq!((act(&s, 's'), act(&s, 'S')), (None, None));
    }

    #[test]
    fn space_and_star_tick_on_the_services_page_only() {
        let mut s = state();
        assert_eq!(act(&s, ' '), Some(Action::Mark));
        assert_eq!(act(&s, '*'), Some(Action::MarkAll));
        assert_eq!(act(&s, 'd'), None, "nothing selected, nothing ticked");
        s.perform(Action::MarkAll);
        assert_eq!(act(&s, 'd'), Some(Action::Op(Operation::Stop)));
        s.screen = Screen::Dashboard;
        assert_eq!(
            (act(&s, ' '), act(&s, '*'), act(&s, 'd')),
            (None, None, None)
        );
    }
}
