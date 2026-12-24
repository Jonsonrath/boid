//! Dashboard: counts that open Services with the matching filter, plus system facts.

use dioxus::prelude::*;
use runkit_core::{Filter, display_safe};

use super::fmt::since;
use super::{click, waiting};
use crate::app::Dispatch;
use crate::state::{GuiState, Screen, counts};

pub fn dashboard(s: &GuiState, d: &Dispatch) -> Element {
    let Some(snap) = &s.snap else {
        return waiting(s).unwrap_or_else(|| rsx! {});
    };
    let c = counts(snap);
    let stats = [
        ("Services", Filter::All, c.total),
        ("Running", Filter::Running, c.running),
        ("Stopped", Filter::Stopped, c.stopped),
        ("Problems", Filter::Problems, c.problems),
        ("System on", Filter::SystemEnabled, c.system_enabled),
        ("My own on", Filter::UserEnabled, c.user_enabled),
    ];
    let runit = match &snap.active_runlevel {
        Some(r) => format!("runit is init, active runlevel {}", display_safe(r)),
        None => "runit is not the init here (chroot or container)".into(),
    };
    let privilege = if s.root_mode {
        "--root fixture: privileged actions are disabled"
    } else if s.helper_ok {
        "asked for each privileged action (runkit-helper, through polkit)"
    } else {
        "helper not installed: do privileged actions in the terminal UI (runkit)"
    };
    let age = since(snap.taken_at);
    rsx! {
        div { class: "row-flex",
            span { class: "dim", "Updated {age} ago" }
        }
        div { class: "grid-stats",
            for (label, f, n) in stats {
                button {
                    key: "{label}",
                    class: "stat",
                    onclick: click(d, move |s| {
                        s.set_filter(f);
                        s.goto(Screen::Services)
                    }),
                    span { class: "stat-n", "{n}" }
                    span { class: "stat-l", "{label}" }
                }
            }
            // no filter lists these, so it is not a button
            div { class: "stat",
                span { class: "stat-n", "{c.not_enabled}" }
                span { class: "stat-l", "Not on" }
            }
        }
        p { class: "faint", "On means enabled. System on: the computer starts it at boot. My own on: a service from your own service folder, run as you." }
        if c.hidden_unknown > 0 {
            p { class: "faint", "{c.hidden_unknown} services have an unknown state (no permission to read it); they are not counted as running or stopped." }
        }
        section { class: "section panel-bg", aria_labelledby: "sys-title",
            h2 { id: "sys-title", class: "section-title", "System" }
            dl { class: "kv",
                dt { "Init" }
                dd { "{runit}" }
                for (dir, live) in snap.user_svdirs.iter() {
                    {
                        let dir = display_safe(&dir.display().to_string()).into_owned();
                        let state = if *live { "supervised" } else { "no runsvdir supervises it" };
                        rsx! {
                            dt { key: "{dir}", "User services" }
                            dd { "{dir} ({state})" }
                        }
                    }
                }
                dt { "Privilege" }
                dd { "{privilege}" }
            }
        }
    }
}
