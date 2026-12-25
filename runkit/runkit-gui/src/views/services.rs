//! The Services screen: filter chips, action bar and the service table.

use dioxus::prelude::*;
use runkit_core::{Filter, Operation, Service, Target, display_safe};

use super::fmt::{enabled_badge, problem_label, run_badge, run_detail, scope_label};
use super::{click, empty, waiting};
use crate::app::Dispatch;
use crate::keys::key_for_op;
use crate::state::{FILTERS, GuiState, Screen, SortKey, count, markable};

fn filter_label(f: Filter) -> &'static str {
    match f {
        Filter::All => "All Services",
        Filter::SystemEnabled => "System on",
        Filter::UserEnabled => "My own on",
        Filter::Available => "Available",
        Filter::Running => "Running",
        Filter::Stopped => "Stopped",
        Filter::Problems => "Problems",
    }
}

/// The operations offered as buttons, in the order of the TUI key table.
pub const OPS: [(&str, Operation); 10] = [
    ("Start", Operation::Start),
    ("Stop", Operation::Stop),
    ("Restart", Operation::Restart),
    ("Reload", Operation::Reload),
    ("Once", Operation::Once),
    ("Pause", Operation::Pause),
    ("Continue", Operation::Cont),
    ("Kill", Operation::Kill),
    ("Enable", Operation::Enable(Target::Default)),
    ("Disable", Operation::Disable(Target::Default)),
];

/// Action buttons for the selected service (Services and Details). Every button only plans; the
/// confirm dialog or the privilege notice follows.
pub fn op_bar(s: &GuiState, d: &Dispatch) -> Element {
    let many = s.screen == Screen::Services && !s.marked.is_empty();
    let (target, hint) = if many {
        let listed = s.marked_listed();
        (
            format!("{} ticked services", listed.len()),
            listed.iter().any(|x| x.needs_root),
        )
    } else {
        let Some(svc) = s.selected_service() else {
            return rsx! { p { class: "dim", "Select a service to act on it (click a row, or j and k)." } };
        };
        (display_safe(&svc.id.name).into_owned(), svc.needs_root)
    };
    rsx! {
        div { class: "row-flex", role: "group", aria_label: "Actions for {target}",
            // Clusters for the Lumen toolbar (CSS `display: contents` elsewhere); the DOM order is
            // the OPS order.
            for (cls , range) in [("op-group", 0..4), ("op-group", 4..7), ("op-group op-kill", 7..8), ("op-group", 8..10)] {
                div { key: "{range.start}", class: "{cls}",
                    for (label , op) in OPS[range].iter().cloned() {
                        {
                            let danger = matches!(op, Operation::Stop | Operation::Kill | Operation::Disable(_));
                            let key = key_for_op(&op).unwrap_or(' ');
                            rsx! {
                                button {
                                    key: "{label}",
                                    class: if danger { "btn btn-danger" } else { "btn" },
                                    title: "{label} ({key})",
                                    aria_describedby: if hint { "ops-hint" } else { "" },
                                    onclick: click(d, move |s| s.request_op(op.clone())),
                                    "{label} "
                                    span { class: "kbd", aria_hidden: "true", "{key}" }
                                }
                            }
                        }
                    }
                }
            }
        }
        if hint {
            p { id: "ops-hint", class: "faint",
                if s.helper_ok {
                    "This service needs administrator rights to control. You are asked for the password after confirming."
                } else {
                    "This service needs administrator rights to control. The GUI will say so and point to the terminal UI."
                }
            }
        }
    }
}

pub fn services(s: &GuiState, d: &Dispatch) -> Element {
    let Some(snap) = &s.snap else {
        return waiting(s).unwrap_or_else(|| rsx! {});
    };
    let rows = s.visible();
    let hidden = s.filter.hidden_unknown(&snap.services);
    // Lumen hides the Uptime column when no row has anything to show
    let no_uptime = rows.iter().all(|r| run_detail(&r.run).is_empty());
    let mut tickable = rows.iter().filter(|r| markable(r)).peekable();
    let all_ticked = tickable.peek().is_some() && tickable.all(|r| s.marked.contains(&r.id));
    rsx! {
        div { class: "chips", role: "group", aria_label: "Filter",
            for f in FILTERS {
                button {
                    key: "{filter_label(f)}",
                    class: "chip",
                    aria_pressed: if s.filter == f { "true" } else { "false" },
                    onclick: click(d, move |s| {
                        s.set_filter(f);
                        vec![]
                    }),
                    "{filter_label(f)}"
                    span { class: "chip-count", "{count(snap, f)}" }
                }
            }
        }
        if hidden > 0 {
            p { class: "faint", "{hidden} services with unknown state (no permission to read it) are not in this list." }
        }
        {ticked(s, d)}
        {op_bar(s, d)}
        if rows.is_empty() {
            {no_match(s, d)}
        } else {
            div {
                class: if no_uptime { "table svc-table no-uptime" } else { "table svc-table" },
                role: "grid", aria_label: "Services", aria_rowcount: "{rows.len()}",
                div { class: "table-head", role: "row",
                    span { class: "row-mark", role: "columnheader",
                        input {
                            r#type: "checkbox",
                            aria_label: "Tick all listed services",
                            title: "Tick all listed services (*)",
                            checked: all_ticked,
                            onclick: click(d, |s| {
                                s.mark_all();
                                vec![]
                            }),
                        }
                    }
                    for key in SortKey::ALL {
                        {sort_title(s, d, key)}
                    }
                    span { role: "columnheader", class: "col-desc", "Problems" }
                }
                for svc in rows.iter() {
                    {row(s, d, svc)}
                }
            }
        }
    }
}

/// How many services are ticked, and that actions go to them.
fn ticked(s: &GuiState, d: &Dispatch) -> Element {
    if s.marked.is_empty() {
        return rsx! {};
    }
    let listed = s.marked_listed().len();
    let hidden = s.marked.len() - listed;
    rsx! {
        div { class: "row-flex", role: "status",
            span {
                "{listed} ticked: the actions go to all of them."
                if hidden > 0 {
                    " {hidden} more ticked but not in this list are left alone."
                }
            }
            button {
                class: "btn btn-ghost",
                onclick: click(d, |s| {
                    s.marked.clear();
                    vec![]
                }),
                "Untick all"
            }
        }
    }
}

/// A column title: a click sorts by the column, a second click reverses the order.
fn sort_title(s: &GuiState, d: &Dispatch, key: SortKey) -> Element {
    let active = s.sort == key;
    let order = key.aria(s.sort_desc);
    rsx! {
        span {
            key: "{key.label()}",
            role: "columnheader",
            aria_sort: if active { order } else { "none" },
            button {
                class: "th-sort",
                title: "Sort by {key.label()} (s: next column, S: reverse)",
                onclick: click(d, move |s| {
                    s.sort_by(key);
                    vec![]
                }),
                "{key.label()}"
                if active {
                    span { aria_hidden: "true",
                        if order == "ascending" { " \u{25B2}" } else { " \u{25BC}" }
                    }
                }
            }
        }
    }
}

fn no_match(s: &GuiState, d: &Dispatch) -> Element {
    let filtered = s.filter != Filter::All || !s.search.is_empty();
    let hint = if s.search.is_empty() {
        "Nothing in this filter. Try All Services.".to_string()
    } else {
        format!("No services match \"{}\".", display_safe(&s.search))
    };
    rsx! {
        {empty("[ ]", "No services", &hint)}
        if filtered {
            div { class: "row-flex", style: "justify-content:center",
                button {
                    class: "btn",
                    onclick: click(d, |s| {
                        s.search.clear();
                        s.set_filter(Filter::All);
                        vec![]
                    }),
                    "Clear search and filter"
                }
            }
        }
    }
}

fn row(s: &GuiState, d: &Dispatch, svc: &Service) -> Element {
    let selected = s.selected.as_ref() == Some(&svc.id);
    let (rc, rt) = run_badge(&svc.run);
    let (ec, et) = enabled_badge(svc);
    let problems = svc
        .problems
        .iter()
        .map(|p| problem_label(*p))
        .collect::<Vec<_>>()
        .join(", ");
    let name = display_safe(&svc.id.name).into_owned();
    let (id1, id2, id3) = (svc.id.clone(), svc.id.clone(), svc.id.clone());
    let marked = s.marked.contains(&svc.id);
    let tickable = markable(svc);
    let why = if tickable {
        "Tick (Space)"
    } else {
        "Protected: acted on one at a time"
    };
    let scope = scope_label(&svc.id.scope);
    let d3 = d.clone();
    let key = format!("{}|{:?}", name, svc.id.scope);
    let detail = run_detail(&svc.run);
    rsx! {
        div {
            key: "{key}",
            class: if marked { "row is-marked" } else { "row" },
            role: "row",
            aria_selected: if selected { "true" } else { "false" },
            onclick: click(d, move |s| s.select(Some(id1.clone()))),
            ondoubleclick: click(d, move |s| {
                let mut out = s.select(Some(id2.clone()));
                out.extend(s.goto(Screen::Details));
                out
            }),
            span { class: "row-mark", role: "gridcell",
                span { class: "row-cursor", aria_hidden: "true", "\u{276F}" }
                input {
                    r#type: "checkbox",
                    aria_label: "Tick {name} ({scope})",
                    title: "{why}",
                    checked: marked,
                    disabled: !tickable,
                    onclick: move |e: MouseEvent| {
                        e.stop_propagation();
                        let id = id3.clone();
                        d3.run(move |s| {
                            s.toggle_mark(&id);
                            vec![]
                        });
                    },
                    ondoubleclick: move |e: MouseEvent| e.stop_propagation(),
                }
            }
            span { class: "row-name", role: "gridcell", title: "{name}", "{name}" }
            span { role: "gridcell", span { class: "badge badge-scope", "{scope_label(&svc.id.scope)}" } }
            span { role: "gridcell", span { class: "badge {ec}", "{et}" } }
            span { role: "gridcell", span { class: "badge {rc}", "{rt}" } }
            span { role: "gridcell", class: "dim", title: "{detail}", "{detail}" }
            span { role: "gridcell", class: "col-desc dim", title: "{problems}",
                if problems.is_empty() { "-" } else { "{problems}" }
            }
        }
    }
}
