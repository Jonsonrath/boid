//! Details of the selected service: status, flags, problems and paths.

use dioxus::prelude::*;
use runkit_core::{RunState, Scope, display_safe};

use super::fmt::{enabled_badge, problem_label, run_badge, run_detail, unknown_text};
use super::services::op_bar;
use super::{empty, waiting};
use crate::app::Dispatch;
use crate::state::GuiState;

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

pub fn details(s: &GuiState, d: &Dispatch) -> Element {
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
    let (rc, rt) = run_badge(&svc.run);
    let (ec, et) = enabled_badge(svc);
    let scope = match &svc.id.scope {
        Scope::System => "system".to_string(),
        Scope::User { svdir } => format!("user, {}", display_safe(&svdir.display().to_string())),
    };
    let path = |p: &Option<std::path::PathBuf>| {
        p.as_ref().map_or("-".to_string(), |p| {
            display_safe(&p.display().to_string()).into_owned()
        })
    };
    let run_unknown = match &svc.run {
        RunState::Unknown(u) => Some(unknown_text(*u)),
        _ => None,
    };
    let logger = svc.log.as_ref().map(|l| (run_badge(l), run_detail(l)));
    let texts = s.inspect.as_ref().map(|i| {
        [
            ("run", i.run_text.clone()),
            ("conf", i.conf_text.clone()),
            ("log/run", i.log_run_text.clone()),
        ]
    });
    rsx! {
        div { class: "detail-head",
            h2 { class: "detail-title dup-title", "{name}" }
            span { class: "badge {rc}", "{rt}" }
            span { class: "badge {ec}", "{et}" }
            if svc.settling {
                span { class: "badge badge-down", "settling" }
            }
        }
        if let Some(desc) = &svc.description {
            p { class: "dim", "{display_safe(desc)}" }
        }
        {op_bar(s, d)}
        if let Some(t) = run_unknown {
            div { class: "diag diag-warn",
                span { class: "diag-icon", aria_hidden: "true" }
                div {
                    span { class: "diag-label", "state unknown" }
                    p { "{t}" }
                }
            }
        }
        section { class: "section", aria_labelledby: "st-title",
            h2 { id: "st-title", class: "section-title", "Status" }
            dl { class: "kv",
                dt { "Scope" }
                dd { "{scope}" }
                dt { "Run state" }
                dd { "{rt} {run_detail(&svc.run)}" }
                if svc.from_proc {
                    dt { "State read from" }
                    dd { "the process list (/proc), because supervise/ is readable by root only" }
                }
                if let Some(((lc, lt), detail)) = logger {
                    dt { "Logger" }
                    dd {
                        span { class: "badge {lc}", "{lt}" }
                        " {detail}"
                        if svc.log_from_proc && !svc.from_proc {
                            " (from the process list)"
                        }
                    }
                }
                dt { "Down file" }
                dd { if svc.admin_down { "yes: it is not started automatically" } else { "no" } }
                dt { "Protected" }
                dd { if svc.protected { "yes: actions ask you to type its name" } else { "no" } }
                dt { "Infrastructure" }
                dd { "{yes_no(svc.infra)}" }
                dt { "Needs root to control" }
                dd { "{yes_no(svc.needs_root)}" }
                if !svc.enabled.other.is_empty() {
                    dt { "Also in runlevels" }
                    dd { "{svc.enabled.other.iter().map(|r| display_safe(r).into_owned()).collect::<Vec<_>>().join(\", \")}" }
                }
            }
        }
        section { class: "section", aria_labelledby: "pt-title",
            h2 { id: "pt-title", class: "section-title", "Paths" }
            dl { class: "kv",
                dt { "Directory" }
                dd { "{path(&svc.dir)}" }
                dt { "Control path" }
                dd { "{path(&svc.control_path)}" }
            }
        }
        if !svc.problems.is_empty() || !svc.untrusted.is_empty() {
            section { class: "section", aria_labelledby: "pr-title",
                h2 { id: "pr-title", class: "section-title", "Problems" }
                div { class: "stack",
                    for p in svc.problems.iter() {
                        div { key: "{problem_label(*p)}", class: "diag diag-error",
                            span { class: "diag-icon", aria_hidden: "true" }
                            div {
                                span { class: "diag-label", "problem" }
                                p { "{problem_label(*p)}" }
                            }
                        }
                    }
                    if !svc.untrusted.is_empty() {
                        div { class: "diag diag-warn",
                            span { class: "diag-icon", aria_hidden: "true" }
                            div {
                                span { class: "diag-label", "untrusted files" }
                                ul {
                                    for u in svc.untrusted.iter() {
                                        li { class: "mono", "{display_safe(&u.display().to_string())}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(texts) = texts {
            for (title, text) in texts {
                if let Some(text) = text {
                    section { key: "{title}", class: "section", aria_label: "{title} script",
                        h2 { class: "section-title", "{title}" }
                        pre { class: "code", "{text}" }
                    }
                }
            }
        }
    }
}
