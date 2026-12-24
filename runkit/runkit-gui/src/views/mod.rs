//! Rendering. Every view is a plain function of `&GuiState` (and the `Dispatch` for handlers), so
//! the SSR tests can render them from a hand-built state. State changes never happen here: the
//! handlers only call `GuiState` methods through `Dispatch::run`.

mod appearance;
mod config;
mod dashboard;
mod details;
mod diagnostics;
mod dialogs;
mod fmt;
mod logs;
mod services;
mod settings;
mod snapshots;
#[cfg(test)]
mod tests;
mod xbps;

use std::time::Duration;

use dioxus::prelude::*;
use runkit_core::Request;

use crate::app::{Dispatch, LEAVE_INPUT};
use crate::state::{GuiState, Level, Screen, Toast, counts};

/// A click handler that runs a state change and sends the requests it returns.
pub(crate) fn click(
    d: &Dispatch,
    f: impl Fn(&mut GuiState) -> Vec<Request> + 'static,
) -> impl FnMut(MouseEvent) + 'static {
    let d = d.clone();
    move |_| d.run(&f)
}

/// `typing` follows focus of a text input, so global keys are swallowed while it has focus.
pub(crate) fn typing(d: &Dispatch, on: bool) -> impl FnMut(FocusEvent) + 'static {
    let d = d.clone();
    move |_| {
        d.run(|s| {
            s.typing = on;
            vec![]
        })
    }
}

/// Glyph of a nav entry (decorative; the label is the name).
fn icon(s: Screen) -> &'static str {
    match s {
        Screen::Dashboard => "\u{25A6}",
        Screen::Services => "\u{2261}",
        Screen::Details => "i",
        Screen::Logs => "\u{25A4}",
        Screen::Config => "{}",
        Screen::Diagnostics => "!",
        Screen::Settings => "\u{2699}",
        Screen::Appearance => "\u{25D0}",
        Screen::Xbps => "\u{25A3}",
        Screen::Snapshots => "\u{25C9}",
    }
}

/// The whole window content inside the keyboard-handling root.
pub fn body(s: &GuiState, d: &Dispatch) -> Element {
    let screen = s.screen;
    rsx! {
        {sidebar(s, d)}
        main { class: "main",
            {topbar(s, d)}
            div { class: "content",
                if s.stopped {
                    div { class: "diag diag-error", role: "alert",
                        span { class: "diag-icon", aria_hidden: "true" }
                        div {
                            span { class: "diag-label", "error" }
                            p { "The engine stopped, so nothing updates any more. Close and reopen runkit-gui." }
                        }
                    }
                }
                div { key: "{screen:?}", class: "stack pulse-in",
                    {match screen {
                        Screen::Dashboard => dashboard::dashboard(s, d),
                        Screen::Services => services::services(s, d),
                        Screen::Details => details::details(s, d),
                        Screen::Logs => logs::logs(s, d),
                        Screen::Config => config::config(s, d),
                        Screen::Diagnostics => diagnostics::diagnostics(s),
                        Screen::Settings => settings::settings(s, d),
                        Screen::Appearance => appearance::appearance(s, d),
                        Screen::Xbps => xbps::xbps(s, d),
                        Screen::Snapshots => snapshots::snapshots(s, d),
                    }}
                }
            }
            {statusbar(s)}
        }
        {dialogs::dialogs(s, d)}
        div { class: "toast-stack", role: "status", aria_live: "polite",
            for t in s.toasts.iter() {
                ToastItem { key: "{t.id}", t: t.clone() }
            }
        }
    }
}

/// The nav group that starts at `sc` (screens keep their digits; groups are contiguous).
fn group_head(sc: Screen) -> Option<&'static str> {
    match sc {
        Screen::Dashboard => Some("Monitor"),
        Screen::Details => Some("Service"),
        Screen::Diagnostics => Some("System"),
        Screen::Xbps => Some("Packaging"),
        Screen::Snapshots => Some("Backup"),
        _ => None,
    }
}

/// The toolbar subtitle of the inset layout: the selected service, or what the screen is for.
fn subtitle(s: &GuiState) -> String {
    let svc = || {
        s.selected
            .as_ref()
            .map_or("no service selected".into(), |i| i.name.clone())
    };
    match s.screen {
        Screen::Dashboard => "Service health at a glance".into(),
        Screen::Services => "All runit services".into(),
        Screen::Details | Screen::Logs | Screen::Config => svc(),
        Screen::Diagnostics => "Checks and warnings".into(),
        Screen::Settings => "Runkit preferences".into(),
        Screen::Appearance => "Theme, light or dark, accent colour".into(),
        Screen::Xbps => "Build packages from a void-packages checkout".into(),
        Screen::Snapshots => "Btrfs snapshots of the system".into(),
    }
}

fn sidebar(s: &GuiState, d: &Dispatch) -> Element {
    let idx = Screen::ALL.iter().position(|x| *x == s.screen).unwrap_or(0);
    let mode = if s.root_mode { " (--root)" } else { "" };
    rsx! {
        nav { class: "sidebar", aria_label: "Primary",
            div { class: "brand",
                span { class: "brand-mark", aria_hidden: "true", "rk" }
                span { class: "brand-text", "Runkit" }
            }
            div { class: "nav",
                div { class: "nav-indicator", style: "--i: {idx}", aria_hidden: "true" }
                for sc in Screen::ALL {
                    // Group headers: shown by the inset layout only (CSS), the order is unchanged.
                    Fragment { key: "{sc.label()}",
                    if let Some(g) = group_head(sc) {
                        div { class: "nav-group", "{g}" }
                    }
                    button {
                        class: "nav-item",
                        aria_label: "{sc.label()}",
                        title: if sc.needs_service() && s.selected.is_none() { "Select a service first".to_string() } else { format!("{} ({})", sc.label(), sc.digit()) },
                        aria_current: if sc == s.screen { "page" } else { "false" },
                        aria_disabled: if sc.needs_service() && s.selected.is_none() { "true" } else { "false" },
                        onclick: click(d, move |s| s.goto(sc)),
                        span { class: "nav-icon", aria_hidden: "true", "{icon(sc)}" }
                        span { class: "nav-label", "{sc.label()}" }
                        span { class: "nav-key kbd", aria_hidden: "true", "{sc.digit()}" }
                    }
                    }
                }
            }
            div { class: "sidebar-foot",
                button {
                    class: "btn btn-ghost",
                    aria_label: "Help",
                    onclick: click(d, |s| {
                        s.help = true;
                        vec![]
                    }),
                    span { class: "kbd", "?" }
                    span { class: "nav-label", "Help" }
                }
                p { "v{env!(\"CARGO_PKG_VERSION\")}{mode}" }
            }
        }
    }
}

fn topbar(s: &GuiState, d: &Dispatch) -> Element {
    let dd = d.clone();
    rsx! {
        header { class: "topbar",
            div { class: "topbar-title",
                h1 { "{s.screen.label()}" }
                p { class: "topbar-sub", "{subtitle(s)}" }
            }
            div { class: "search",
                span { class: "search-prompt", aria_hidden: "true", "\u{276F}" }
                input {
                    id: "search",
                    r#type: "text",
                    aria_label: "Search services by name",
                    placeholder: "search services  ( / )",
                    autocomplete: "off",
                    spellcheck: "false",
                    value: "{s.search}",
                    onfocus: typing(d, true),
                    onblur: typing(d, false),
                    oninput: move |e: FormEvent| {
                        let v = e.value();
                        dd.run(move |s| {
                            s.set_search(v);
                            if s.screen == Screen::Services { vec![] } else { s.goto(Screen::Services) }
                        });
                    },
                    onkeydown: move |e: KeyboardEvent| {
                        // Enter keeps the search and returns to the keyboard map.
                        if e.key() == Key::Enter {
                            document::eval(LEAVE_INPUT);
                        }
                    },
                }
            }
            div { class: "spacer" }
            button { class: "btn", onclick: click(d, |s| s.refresh()),
                "Refresh "
                span { class: "kbd", aria_hidden: "true", "r" }
            }
        }
    }
}

fn statusbar(s: &GuiState) -> Element {
    let text = match &s.snap {
        None => "waiting for the first scan".to_string(),
        Some(snap) => {
            let c = counts(snap);
            let age = fmt::since(snap.taken_at);
            format!(
                "{} services, {} shown, updated {age} ago",
                c.total,
                s.visible().len()
            )
        }
    };
    rsx! { footer { class: "statusbar", span { "{text}" } } }
}

/// Shown instead of a screen's data until the first snapshot (skeleton), or when the engine died
/// before it.
pub(crate) fn waiting(s: &GuiState) -> Option<Element> {
    if s.snap.is_some() {
        return None;
    }
    Some(if !s.loading() {
        empty(
            "[ ]",
            "No data",
            "The engine stopped before the first scan.",
        )
    } else {
        rsx! {
            div { class: "skeletons", role: "status", aria_label: "Reading services",
                for i in 0..8 {
                    div { key: "{i}", class: "skeleton" }
                }
            }
        }
    })
}

pub(crate) fn empty(art: &str, title: &str, hint: &str) -> Element {
    rsx! {
        div { class: "empty",
            div { class: "empty-art", aria_hidden: "true", "{art}" }
            h2 { "{title}" }
            p { "{hint}" }
        }
    }
}

/// One toast. Info and warnings dismiss themselves after 4 s (paused while hovered or focused);
/// errors stay until closed.
#[component]
fn ToastItem(t: Toast) -> Element {
    let d = use_context::<Dispatch>();
    let mut paused = use_signal(|| false);
    let (id, level) = (t.id, t.level);
    {
        let d = d.clone();
        use_future(move || {
            let d = d.clone();
            async move {
                if level == Level::Error {
                    return;
                }
                loop {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    if !*paused.read() {
                        d.run(|s| {
                            s.dismiss_toast(id);
                            vec![]
                        });
                        return;
                    }
                }
            }
        });
    }
    let (class, word) = match level {
        Level::Info => ("toast toast-ok", "done"),
        Level::Warn => ("toast toast-warn", "warning"),
        Level::Error => ("toast toast-err", "error"),
    };
    rsx! {
        div {
            class: "{class}",
            role: if level == Level::Error { "alert" } else { "group" },
            aria_label: "{word}",
            onmouseenter: move |_| paused.set(true),
            onmouseleave: move |_| paused.set(false),
            onfocusin: move |_| paused.set(true),
            onfocusout: move |_| paused.set(false),
            span { class: "toast-icon", aria_hidden: "true" }
            span { class: "toast-text", "{t.text}" }
            button {
                class: "btn btn-ghost btn-icon",
                aria_label: "Dismiss",
                onclick: click(&d, move |s| {
                    s.dismiss_toast(id);
                    vec![]
                }),
                "\u{2715}"
            }
        }
    }
}
