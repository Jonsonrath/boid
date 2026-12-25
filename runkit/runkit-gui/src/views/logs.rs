//! Logs of the selected service. Lines arrive from the engine (already display-safe).

use dioxus::prelude::*;
use runkit_core::{display_safe, empty_note};

use super::fmt::split_ts;
use super::{click, empty, waiting};
use crate::app::Dispatch;
use crate::state::GuiState;

/// Lines rendered at once. A page of older lines is never longer, see `runkit_core::LogPager`.
pub const RENDER_MAX: usize = 1000;

pub fn logs(s: &GuiState, d: &Dispatch) -> Element {
    if let Some(w) = waiting(s) {
        return w;
    }
    let Some(svc) = s.selected_service() else {
        return empty(
            "[ ]",
            "No service selected",
            "Pick one on the Services screen.",
        );
    };
    let name = display_safe(&svc.id.name).into_owned();
    let lines = &s.logs.lines;
    let shown = &lines[lines.len().saturating_sub(RENDER_MAX)..];
    let origin = s.logs.origin.as_ref();
    let heading = origin.and_then(|o| o.heading.as_deref());
    let note = origin.map_or_else(
        || empty_note(s.inspect.as_ref().map(|i| &i.log)),
        |o| &o.empty,
    );
    let following = s.logs.following;
    rsx! {
        div { class: "row-flex",
            span { class: "mono", "{name}" }
            div { class: "spacer" }
            button { class: "btn", onclick: click(d, |s| s.older_logs()), "Older " span { class: "kbd", aria_hidden: "true", "[" } }
            if let Some(p) = s.logs.pager.page() {
                button { class: "btn", onclick: click(d, |s| s.newer_logs()), "Newer " span { class: "kbd", aria_hidden: "true", "]" } }
                span { class: "dim", role: "status", "Older lines from {p.file}" }
            }
            button {
                class: "btn follow",
                aria_pressed: if following { "true" } else { "false" },
                onclick: click(d, move |s| s.set_follow(!following)),
                "Follow"
            }
            button { class: "btn", onclick: click(d, |s| s.refresh()), "Reload " span { class: "kbd", aria_hidden: "true", "r" } }
        }
        if let Some(h) = heading {
            p { class: "dim", "{h}" }
        }
        if shown.is_empty() {
            {empty("[ ]", "No log lines", note)}
        } else {
            div { id: "log", class: "log", role: "log", tabindex: "0", aria_label: "Log of {name}, times in UTC",
                for (i, line) in shown.iter().enumerate() {
                    {
                        let (ts, msg) = split_ts(line);
                        let ts = ts.unwrap_or_default();
                        rsx! {
                            div { key: "{i}", class: "log-line",
                                span { class: "log-ts", "{ts}" }
                                span { class: "log-msg", "{msg}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
