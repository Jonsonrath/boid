//! Settings: exactly the config fields the GUI uses. Apply reconfigures the running engine, Save
//! also writes the config file (the TUI does the same).

use dioxus::prelude::*;

use super::{click, typing};
use crate::app::Dispatch;
use crate::state::GuiState;

pub(super) fn text_field(
    d: &Dispatch,
    id: &'static str,
    label: &str,
    help: &str,
    value: &str,
    set: impl Fn(&mut GuiState, String) + Clone + 'static,
) -> Element {
    let dd = d.clone();
    rsx! {
        div { class: "field",
            div {
                label { class: "field-label", r#for: "{id}", "{label}" }
                p { id: "{id}-help", class: "field-help", "{help}" }
            }
            input {
                id: "{id}",
                class: "input mono",
                r#type: "text",
                autocomplete: "off",
                spellcheck: "false",
                aria_describedby: "{id}-help",
                value: "{value}",
                onfocus: typing(d, true),
                onblur: typing(d, false),
                oninput: move |e: FormEvent| {
                    let (v, set) = (e.value(), set.clone());
                    dd.run(move |s| {
                        set(s, v);
                        vec![]
                    });
                },
            }
        }
    }
}

pub fn settings(s: &GuiState, d: &Dispatch) -> Element {
    let f = &s.settings;
    rsx! {
        section { class: "section", aria_labelledby: "set-title",
            h2 { id: "set-title", class: "section-title dup-title", "Settings" }
            {text_field(d, "set-poll", "poll_ms", "How often the service list is re-read, in milliseconds.", &f.poll, |s, v| s.settings.poll = v)}
            {text_field(d, "set-svdirs", "user_svdirs", "User service directories, separated by commas.", &f.user_svdirs, |s, v| s.settings.user_svdirs = v)}
            {text_field(d, "set-avail", "user_available", "Directories with user services that can be enabled, separated by commas.", &f.user_available, |s, v| s.settings.user_available = v)}
            div { class: "field",
                div {
                    span { class: "field-label", "escalate" }
                    p { class: "field-help", "The GUI authorises through polkit and its own helper, so this setting is not used here." }
                }
                span { class: "dim", "not used by the GUI" }
            }
        }
        if let Some(e) = &f.error {
            div { class: "diag diag-error", role: "alert",
                span { class: "diag-icon", aria_hidden: "true" }
                div {
                    span { class: "diag-label", "error" }
                    p { "{e}" }
                }
            }
        }
        if s.config_override {
            p { class: "faint", "Started with --config: Save is off, edit that file instead." }
        }
        div { class: "row-flex",
            button { class: "btn btn-primary", onclick: click(d, |s| s.settings_save()), "Save and apply" }
            button { class: "btn", onclick: click(d, |s| s.settings_apply()), "Apply only" }
        }
        p { class: "faint", "Save rewrites the config file; comments in it are not kept." }
    }
}
