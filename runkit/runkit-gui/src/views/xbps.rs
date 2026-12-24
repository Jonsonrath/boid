//! The xbps-src section: repository overview, packages, template generator and builds. Plain
//! functions of `&GuiState`; every handler goes through `GuiState` methods like the other views.

use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use dioxus::prelude::*;
use runkit_core::display_safe;
use runkit_core::xbps_src::{BuildOutcome, BuildState, LogEntry};

use super::fmt::{fmt_uptime, since};
use super::settings::text_field;
use super::{click, empty, typing};
use crate::app::Dispatch;
use crate::state::GuiState;
use crate::xbps::{F, STYLES, Tab, XConfirm, style_label};

/// Log lines rendered at once.
const VIEW_MAX: usize = 1000;
/// Rows of the recent-builds list on the overview.
const RECENT: usize = 5;

pub fn xbps(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.xbps;
    rsx! {
        div { class: "chips", role: "group", aria_label: "xbps-src sections",
            for t in Tab::ALL {
                button {
                    key: "{t.label()}",
                    class: "chip",
                    aria_pressed: if x.tab == t { "true" } else { "false" },
                    onclick: click(d, move |s| {
                        s.xbps_tab(t);
                        vec![]
                    }),
                    "{t.label()}"
                }
            }
        }
        {match x.tab {
            Tab::Overview => overview(s, d),
            Tab::Packages => packages(s, d),
            Tab::Template => template(s, d),
            Tab::Build => builds(s, d),
        }}
    }
}

fn warn(label: &str, text: &str) -> Element {
    rsx! {
        div { class: "diag diag-warn",
            span { class: "diag-icon", aria_hidden: "true" }
            div {
                span { class: "diag-label", "{label}" }
                p { "{text}" }
            }
        }
    }
}

fn error(text: &str) -> Element {
    rsx! {
        div { class: "diag diag-error", role: "alert",
            span { class: "diag-icon", aria_hidden: "true" }
            div {
                span { class: "diag-label", "error" }
                p { "{text}" }
            }
        }
    }
}

fn shown(p: &Path) -> String {
    display_safe(&p.display().to_string()).into_owned()
}

/// Badge class and word of a finished build in the history (never colour only: the glyph comes
/// from the class, the state is the word).
pub fn outcome_badge(o: &Option<BuildOutcome>) -> (&'static str, String) {
    match o {
        Some(BuildOutcome::Completed) => ("badge-enabled", "completed".into()),
        Some(BuildOutcome::Failed(c)) => ("badge-problem", format!("failed (exit {c})")),
        Some(BuildOutcome::Cancelled) => ("badge-down", "cancelled".into()),
        None => ("badge-unknown", "no result".into()),
    }
}

pub fn state_badge(b: &BuildState) -> (&'static str, String) {
    match b {
        BuildState::Idle => ("badge-stopped", "idle".into()),
        BuildState::Preparing => ("badge-running", "preparing".into()),
        BuildState::ResolvingDependencies => ("badge-running", "resolving dependencies".into()),
        BuildState::Building => ("badge-running", "building".into()),
        BuildState::Packaging => ("badge-running", "packaging".into()),
        BuildState::Completed => ("badge-enabled", "completed".into()),
        BuildState::Failed(why) => ("badge-problem", format!("failed ({})", display_safe(why))),
        BuildState::Cancelled => ("badge-down", "cancelled".into()),
    }
}

fn ago(ts: u64) -> String {
    since(UNIX_EPOCH + Duration::from_secs(ts))
}

/// Output lines in the Logs screen's markup (monospace, scrollable, focusable).
fn log_box(id: &str, label: &str, lines: &[&str]) -> Element {
    let lines = &lines[lines.len().saturating_sub(VIEW_MAX)..];
    rsx! {
        div { id: "{id}", class: "log", role: "log", tabindex: "0", aria_label: "{label}",
            for (i, l) in lines.iter().enumerate() {
                div { key: "{i}", class: "log-line",
                    span { class: "log-ts" }
                    span { class: "log-msg", "{display_safe(l)}" }
                }
            }
        }
    }
}

/// One build of the history: package, outcome, age and a button for its log.
fn history_rows(d: &Dispatch, entries: &[&LogEntry], jump: bool) -> Element {
    rsx! {
        for e in entries.iter() {
            {
                let (cls, word) = outcome_badge(&e.outcome);
                let (path, pkg) = (e.path.clone(), display_safe(&e.pkg).into_owned());
                let when = ago(e.timestamp);
                rsx! {
                    div { key: "{shown(&e.path)}", class: "row-flex",
                        span { class: "mono", "{pkg}" }
                        span { class: "badge {cls}", "{word}" }
                        span { class: "dim", "{when} ago" }
                        div { class: "spacer" }
                        button {
                            class: "btn",
                            aria_label: "View the log of {pkg}, {word}",
                            onclick: click(d, move |s| {
                                s.xbps_view_log(path.clone());
                                if jump {
                                    s.xbps_tab(Tab::Build);
                                }
                                vec![]
                            }),
                            "Log"
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- repository

fn overview(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.xbps;
    let reading = x.loading && x.loaded.is_none();
    rsx! {
        section { class: "section", aria_labelledby: "xr-title",
            h2 { id: "xr-title", class: "section-title dup-title", "Repository" }
            {text_field(d, "xbps-path", "Path", "A void-packages checkout. Without a saved path: $RUNKIT_VOID_PACKAGES, else ~/void-packages.", &x.path, |s, v| s.xbps.path = v)}
            div { class: "row-flex",
                button {
                    class: "btn btn-primary",
                    onclick: click(d, |s| {
                        s.xbps_set_path();
                        vec![]
                    }),
                    "Save path and reload"
                }
                button {
                    class: "btn",
                    onclick: click(d, |s| {
                        s.xbps_reload();
                        vec![]
                    }),
                    "Reload " span { class: "kbd", aria_hidden: "true", "r" }
                }
            }
        }
        if reading {
            p { class: "dim", role: "status", "Reading the repository..." }
        }
        if let Some(b) = x.busy {
            p { class: "dim", role: "status", "{b}..." }
        }
        if let Some(l) = &x.loaded {
            if !l.missing.is_empty() {
                {warn("warning", &format!("Missing tools: {}. xbps-src and its bootstrap need them on PATH.", l.missing.join(", ")))}
            }
            {match &l.status {
                Err(e) => rsx! {
                    {warn("not usable", &format!("{}. Fix the path above, or clone void-packages there.", display_safe(e)))}
                    div { class: "row-flex",
                        button {
                            class: "btn btn-primary",
                            aria_disabled: if x.busy.is_some() { "true" } else { "false" },
                            onclick: click(d, |s| {
                                if s.xbps.busy.is_none() {
                                    s.xbps_ask(XConfirm::Clone);
                                }
                                vec![]
                            }),
                            "Clone void-packages here"
                        }
                    }
                },
                Ok(st) => {
                    let branch = st.branch.as_deref().unwrap_or("unknown (git failed)");
                    let tree = match st.dirty {
                        Some(true) => "dirty (uncommitted changes)",
                        Some(false) => "clean",
                        None => "unknown",
                    };
                    let boot = st.masterdir.as_ref().map_or("not bootstrapped".to_string(), |m| format!("yes ({})", shown(m)));
                    let tools = if l.missing.is_empty() { "all found".to_string() } else { format!("missing: {}", l.missing.join(", ")) };
                    rsx! {
                        section { class: "section panel-bg", aria_labelledby: "xs-title",
                            h2 { id: "xs-title", class: "section-title", "Status" }
                            dl { class: "kv",
                                dt { "Path" } dd { "{shown(&st.path)}" }
                                dt { "Branch" } dd { "{display_safe(branch)}" }
                                dt { "Working tree" } dd { "{tree}" }
                                dt { "Bootstrapped" } dd { "{boot}" }
                                dt { "Templates" } dd { "{st.templates}" }
                                dt { "Binary packages" }
                                dd {
                                    if st.binpkgs.is_empty() {
                                        "none yet"
                                    }
                                    for p in st.binpkgs.iter() {
                                        div { key: "{shown(p)}", "{shown(p)}" }
                                    }
                                }
                                dt { "Tools" } dd { "{tools}" }
                            }
                        }
                        if !st.bootstrapped {
                            {warn("not bootstrapped", "Builds need the xbps-src chroot. The bootstrap runs as your user, downloads about a gigabyte and shows its output in Builds.")}
                            div { class: "row-flex",
                                button {
                                    class: "btn btn-primary",
                                    onclick: click(d, |s| {
                                        s.xbps_ask(XConfirm::Bootstrap);
                                        vec![]
                                    }),
                                    "Bootstrap xbps-src"
                                }
                            }
                        }
                    }
                }
            }}
            {recent(l.logs.iter().collect::<Vec<_>>(), d)}
        }
    }
}

fn recent(logs: Vec<&LogEntry>, d: &Dispatch) -> Element {
    let failed = logs
        .iter()
        .filter(|l| matches!(l.outcome, Some(BuildOutcome::Failed(_))))
        .count();
    let top: Vec<&LogEntry> = logs.iter().take(RECENT).copied().collect();
    rsx! {
        section { class: "section", aria_labelledby: "xl-title",
            h2 { id: "xl-title", class: "section-title", "Recent builds" }
            if top.is_empty() {
                p { class: "dim", "No builds yet." }
            } else {
                p { class: "faint", "{failed} of {logs.len()} builds failed." }
                {history_rows(d, &top, true)}
            }
        }
    }
}

// ---------------------------------------------------------------- packages

fn packages(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.xbps;
    let dd = d.clone();
    let Some(l) = &x.loaded else {
        return empty(
            "[ ]",
            "No repository loaded",
            "Open Repository and set the path to a void-packages checkout.",
        );
    };
    let (rows, n) = x.matches();
    rsx! {
        div { class: "field-stack",
            label { class: "field-label", r#for: "xpkg-filter", "Filter packages" }
            input {
                id: "xpkg-filter",
                class: "input mono",
                r#type: "text",
                autocomplete: "off",
                spellcheck: "false",
                placeholder: "part of a package name",
                value: "{x.filter}",
                onfocus: typing(d, true),
                onblur: typing(d, false),
                oninput: move |e: FormEvent| {
                    let v = e.value();
                    dd.run(move |s| {
                        s.xbps.filter = v;
                        vec![]
                    });
                },
            }
        }
        p { class: "faint",
            if n > rows.len() {
                "{rows.len()} of {n} matches shown, {l.packages.len()} packages: type more to narrow the list."
            } else {
                "{n} of {l.packages.len()} packages."
            }
        }
        if rows.is_empty() {
            {empty("[ ]", "No packages", "Nothing matches the filter.")}
        } else {
            div { class: "table", style: "--cols: 18px minmax(0, 1fr)", role: "grid", aria_label: "Packages", aria_rowcount: "{n}",
                for p in rows.iter() {
                    {pkg_row(s, d, p)}
                }
            }
        }
        {pkg_details(s, d)}
    }
}

fn pkg_row(s: &GuiState, d: &Dispatch, name: &str) -> Element {
    let selected = s.xbps.pkg.as_deref() == Some(name);
    let (n1, n2) = (name.to_owned(), name.to_owned());
    let dk = d.clone();
    rsx! {
        div {
            key: "{name}",
            class: "row",
            role: "row",
            tabindex: "0",
            aria_selected: if selected { "true" } else { "false" },
            onclick: click(d, move |s| {
                s.xbps_select(&n1);
                vec![]
            }),
            onkeydown: move |e: KeyboardEvent| {
                if e.key() == Key::Enter || e.key() == Key::Character(" ".into()) {
                    e.prevent_default();
                    let n = n2.clone();
                    dk.run(move |s| {
                        s.xbps_select(&n);
                        vec![]
                    });
                }
            },
            span { class: "row-cursor", aria_hidden: "true", "\u{276F}" }
            span { class: "row-name", role: "gridcell", title: "{name}", "{name}" }
        }
    }
}

fn pkg_details(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.xbps;
    let Some(name) = x.pkg.clone() else {
        return rsx! { p { class: "dim", "Pick a package to see its template and builds." } };
    };
    let (n1, n2) = (name.clone(), name.clone());
    let template = x.repo.join("srcpkgs").join(&name).join("template");
    let last = x
        .last_log(&name)
        .map(|l| (outcome_badge(&l.outcome), ago(l.timestamp)));
    let building = x.building();
    rsx! {
        section { class: "section panel-bg", aria_labelledby: "xp-title",
            h2 { id: "xp-title", class: "section-title mono", "{display_safe(&name)}" }
            {match x.info.as_ref().filter(|i| i.name == name) {
                None => rsx! { p { class: "dim", role: "status", "Reading the template..." } },
                Some(iv) => match &iv.info {
                    Err(e) => error(&format!("cannot read the template: {}", display_safe(e))),
                    Ok(i) => rsx! {
                        dl { class: "kv",
                            dt { "Version" } dd { "{display_safe(&i.version)}_{display_safe(&i.revision)}" }
                            dt { "Description" } dd { "{display_safe(&i.short_desc)}" }
                            dt { "Build style" } dd { "{display_safe(&i.build_style)}" }
                            dt { "License" } dd { "{display_safe(&i.license)}" }
                            dt { "Homepage" } dd { "{display_safe(&i.homepage)}" }
                            dt { "Depends" } dd { "{display_safe(&i.depends)}" }
                            dt { "Makedepends" } dd { "{display_safe(&i.makedepends)}" }
                            dt { "Template" } dd { "{shown(&template)}" }
                            dt { "Last build" }
                            dd {
                                if let Some(((cls, word), when)) = &last {
                                    span { class: "badge {cls}", "{word}" }
                                    " {when} ago"
                                } else {
                                    "never built here"
                                }
                            }
                            dt { "Binary packages" }
                            dd {
                                if iv.binpkgs.is_empty() {
                                    "none built yet"
                                }
                                for p in iv.binpkgs.iter() {
                                    div { key: "{shown(p)}", "{shown(p)}" }
                                }
                            }
                        }
                    },
                },
            }}
            div { class: "row-flex",
                button {
                    class: "btn btn-primary",
                    aria_disabled: if building { "true" } else { "false" },
                    onclick: click(d, move |s| {
                        s.xbps_build(Some(n1.clone()));
                        vec![]
                    }),
                    "Build"
                }
                button {
                    class: "btn",
                    onclick: click(d, move |s| {
                        s.xbps_history(&n2);
                        vec![]
                    }),
                    "Build history"
                }
            }
            if building {
                p { class: "faint", "A build is running: one at a time. Follow it in Builds." }
            }
        }
    }
}

// ---------------------------------------------------------------- template generator

fn field(d: &Dispatch, id: &'static str, label: &str, help: &str, v: &str, f: F) -> Element {
    text_field(d, id, label, help, v, move |s, val| {
        s.xbps_template_set(f, val)
    })
}

fn template(s: &GuiState, d: &Dispatch) -> Element {
    let t = &s.xbps.template;
    let problems = t.problems();
    let (ds, dp) = (d.clone(), d.clone());
    let cur = STYLES.iter().position(|b| *b == t.build_style).unwrap_or(0);
    let adv = t.advanced;
    rsx! {
        div { class: "notice",
            span { class: "notice-icon", aria_hidden: "true", "i" }
            p { "A template is shell code: xbps-src runs it when it builds. Read the text before you save it, and only build templates you trust." }
        }
        section { class: "section", aria_labelledby: "xt-title",
            h2 { id: "xt-title", class: "section-title dup-title", "New template" }
            {field(d, "xt-pkgname", "pkgname", "Lowercase letters, digits and + . _ -", t.get(F::Pkgname), F::Pkgname)}
            {field(d, "xt-version", "version", "No '-' or '_'.", t.get(F::Version), F::Version)}
            {field(d, "xt-desc", "short_desc", "Under 72 characters, no trailing period.", t.get(F::ShortDesc), F::ShortDesc)}
            {field(d, "xt-license", "license", "SPDX identifier, for example MIT or GPL-3.0-or-later.", t.get(F::License), F::License)}
            {field(d, "xt-home", "homepage", "An http or https URL.", t.get(F::Homepage), F::Homepage)}
            {field(d, "xt-maint", "maintainer", "Name <email>", t.get(F::Maintainer), F::Maintainer)}
            div { class: "field",
                div {
                    label { class: "field-label", r#for: "xt-style", "build_style" }
                    p { id: "xt-style-help", class: "field-help", "How xbps-src builds it." }
                }
                select {
                    id: "xt-style",
                    class: "select mono",
                    aria_describedby: "xt-style-help",
                    value: "{cur}",
                    onchange: move |e: FormEvent| {
                        let i = e.value().parse::<usize>().unwrap_or(0);
                        ds.run(move |s| {
                            s.xbps.template.build_style = STYLES[i.min(STYLES.len() - 1)];
                            vec![]
                        });
                    },
                    for (i, b) in STYLES.iter().enumerate() {
                        option { key: "{i}", value: "{i}", selected: i == cur, "{style_label(*b)}" }
                    }
                }
            }
            {field(d, "xt-dist", "distfiles", "Source URLs separated by spaces; ${version} and ${pkgname} are allowed.", t.get(F::Distfiles), F::Distfiles)}
            {field(d, "xt-sum", "checksum", "One sha256 per distfile, same order. xgensum (package xtools) prints it.", t.get(F::Checksum), F::Checksum)}
            div { class: "row-flex",
                button {
                    class: "btn btn-ghost",
                    aria_expanded: if adv { "true" } else { "false" },
                    aria_controls: "xt-adv",
                    onclick: click(d, |s| {
                        s.xbps.template.advanced = !s.xbps.template.advanced;
                        vec![]
                    }),
                    if adv { "Hide advanced" } else { "Advanced" }
                }
            }
            if adv {
                div { id: "xt-adv",
                    {field(d, "xt-rev", "revision", "1 or more; raise it to rebuild the same version.", t.get(F::Revision), F::Revision)}
                    {field(d, "xt-hmd", "hostmakedepends", "Tools that run on the build machine, separated by spaces.", t.get(F::Hostmakedepends), F::Hostmakedepends)}
                    {field(d, "xt-md", "makedepends", "Libraries to build against, separated by spaces.", t.get(F::Makedepends), F::Makedepends)}
                    {field(d, "xt-dep", "depends", "Runtime dependencies, separated by spaces.", t.get(F::Depends), F::Depends)}
                    {field(d, "xt-chk", "checkdepends", "Only needed to run the tests.", t.get(F::Checkdepends), F::Checkdepends)}
                    {field(d, "xt-conf", "configure_args", "Extra arguments for the build style.", t.get(F::ConfigureArgs), F::ConfigureArgs)}
                    {field(d, "xt-go", "go_import_path", "Required for the go build style.", t.get(F::GoImportPath), F::GoImportPath)}
                }
            }
        }
        if !problems.is_empty() {
            div { class: "diag diag-warn",
                span { class: "diag-icon", aria_hidden: "true" }
                div {
                    span { class: "diag-label", "to fix" }
                    for p in problems.iter() {
                        p { key: "{p}", "{display_safe(p)}" }
                    }
                }
            }
        }
        div { class: "row-flex",
            button {
                class: "btn",
                onclick: click(d, |s| {
                    s.xbps_template_preview();
                    vec![]
                }),
                "Preview"
            }
            span { class: "faint", "Preview writes the text below from the form and replaces edits you made to it." }
        }
        if let Some(text) = &t.preview {
            div { class: "field-stack",
                label { class: "field-label", r#for: "xt-text", "Template text (editable)" }
                textarea {
                    id: "xt-text",
                    class: "input mono",
                    spellcheck: "false",
                    rows: "14",
                    value: "{text}",
                    onfocus: typing(d, true),
                    onblur: typing(d, false),
                    oninput: move |e: FormEvent| {
                        let v = e.value();
                        dp.run(move |s| {
                            s.xbps.template.preview = Some(v);
                            vec![]
                        });
                    },
                }
            }
            div { class: "row-flex",
                button {
                    class: "btn btn-primary",
                    onclick: click(d, |s| {
                        s.xbps_template_save(false);
                        vec![]
                    }),
                    "Save to srcpkgs/{t.get(F::Pkgname).trim()}/template"
                }
            }
        }
        if let Some(e) = &t.error {
            {error(&display_safe(e))}
        }
        if let Some(p) = &t.saved {
            p { class: "dim", role: "status", "Saved {shown(p)}. Build it from Packages." }
        }
    }
}

// ---------------------------------------------------------------- builds

fn builds(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.xbps;
    rsx! {
        {current(s, d)}
        {history(s, d)}
        if let Some((path, text)) = &x.log_view {
            section { class: "section", aria_labelledby: "xv-title",
                div { class: "row-flex",
                    h2 { id: "xv-title", class: "section-title mono", "{shown(path)}" }
                    div { class: "spacer" }
                    button {
                        class: "btn",
                        onclick: click(d, |s| {
                            s.xbps.log_view = None;
                            vec![]
                        }),
                        "Close log"
                    }
                }
                {match text {
                    Ok(t) => log_box("logfile", "Build log, last part of the file", &t.lines().collect::<Vec<_>>()),
                    Err(e) => error(&format!("cannot read the log: {}", display_safe(e))),
                }}
            }
        }
    }
}

fn current(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.xbps;
    let Some(b) = &x.build else {
        return rsx! { p { class: "dim", "No build in this session yet. Build a package from Packages, or bootstrap from Repository." } };
    };
    let (cls, word) = state_badge(&b.state);
    let time = match b.finished {
        Some((_, dur)) => format!("took {}", fmt_uptime(dur)),
        None => format!(
            "running {} (as of the last output)",
            fmt_uptime(b.started.elapsed())
        ),
    };
    let lines: Vec<&str> = b.lines.iter().map(String::as_str).collect();
    let bins = x
        .info
        .as_ref()
        .filter(|i| b.pkg.as_deref() == Some(i.name.as_str()))
        .map(|i| i.binpkgs.as_slice())
        .unwrap_or_default();
    rsx! {
        section { class: "section", aria_labelledby: "xb-title",
            div { class: "row-flex",
                h2 { id: "xb-title", class: "section-title", "{display_safe(&b.title)}" }
                span { class: "badge {cls}", role: "status", "{word}" }
                span { class: "dim", "{time}" }
                div { class: "spacer" }
                if b.running {
                    button {
                        class: "btn btn-danger",
                        onclick: click(d, |s| {
                            s.xbps_ask(XConfirm::CancelBuild);
                            vec![]
                        }),
                        "Cancel build"
                    }
                }
            }
            {log_box("log", &format!("Output of {}", display_safe(&b.title)), &lines)}
            if let Some((status, dur)) = b.finished {
                dl { class: "kv",
                    dt { "Exit status" }
                    dd { {status.map_or("killed by a signal".to_string(), |c| c.to_string())} }
                    dt { "Duration" } dd { "{fmt_uptime(dur)}" }
                    dt { "Log file" } dd { {b.log.as_deref().map_or("none".to_string(), shown)} }
                    if b.pkg.is_some() {
                        dt { "Binary packages" }
                        dd {
                            if bins.is_empty() {
                                "none found"
                            }
                            for p in bins.iter() {
                                div { key: "{shown(p)}", "{shown(p)}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn history(s: &GuiState, d: &Dispatch) -> Element {
    let x = &s.xbps;
    let want = x.history.as_deref();
    let entries: Vec<&LogEntry> = x
        .loaded
        .iter()
        .flat_map(|l| &l.logs)
        .filter(|l| want.is_none_or(|w| l.pkg == w))
        .take(50)
        .collect();
    rsx! {
        section { class: "section", aria_labelledby: "xh-title",
            div { class: "row-flex",
                h2 { id: "xh-title", class: "section-title", "Build history" }
                if let Some(w) = want {
                    span { class: "badge badge-scope", "package: {display_safe(w)}" }
                    button {
                        class: "btn btn-ghost",
                        onclick: click(d, |s| {
                            s.xbps.history = None;
                            vec![]
                        }),
                        "Show all"
                    }
                }
            }
            if entries.is_empty() {
                p { class: "dim", "No builds recorded." }
            } else {
                {history_rows(d, &entries, false)}
            }
        }
    }
}
