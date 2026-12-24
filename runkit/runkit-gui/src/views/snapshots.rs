//! Snapshots page: load, create, mark, compare packages, delete. Rolling back stays in the
//! terminal UI, where the number has to be typed.

use dioxus::prelude::*;
use runkit_core::display_safe;
use runkit_core::snapshots::{Action, Entry, PackageChange};

use super::{click, typing};
use crate::app::Dispatch;
use crate::state::GuiState;

const COLS: &str = "--cols: 18px 56px 170px 110px minmax(0, 1fr)";

pub fn snapshots(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.snaps;
    let missing = if x.support.is_none() {
        Some(
            "snapper is not set up for / here. Snapshots need a Btrfs system with snapper and a config named root.",
        )
    } else if !x.helper_ok {
        Some(
            "runkit-snapshot-helper or its polkit policy is not installed. The terminal UI (runkit) can manage snapshots without it.",
        )
    } else {
        None
    };
    if let Some(why) = missing {
        return super::empty("[ ]", "Snapshots are not available", why);
    }
    rsx! {
        if let Some(n) = x.booted {
            div { class: "diag diag-warn", role: "status",
                span { class: "diag-icon", aria_hidden: "true" }
                div {
                    span { class: "diag-label", "warning" }
                    p { "This system was started from snapshot {n}. Changes made now do not last; roll back to it in the terminal UI to keep it." }
                }
            }
        }
        {create(s, d)}
        div { class: "row-flex",
            button {
                class: "btn",
                onclick: click(d, |s| {
                    s.snap_run(Action::List);
                    vec![]
                }),
                if x.list.is_some() { "Load again" } else { "Load the list" }
            }
            span { class: "faint", "Only root can read snapshots, so each action asks for the administrator password." }
        }
        if let Some(list) = &x.list {
            if list.is_empty() {
                {super::empty("[ ]", "No snapshots yet", "Create the first one above.")}
            } else {
                div { class: "table", style: "{COLS}", role: "grid", aria_label: "Snapshots", aria_rowcount: "{list.len()}",
                    div { class: "table-head", role: "row",
                        span { aria_hidden: "true" }
                        span { role: "columnheader", "No." }
                        span { role: "columnheader", "Created" }
                        span { role: "columnheader", "Keep" }
                        span { role: "columnheader", "Description" }
                    }
                    for e in list.iter() {
                        {row(s, d, e)}
                    }
                }
                {actions(s, d)}
            }
        }
        if let Some((n, changes)) = &x.packages {
            {packages(*n, changes)}
        }
    }
}

fn create(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.snaps;
    let dd = d.clone();
    let problem = x.draft_action().err();
    let hint = problem.clone().filter(|_| !x.draft.is_empty());
    rsx! {
        div { class: "field-stack",
            label { class: "field-label", r#for: "snap-desc", "New snapshot" }
            div { class: "row-flex",
                input {
                    id: "snap-desc",
                    class: "input",
                    style: "flex: 1 1 240px",
                    r#type: "text",
                    autocomplete: "off",
                    placeholder: "what it is for, e.g. before the upgrade",
                    value: "{x.draft}",
                    aria_describedby: "snap-hint",
                    onfocus: typing(d, true),
                    onblur: typing(d, false),
                    oninput: move |e: FormEvent| {
                        let v = e.value();
                        dd.run(move |s| {
                            s.snaps.draft = v;
                            vec![]
                        });
                    },
                }
                button {
                    class: "chip",
                    aria_pressed: if x.important { "true" } else { "false" },
                    title: "snapper keeps important snapshots longer",
                    onclick: click(d, |s| {
                        s.snaps.important = !s.snaps.important;
                        vec![]
                    }),
                    "Important"
                }
                button {
                    class: "btn btn-primary",
                    disabled: problem.is_some(),
                    onclick: click(d, |s| {
                        if let Ok(a) = s.snaps.draft_action() {
                            s.snap_run(a);
                        }
                        vec![]
                    }),
                    "Create"
                }
            }
            p { id: "snap-hint", class: "faint", role: "status", {hint.unwrap_or_default()} }
        }
    }
}

fn row(s: &GuiState, d: &Dispatch, e: &Entry) -> Element {
    let n = e.number;
    let selected = s.snaps.selected == Some(n);
    let text = display_safe(&e.description);
    rsx! {
        button {
            key: "{n}",
            class: "row",
            role: "row",
            aria_selected: if selected { "true" } else { "false" },
            onclick: click(d, move |s| {
                s.snaps.selected = Some(n);
                vec![]
            }),
            span { class: "row-cursor", aria_hidden: "true", "\u{276F}" }
            span { role: "gridcell", class: "mono", "{n}" }
            span { role: "gridcell", class: "mono", "{e.date}" }
            span { role: "gridcell",
                if e.important {
                    span { class: "badge badge-enabled", "important" }
                } else if e.cleanup.is_empty() {
                    span { class: "faint", "until deleted" }
                }
            }
            span { role: "gridcell", title: "{text}", "{text}" }
        }
    }
}

fn actions(s: &GuiState, d: &Dispatch) -> Element {
    let Some(e) = s.snaps.current() else {
        return rsx! {
            p { class: "dim", "Select a snapshot to compare, mark or delete it." }
        };
    };
    let (compare, mark, delete) = (e.reference(), e.reference(), e.clone());
    let important = e.important;
    rsx! {
        div { class: "row-flex", role: "group", aria_label: "Actions for snapshot {e.number}",
            button {
                class: "btn",
                onclick: click(d, move |s| {
                    s.snap_run(Action::Packages(compare.clone()));
                    vec![]
                }),
                "What changed since?"
            }
            button {
                class: "btn",
                onclick: click(d, move |s| {
                    s.snap_run(Action::SetImportant { at: mark.clone(), important: !important });
                    vec![]
                }),
                if important { "Mark not important" } else { "Mark important" }
            }
            button {
                class: "btn btn-danger",
                disabled: important,
                onclick: click(d, move |s| {
                    s.snaps.confirm = Some(delete.clone());
                    vec![]
                }),
                "Delete"
            }
            if important {
                span { class: "faint", "Mark it not important before deleting it." }
            }
        }
        p { class: "faint", "To go back to a snapshot, use the terminal UI: runkit, Snapshots, key B." }
    }
}

fn packages(n: u32, changes: &[PackageChange]) -> Element {
    let line = |c: &PackageChange| match c {
        PackageChange::Added { name, version } => format!("+ {name} {version}"),
        PackageChange::Removed { name, version } => format!("- {name} {version}"),
        PackageChange::Changed { name, from, to } => format!("  {name} {from} -> {to}"),
    };
    let text: Vec<String> = changes
        .iter()
        .map(|c| display_safe(&line(c)).into_owned())
        .collect();
    rsx! {
        section { class: "section stack", aria_label: "Package changes",
            h2 { class: "section-title", "Packages changed since snapshot {n}: {changes.len()}" }
            if changes.is_empty() {
                p { class: "dim", "The same packages and versions as now." }
            } else {
                p { class: "faint", "+ installed since, - removed since, others updated" }
                pre { class: "code", tabindex: "0", "{text.join(\"\n\")}" }
            }
        }
    }
}
