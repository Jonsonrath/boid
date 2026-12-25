//! Diagnostics: environment checks, per-service problems and the message log. Errors and
//! warnings differ by glyph, label and border style, not by colour alone.

use dioxus::prelude::*;
use runkit_core::{Filter, Problem, RunState, Snapshot, Unknown, display_safe};

use super::fmt::{problem_label, scope_label};
use super::waiting;
use crate::state::{GuiState, Level};

/// One line of the checks: `Info` = ok, `Warn`, `Error`.
pub type Check = (Level, String);

fn names(snap: &Snapshot, p: Problem) -> Vec<String> {
    snap.services
        .iter()
        .filter(|s| s.problems.contains(&p))
        .map(|s| display_safe(&s.id.name).into_owned())
        .collect()
}

fn list(v: &[String]) -> String {
    const MAX: usize = 5;
    let mut s = v.iter().take(MAX).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > MAX {
        s += &format!(" and {} more", v.len() - MAX);
    }
    s
}

/// The environment and link checks the TUI diagnostics screen shows.
pub fn checks(snap: &Snapshot, root_mode: bool) -> Vec<Check> {
    let mut out: Vec<Check> = vec![];
    let no_runit = snap
        .services
        .iter()
        .any(|s| s.run == RunState::Unknown(Unknown::NoRunit));
    out.push(if snap.active_runlevel.is_some() && !no_runit {
        (Level::Info, "runit is the running init".into())
    } else {
        (
            Level::Warn,
            "runit is not the init here (chroot or container): status may be unavailable".into(),
        )
    });
    match snap.active_runlevel.as_deref() {
        Some("default") => out.push((Level::Info, "active runlevel is default".into())),
        Some(rl) => out.push((
            Level::Warn,
            format!(
                "active runlevel is {}, not default: enabling targets the default runlevel and may only apply at next boot",
                display_safe(rl)
            ),
        )),
        None => {}
    }
    for (dir, live) in &snap.user_svdirs {
        let d = display_safe(&dir.display().to_string()).into_owned();
        out.push(if *live {
            (Level::Info, format!("user supervisor is running for {d}"))
        } else {
            (
                Level::Warn,
                format!("no runsvdir supervises {d}: user services there will not run"),
            )
        });
    }
    if snap.user_svdirs.is_empty() {
        out.push((Level::Warn, "no user service directory detected".into()));
    }
    out.push(if root_mode {
        (
            Level::Warn,
            "started with --root: privileged actions are disabled".into(),
        )
    } else {
        (
            Level::Info,
            "the GUI never runs as root: each administrator action is authorised through polkit and run by runkit-helper; without it, use the terminal UI (runkit)".into(),
        )
    });
    let denied = Filter::Running.hidden_unknown(&snap.services);
    out.push(if denied == 0 {
        (Level::Info, "supervise state readable for every service".into())
    } else {
        (
            Level::Warn,
            format!(
                "{denied} services have unreadable supervise state (permission): not counted as running or stopped"
            ),
        )
    });
    if snap.procs_hidden {
        out.push((
            Level::Warn,
            "/proc hides other users' processes (hidepid): whether a service runs although not enabled is not known".into(),
        ));
    }
    for (p, what) in [
        (Problem::DanglingLink, "broken or dangling links"),
        (
            Problem::NoSupervisor,
            "enabled services without a supervisor",
        ),
        (Problem::Orphaned, "orphaned supervisors"),
    ] {
        let v = names(snap, p);
        // none found proves nothing when the processes cannot be seen
        if p == Problem::Orphaned && v.is_empty() && snap.procs_hidden {
            continue;
        }
        out.push(if v.is_empty() {
            (Level::Info, format!("no {what}"))
        } else {
            (Level::Error, format!("{} {what}: {}", v.len(), list(&v)))
        });
    }
    out
}

fn diag(level: Level, label: &str, text: &str) -> Element {
    let class = match level {
        Level::Info => "diag diag-info",
        Level::Warn => "diag diag-warn",
        Level::Error => "diag diag-error",
    };
    rsx! {
        div { class: "{class}",
            span { class: "diag-icon", aria_hidden: "true" }
            div {
                span { class: "diag-label", "{label}" }
                p { "{text}" }
            }
        }
    }
}

pub fn diagnostics(s: &GuiState) -> Element {
    let Some(snap) = &s.snap else {
        return waiting(s).unwrap_or_else(|| rsx! {});
    };
    let checks = checks(snap, s.root_mode);
    let with_problems: Vec<_> = snap
        .services
        .iter()
        .filter(|x| Filter::Problems.matches(x))
        .collect();
    rsx! {
        section { class: "section", aria_labelledby: "env-title",
            h2 { id: "env-title", class: "section-title", "Environment" }
            div { class: "stack",
                for (i, (level, text)) in checks.iter().enumerate() {
                    {diag_keyed(i, *level, text)}
                }
            }
        }
        section { class: "section", aria_labelledby: "pb-title",
            h2 { id: "pb-title", class: "section-title", "Problems ({with_problems.len()})" }
            p { class: "faint", "Heuristics: runit stores no exit codes." }
            div { class: "stack",
                if with_problems.is_empty() {
                    {diag(Level::Info, "ok", "no service has a detected problem")}
                }
                for svc in with_problems {
                    {
                        let mut why: Vec<String> = svc
                            .problems
                            .iter()
                            .map(|p| {
                                let expected = *p == Problem::Untrusted && s.root_mode;
                                let t = problem_label(*p);
                                if expected { format!("{t} (expected under --root)") } else { t.to_string() }
                            })
                            .collect();
                        if why.is_empty() {
                            why.push("supervise state is invalid or unreadable (I/O error)".into());
                        }
                        let title = format!("{} ({})", display_safe(&svc.id.name), scope_label(&svc.id.scope));
                        let level = if svc.problems.iter().all(|p| *p == Problem::Untrusted) && s.root_mode {
                            Level::Warn
                        } else {
                            Level::Error
                        };
                        rsx! {
                            div { key: "{title}", {diag(level, level.label(), &format!("{title}: {}", why.join("; ")))} }
                        }
                    }
                }
            }
        }
        section { class: "section", aria_labelledby: "msg-title",
            h2 { id: "msg-title", class: "section-title", "Recent messages" }
            div { class: "stack",
                if s.messages.is_empty() {
                    p { class: "dim", "none" }
                }
                for (i, m) in s.messages.iter().rev().take(50).enumerate() {
                    {diag_keyed(i, m.level, &m.text)}
                }
            }
        }
    }
}

fn diag_keyed(i: usize, level: Level, text: &str) -> Element {
    let label = match level {
        Level::Info => "ok",
        l => l.label(),
    };
    rsx! { div { key: "{i}", {diag(level, label, text)} } }
}
