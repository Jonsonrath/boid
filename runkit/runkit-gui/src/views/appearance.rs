//! Appearance: a gallery of the built-in themes. Clicking a tile previews it live (the whole app
//! re-themes); Apply saves it. Each tile is a miniature shell drawn with that theme's own tokens.

use dioxus::prelude::*;

use super::click;
use crate::app::Dispatch;
use crate::keys::Action;
use crate::state::GuiState;
use crate::theme::{self, Accent, Mode, Scheme, THEMES, Theme};

fn effects_words(t: &Theme) -> String {
    let e = t.effects;
    let on = [
        (e.pointer_glow, "Pointer glow"),
        (e.cursor_target, "Cursor target"),
        (e.ambient, "Ambient light"),
        (e.scanlines, "Scanlines"),
        (e.glide_highlight, "Gliding highlight"),
        (e.vibrancy, "Vibrancy"),
    ];
    let v: Vec<_> = on.iter().filter(|(b, _)| *b).map(|(_, w)| *w).collect();
    if v.is_empty() {
        "None".into()
    } else {
        v.join(", ")
    }
}

fn title(word: &str) -> String {
    let mut c = word.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn scheme_word(t: &Theme) -> &'static str {
    match t.scheme {
        Scheme::Dark => "Dark",
        Scheme::Light => "Light",
        Scheme::Auto => "Auto",
    }
}

/// A decorative miniature shell: navigation placed per layout, three fake rows, a status bar.
fn mini_one(t: &Theme, accent: Accent, scheme: &'static str) -> Element {
    rsx! {
        div {
            class: "mini",
            aria_hidden: "true",
            "data-theme": t.id,
            "data-layout": t.layout.as_attr(),
            "data-density": t.density.as_attr(),
            "data-scheme": scheme,
            style: theme::root_style(t, accent),
            div { class: "mini-nav",
                span { class: "mini-brand", "rk" }
                span { class: "mini-item is-on", "Services" }
                span { class: "mini-item", "Logs" }
                span { class: "mini-item", "Config" }
            }
            div { class: "mini-body",
                for (n , cls , sel) in [("sshd", "badge-running", false), ("nginx", "badge-down", true), ("cron", "badge-stopped", false)] {
                    div { key: "{n}", class: if sel { "mini-row is-sel" } else { "mini-row" },
                        span { "{n}" }
                        span { class: "badge {cls}", {cls.trim_start_matches("badge-")} }
                    }
                }
            }
            div { class: "mini-status", "3 services" }
        }
    }
}

/// `Scheme::Auto` themes show a diagonal split: light top-left, dark bottom-right.
fn mini(t: &Theme, accent: Accent) -> Element {
    if t.scheme != Scheme::Auto {
        return mini_one(t, accent, theme::scheme_attr(t, Mode::Auto));
    }
    rsx! {
        div { class: "mini-split",
            {mini_one(t, accent, "light")}
            div { class: "mini-dark", {mini_one(t, accent, "dark")} }
        }
    }
}

/// Light/dark mode and accent colour. Both preview live and persist on Apply, like the gallery;
/// each is disabled (with the reason) for themes that do not offer it.
/// Moves focus to the checked radio after the re-render (the selection moved with the arrow key).
const FOCUS_CHECKED: &str = "setTimeout(function(){var b=document.querySelector('.seg-btn[aria-checked=true],.swatch[aria-checked=true]');if(b)b.focus();},40)";

/// Arrow keys inside a radiogroup select the previous or next radio; they must not reach the
/// screen-wide Appearance keys (up and down would preview another theme).
fn radio_keys(e: &KeyboardEvent) -> Option<isize> {
    let step = match e.key() {
        Key::ArrowRight | Key::ArrowDown => 1,
        Key::ArrowLeft | Key::ArrowUp => -1,
        _ => return None,
    };
    e.stop_propagation();
    e.prevent_default();
    Some(step)
}

fn look(s: &GuiState, d: &Dispatch) -> Element {
    let (dm, da) = (d.clone(), d.clone());
    let t = s.theme();
    let auto = t.scheme == Scheme::Auto;
    let mode = s.mode();
    let cur_accent = s.accent();
    let idx = Mode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
    rsx! {
        section {
            class: "section",
            aria_labelledby: "look-title",
            // Enter on a focused button activates it, not the screen-wide Apply key.
            onkeydown: |e: KeyboardEvent| {
                if e.key() == Key::Enter {
                    e.stop_propagation();
                }
            },
            h2 { id: "look-title", class: "section-title", "Look" }
            div { class: "field",
                div {
                    div { class: "field-label", "Appearance" }
                    div { class: "field-help",
                        if auto {
                            "Auto follows the system light or dark setting. "
                            span { class: "kbd", "m" }
                            " cycles."
                        } else {
                            "Available for themes that follow light and dark (Lumen, Material 3 Expressive)."
                        }
                    }
                }
                div {
                    class: "seg",
                    role: "radiogroup",
                    aria_label: "Appearance mode",
                    style: "--i: {idx}",
                    onkeydown: move |e: KeyboardEvent| {
                        if let Some(step) = radio_keys(&e) {
                            let n = Mode::ALL.len() as isize;
                            let next = Mode::ALL[(idx as isize + step).rem_euclid(n) as usize];
                            dm.run(|s| s.perform(Action::ModePreview(next)));
                            document::eval(FOCUS_CHECKED);
                        }
                    },
                    div { class: "seg-thumb", aria_hidden: "true" }
                    for m in Mode::ALL {
                        button {
                            key: "{m.as_str()}",
                            class: "seg-btn",
                            role: "radio",
                            aria_checked: if auto && mode == m { "true" } else { "false" },
                            tabindex: if mode == m { "0" } else { "-1" },
                            disabled: !auto,
                            onclick: click(d, move |s| s.perform(Action::ModePreview(m))),
                            "{m.label()}"
                        }
                    }
                }
            }
            div { class: "field",
                div {
                    div { class: "field-label", "Accent colour" }
                    div { class: "field-help",
                        if t.accents {
                            "Used for selection, buttons and links. "
                            span { class: "kbd", "a" }
                            " cycles."
                        } else {
                            "Available for themes with accent colours (Lumen)."
                        }
                    }
                }
                div {
                    class: "swatches",
                    role: "radiogroup",
                    aria_label: "Accent colour",
                    onkeydown: move |e: KeyboardEvent| {
                        if let Some(step) = radio_keys(&e) {
                            let n = Accent::ALL.len() as isize;
                            let cur = Accent::ALL.iter().position(|x| *x == cur_accent).unwrap_or(0) as isize;
                            let next = Accent::ALL[(cur + step).rem_euclid(n) as usize];
                            da.run(|s| s.perform(Action::AccentPreview(next)));
                            document::eval(FOCUS_CHECKED);
                        }
                    },
                    for a in Accent::ALL {
                        button {
                            key: "{a.as_str()}",
                            class: "swatch",
                            role: "radio",
                            title: "{a.label()}",
                            aria_label: "{a.label()}",
                            aria_checked: if t.accents && s.accent() == a { "true" } else { "false" },
                            tabindex: if cur_accent == a { "0" } else { "-1" },
                            disabled: !t.accents,
                            style: "--sw: {a.swatch()}",
                            onclick: click(d, move |s| s.perform(Action::AccentPreview(a))),
                            span { aria_hidden: "true", "\u{2713}" }
                        }
                    }
                }
            }
        }
    }
}

pub fn appearance(s: &GuiState, d: &Dispatch) -> Element {
    let pending = s.appearance_pending();
    rsx! {
        {look(s, d)}
        section { class: "section", aria_labelledby: "app-title",
            h2 { id: "app-title", class: "section-title dup-title", "Appearance" }
            ul {
                class: "tiles",
                // Enter on a focused button activates it, not the screen-wide Apply key.
                onkeydown: |e: KeyboardEvent| {
                    if e.key() == Key::Enter {
                        e.stop_propagation();
                    }
                },
                for (i , t) in THEMES.iter().enumerate() {
                    li { key: "{t.id}",
                        button {
                            class: "tile",
                            aria_pressed: if s.theme_cursor == i { "true" } else { "false" },
                            aria_current: if s.theme_active == t.id { "true" } else { "false" },
                            onclick: click(d, move |s| s.perform(Action::ThemePreview(i))),
                            {mini(t, s.accent())}
                            span { class: "tile-head",
                                strong { "{t.name}" }
                                if s.theme_active == t.id {
                                    span { class: "tile-mark", "\u{2713} Active" }
                                }
                                if s.theme_preview == Some(t.id) {
                                    span { class: "tile-mark", "\u{25C6} Previewing" }
                                }
                            }
                            span { class: "dim tile-desc", "{t.description}" }
                            span { class: "chips",
                                span { class: "badge badge-scope", "Scheme: {scheme_word(t)}" }
                                span { class: "badge badge-scope", "Layout: {title(t.layout.as_attr())}" }
                                span { class: "badge badge-scope", "Motion: {title(t.motion.as_attr())}" }
                                span { class: "badge badge-scope", "Effects: {effects_words(t)}" }
                            }
                        }
                    }
                }
            }
        }
        div {
            id: "app-actions",
            class: "row-flex",
            // Enter on a focused button activates it, not the screen-wide Apply key.
            onkeydown: |e: KeyboardEvent| {
                if e.key() == Key::Enter {
                    e.stop_propagation();
                }
            },
            button {
                class: "btn btn-primary",
                disabled: !pending,
                onclick: click(d, |s| s.perform(Action::ThemeApply)),
                "Apply"
            }
            button { class: "btn", disabled: !pending, onclick: click(d, |s| s.perform(Action::ThemeRevert)), "Revert" }
            button {
                class: "btn",
                disabled: s.theme_active == theme::DEFAULT_ID
                    && s.mode_active == Mode::default()
                    && s.accent_active == Accent::default()
                    && !pending,
                onclick: click(d, |s| s.perform(Action::ThemeReset)),
                "Reset to default"
            }
        }
        p { class: "faint",
            span { class: "kbd", "j" }
            " "
            span { class: "kbd", "k" }
            " or arrows preview, "
            span { class: "kbd", "Enter" }
            " applies and saves, "
            span { class: "kbd", "Esc" }
            " reverts. Reset applies the default and saves it."
        }
    }
}
