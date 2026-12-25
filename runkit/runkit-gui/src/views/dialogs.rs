//! Modal dialogs: the confirm dialog, the privilege notice, the helper's progress and report, and
//! the key help. They are
//! rendered only while open; `app.rs` moves focus into them, traps Tab and restores focus.

use std::time::Instant;

use dioxus::prelude::*;
use runkit_core::snapshots::{Action, Entry};
use runkit_core::{
    Operation, PlanError, ServiceId, describe_step, display_safe, op_name, plan_error_text,
};

use super::click;
use crate::app::Dispatch;
use crate::state::{Blocked, Confirm, GuiState, Report, Running};
use crate::xbps::XConfirm;

pub fn dialogs(s: &GuiState, d: &Dispatch) -> Element {
    rsx! {
        if let Some(c) = &s.confirm {
            {confirm(d, c)}
        }
        if let Some(c) = &s.xbps.confirm {
            {xconfirm(d, c)}
        }
        if let Some(e) = &s.snaps.confirm {
            {delete_snapshot(d, e)}
        }
        if let Some(b) = &s.blocked {
            {notice(d, b, s.root_mode)}
        }
        if let Some(id) = &s.refused {
            {not_enabled(d, id)}
        }
        if let Some(r) = &s.running {
            {progress(r)}
        }
        if let Some(r) = &s.report {
            {report(d, r)}
        }
        if s.help {
            {help(d)}
        }
    }
}

fn confirm(d: &Dispatch, c: &Confirm) -> Element {
    let p = &c.plan;
    let title = p
        .request
        .iter()
        .map(|(id, op)| format!("{} {}", op_name(op), display_safe(&id.name)))
        .collect::<Vec<_>>()
        .join(", ");
    let destructive = p.request.iter().any(|(_, op)| {
        matches!(
            op,
            Operation::Stop | Operation::Kill | Operation::Disable(_)
        )
    });
    let steps: Vec<String> = p.direct.iter().map(|(_, st)| describe_step(st)).collect();
    let privileged = p.script.as_ref().map(|s| {
        let lines: Vec<String> = s
            .steps
            .iter()
            .enumerate()
            .map(|(i, d)| format!("{}. {d}", i + 1))
            .collect();
        lines.join("\n")
    });
    let direct = (!steps.is_empty()).then(|| steps.join("\n"));
    let name = p.needs_typed_confirm.as_deref().map(display_safe);
    let typed_ok = p.needs_typed_confirm.as_ref().is_none_or(|n| *n == c.typed);
    let (dt, dk) = (d.clone(), d.clone());
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: if destructive { "dialog is-destructive" } else { "dialog" },
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                aria_describedby: "dlg-desc",
                h2 { id: "dlg-title", class: "dialog-title", "Confirm: {title}" }
                div { id: "dlg-desc", class: "stack",
                    p { class: "dim", "Exactly this will run, nothing else:" }
                    if let Some(text) = direct {
                        pre { class: "code", "{text}" }
                    }
                    if let Some(text) = privileged {
                        p { class: "dim", "As administrator, after you authorise it:" }
                        pre { class: "code", "{text}" }
                    }
                    for w in p.warnings.iter() {
                        div { class: "diag diag-warn",
                            span { class: "diag-icon", aria_hidden: "true" }
                            div {
                                span { class: "diag-label", "warning" }
                                p { "{display_safe(w)}" }
                            }
                        }
                    }
                    if let Some(name) = name {
                        div { class: "field-stack",
                            label { class: "field-label", r#for: "dlg-typed",
                                "This service is protected. Type "
                                strong { class: "mono", "{name}" }
                                " to confirm."
                            }
                            input {
                                id: "dlg-typed",
                                class: "input mono",
                                r#type: "text",
                                autocomplete: "off",
                                spellcheck: "false",
                                value: "{c.typed}",
                                oninput: move |e: FormEvent| {
                                    let v = e.value();
                                    dt.run(move |s| {
                                        if let Some(c) = s.confirm.as_mut() {
                                            c.typed = v;
                                        }
                                        vec![]
                                    });
                                },
                                onkeydown: move |e: KeyboardEvent| {
                                    if e.key() == Key::Enter {
                                        dk.run(|s| s.accept(Instant::now()));
                                    }
                                },
                            }
                        }
                    }
                }
                div { class: "dialog-actions",
                    button {
                        class: "btn btn-ghost",
                        "data-autofocus": "true",
                        onclick: click(d, |s| {
                            s.cancel();
                            vec![]
                        }),
                        "Cancel"
                    }
                    button {
                        class: if destructive { "btn btn-danger is-solid" } else { "btn btn-primary" },
                        aria_disabled: if typed_ok { "false" } else { "true" },
                        onclick: click(d, |s| s.accept(Instant::now())),
                        "Confirm"
                    }
                }
            }
        }
    }
}

fn progress(r: &Running) -> Element {
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: "dialog",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                aria_describedby: "dlg-desc",
                h2 { id: "dlg-title", class: "dialog-title", "Running: {r.what}" }
                div { id: "dlg-desc", class: "stack", role: "status",
                    p { "Waiting for authorisation and for the steps to finish. Answer the administrator dialog if one is open." }
                    p { class: "dim", "This cannot be cancelled from here; dismissing the administrator dialog stops it before anything runs." }
                }
            }
        }
    }
}

fn report(d: &Dispatch, r: &Report) -> Element {
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: "dialog",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                aria_describedby: "dlg-desc",
                h2 { id: "dlg-title", class: "dialog-title", "{r.title}" }
                div { id: "dlg-desc", class: "stack",
                    p { "{r.summary}" }
                    pre { class: "code", "{r.lines.join(\"\\n\")}" }
                }
                div { class: "dialog-actions",
                    button {
                        class: "btn btn-primary",
                        "data-autofocus": "true",
                        onclick: click(d, |s| {
                            s.close_modal();
                            vec![]
                        }),
                        "Close"
                    }
                }
            }
        }
    }
}

/// Title, text and Confirm label of an xbps-src dialog.
pub fn xconfirm_text(c: &XConfirm) -> (&'static str, String, &'static str) {
    match c {
        XConfirm::Clone => (
            "Clone void-packages",
            format!("Runs git clone --depth 1 {} into the repository path. It downloads a few hundred megabytes and never touches a folder that is not empty.", runkit_core::xbps_src::VOID_PACKAGES_URL),
            "Clone",
        ),
        XConfirm::Bootstrap => (
            "Bootstrap xbps-src",
            "Runs ./xbps-src binary-bootstrap as your user. It downloads and installs the build chroot (about a gigabyte) and can take several minutes.".into(),
            "Bootstrap",
        ),
        XConfirm::CancelBuild => (
            "Cancel the build",
            "Stops xbps-src and everything it started. A partial build may leave files in the build directory.".into(),
            "Cancel build",
        ),
        XConfirm::Overwrite(n) => (
            "Replace the template",
            format!("srcpkgs/{} already has a template. Saving replaces it with the text in the editor; the old one is lost unless git tracks it.", display_safe(n)),
            "Replace",
        ),
    }
}

fn xconfirm(d: &Dispatch, c: &XConfirm) -> Element {
    let (title, text, ok) = xconfirm_text(c);
    let destructive = matches!(c, XConfirm::CancelBuild | XConfirm::Overwrite(_));
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: if destructive { "dialog is-destructive" } else { "dialog" },
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                aria_describedby: "dlg-desc",
                h2 { id: "dlg-title", class: "dialog-title", "{title}" }
                p { id: "dlg-desc", "{text}" }
                div { class: "dialog-actions",
                    button {
                        class: "btn btn-ghost",
                        "data-autofocus": "true",
                        onclick: click(d, |s| {
                            s.xbps_dismiss();
                            vec![]
                        }),
                        "Back"
                    }
                    button {
                        class: if destructive { "btn btn-danger is-solid" } else { "btn btn-primary" },
                        onclick: click(d, |s| {
                            s.xbps_accept();
                            vec![]
                        }),
                        "{ok}"
                    }
                }
            }
        }
    }
}

/// Title and paragraphs of the privilege notice. No tool names that escalate: the safe way is the
/// terminal UI. Under `--root` privileged actions are simply disabled.
pub fn notice_text(b: &Blocked, root_mode: bool) -> Vec<String> {
    let mut v = vec![format!(
        "runkit-gui did not run \"{}\" and changed nothing, not even the steps that need no administrator rights.",
        b.what
    )];
    if root_mode {
        v.push("runkit-gui was started with --root (a fixture directory), so privileged actions are disabled.".into());
    } else {
        v.push("The desktop GUI cannot do this here: runkit's privileged helper or polkit is not installed, or this service lies outside the directories the helper manages (docs/SECURITY.md, section 7).".into());
    }
    v
}

/// The planner's refusal, with the way out as a button.
fn not_enabled(d: &Dispatch, id: &ServiceId) -> Element {
    let text = plan_error_text(&PlanError::NotSupervised(
        display_safe(&id.name).into_owned(),
    ));
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: "dialog",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                aria_describedby: "dlg-desc",
                h2 { id: "dlg-title", class: "dialog-title", "Not enabled" }
                p { id: "dlg-desc", "{text}" }
                div { class: "dialog-actions",
                    button {
                        class: "btn",
                        onclick: click(d, |s| {
                            s.close_modal();
                            vec![]
                        }),
                        "Close"
                    }
                    button {
                        class: "btn btn-primary",
                        "data-autofocus": "true",
                        onclick: click(d, |s| s.enable_refused()),
                        "Enable"
                    }
                }
            }
        }
    }
}

fn notice(d: &Dispatch, b: &Blocked, root_mode: bool) -> Element {
    let paras = notice_text(b, root_mode);
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: "dialog",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                aria_describedby: "dlg-desc",
                h2 { id: "dlg-title", class: "dialog-title", "Needs administrator rights" }
                div { id: "dlg-desc", class: "notice",
                    span { class: "notice-icon", aria_hidden: "true", "i" }
                    div { class: "stack",
                        for p in paras.iter() {
                            p { "{p}" }
                        }
                        if !root_mode {
                            p {
                                "To do it, run "
                                code { class: "mono", "runkit" }
                                " (the terminal UI) in a terminal, select the service"
                                if let Some(k) = b.key {
                                    " and press "
                                    span { class: "kbd", "{k}" }
                                }
                                "."
                            }
                        }
                    }
                }
                div { class: "dialog-actions",
                    button {
                        class: "btn btn-primary",
                        "data-autofocus": "true",
                        onclick: click(d, |s| {
                            s.close_modal();
                            vec![]
                        }),
                        "Close"
                    }
                }
            }
        }
    }
}

fn delete_snapshot(d: &Dispatch, e: &Entry) -> Element {
    let at = e.reference();
    let text = display_safe(&e.description);
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: "dialog is-destructive",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                aria_describedby: "dlg-desc",
                h2 { id: "dlg-title", class: "dialog-title", "Delete snapshot {e.number}" }
                div { id: "dlg-desc", class: "stack",
                    p { "{e.date}: {text}" }
                    p { "You can no longer compare with it or roll back to it. The running system does not change." }
                }
                div { class: "dialog-actions",
                    button {
                        class: "btn btn-ghost",
                        "data-autofocus": "true",
                        onclick: click(d, |s| {
                            s.close_modal();
                            vec![]
                        }),
                        "Keep it"
                    }
                    button {
                        class: "btn btn-danger is-solid",
                        onclick: click(d, move |s| {
                            s.snap_run(Action::Delete(at.clone()));
                            vec![]
                        }),
                        "Delete"
                    }
                }
            }
        }
    }
}

/// Keys of the GUI, as in docs/keys.md.
const KEYS: [(&str, &str); 19] = [
    (
        "1 to 7",
        "Dashboard, Services, Details, Logs, Config, Diagnostics, Settings",
    ),
    (
        "9",
        "xbps-src: repository, packages, template generator, builds (arrows and j k scroll there)",
    ),
    ("0", "Snapshots: create, compare, mark, delete"),
    ("/", "Search services"),
    (
        "Space *",
        "Tick the selected service, or all listed ones; the actions then go to the ticked ones (Esc unticks)",
    ),
    (
        "s S",
        "Sort by the next column, reverse the order (or click a column title)",
    ),
    (
        "Up Down, j k",
        "Move the selection (PgUp PgDn: 10 rows, Home End or g G: first, last)",
    ),
    ("Enter, i", "Details of the selected service"),
    ("l, C", "Logs, Config files of the selected service"),
    (
        "f, F",
        "Next, previous filter (also Right, Left on Services)",
    ),
    ("r", "Refresh now"),
    ("u d R H O", "Start, stop, restart, reload, once"),
    ("p c K", "Pause, continue, kill"),
    ("e D", "Enable, disable"),
    (
        "Esc",
        "Close a dialog or a text box, then clear the search, then back to Services",
    ),
    (
        "8, then m a",
        "Appearance: m cycles light or dark (Lumen, Material 3), a cycles the accent colour (Lumen)",
    ),
    ("? or F1", "This help"),
    ("Tab", "Move focus between buttons and boxes"),
    ("Ctrl-Q", "Quit"),
];

fn help(d: &Dispatch) -> Element {
    rsx! {
        div { class: "dialog-backdrop",
            div {
                class: "dialog dialog-wide",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: "dlg-title",
                h2 { id: "dlg-title", class: "dialog-title", "Keys" }
                dl { class: "kv",
                    for (k, what) in KEYS {
                        dt { key: "{k}", class: "mono", "{k}" }
                        dd { "{what}" }
                    }
                }
                p { class: "dim",
                    "Every action is planned and confirmed first. Actions that need administrator rights ask you to authorise them each time. Keys are ignored while you type in a box or a dialog is open."
                }
                div { class: "dialog-actions",
                    button {
                        class: "btn btn-primary",
                        "data-autofocus": "true",
                        onclick: click(d, |s| {
                            s.help = false;
                            vec![]
                        }),
                        "Close"
                    }
                }
            }
        }
    }
}
