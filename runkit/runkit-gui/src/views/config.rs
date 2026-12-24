//! Config files of the selected service (read-only; nothing is executed).

use dioxus::prelude::*;
use runkit_core::{FileEntry, FileKind, display_safe};

use super::{click, empty, waiting};
use crate::app::Dispatch;
use crate::state::GuiState;

fn kind_text(k: &FileKind) -> String {
    match k {
        FileKind::File => "file".into(),
        FileKind::Dir => "directory".into(),
        FileKind::Symlink { target, inside } => {
            format!(
                "symlink to {target}{}",
                if *inside {
                    ""
                } else {
                    " (outside the service)"
                }
            )
        }
        FileKind::Other => "special file".into(),
    }
}

fn describe(e: &FileEntry) -> String {
    format!(
        "{}, {} bytes, mode {:04o}",
        kind_text(&e.kind),
        e.size,
        e.mode & 0o7777
    )
}

pub fn config(s: &GuiState, d: &Dispatch) -> Element {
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
    if s.files_listed && s.files.is_empty() {
        return empty(
            "[ ]",
            "No files",
            "This service has no run, finish, conf or other files runkit can show.",
        );
    }
    let name = display_safe(&svc.id.name).into_owned();
    let view = s.open_file.as_ref().and_then(|r| s.file_views.get(r));
    rsx! {
        p { class: "mono", "{name}" }
        div { class: "cfg",
            nav { aria_label: "Files of {name}", class: "cfg-files",
                if !s.files_listed {
                    p { class: "dim", role: "status", "Reading the file list..." }
                }
                for e in s.files.iter() {
                    {
                        let rel = e.rel.clone();
                        let current = s.open_file.as_deref() == Some(e.rel.as_str());
                        rsx! {
                            button {
                                key: "{rel}",
                                class: "btn btn-ghost cfg-file",
                                aria_current: if current { "true" } else { "false" },
                                onclick: click(d, move |s| s.open_file(&rel)),
                                "{display_safe(&e.rel)}"
                            }
                        }
                    }
                }
            }
            div { class: "stack", role: "region", aria_label: "File contents", aria_live: "polite",
                match view {
                    None if s.open_file.is_some() => rsx! { p { class: "dim", "Reading..." } },
                    None => rsx! { p { class: "dim", "Pick a file." } },
                    Some(Err(e)) => rsx! {
                        div { class: "diag diag-error", role: "alert",
                            span { class: "diag-icon", aria_hidden: "true" }
                            div {
                                span { class: "diag-label", "cannot show this file" }
                                p { "{display_safe(e)}" }
                            }
                        }
                    },
                    Some(Ok(v)) => rsx! {
                        p { class: "faint", "{describe(&v.entry)}" }
                        match &v.text {
                            Some(t) => rsx! { pre { class: "code", tabindex: "0", "{t}" } },
                            None => rsx! { p { class: "dim", "This is not a regular file, so there is no text to show." } },
                        }
                    },
                }
            }
        }
    }
}
