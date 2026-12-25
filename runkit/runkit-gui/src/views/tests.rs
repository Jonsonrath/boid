//! SSR tests: each view is rendered from a hand-built state and the HTML is checked.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::Instant;

use dioxus::prelude::*;
use runkit_core::{
    DirectStep, Event, Filter, Operation, Problem, Scope, Script, ServiceId, Unknown,
};

use super::*;
use crate::app::Dispatch;
use crate::state::testutil::*;
use crate::state::{Blocked, Confirm, Level, apply};

type View = fn(&GuiState, &Dispatch) -> Element;

thread_local! {
    static CASE: RefCell<Option<(GuiState, View)>> = const { RefCell::new(None) };
}

fn harness() -> Element {
    let cell = use_hook(|| Rc::new(RefCell::new(CASE.with(|c| c.borrow_mut().take()))));
    let f = use_hook(|| cell.borrow().as_ref().expect("case").1);
    let state = use_signal(|| cell.borrow_mut().take().expect("case").0);
    let (tx, _rx) = channel();
    let d = use_context_provider(|| Dispatch::new(tx, state));
    f(&state.read(), &d)
}

fn render(s: GuiState, f: View) -> String {
    CASE.with(|c| *c.borrow_mut() = Some((s, f)));
    let mut vdom = VirtualDom::new(harness);
    vdom.rebuild_in_place();
    dioxus_ssr::render(&vdom)
}

fn full(s: &GuiState, d: &Dispatch) -> Element {
    body(s, d)
}

fn dialogs(s: &GuiState, d: &Dispatch) -> Element {
    super::dialogs::dialogs(s, d)
}

fn diag(s: &GuiState, _: &Dispatch) -> Element {
    super::diagnostics::diagnostics(s)
}

fn selected(name: &str) -> GuiState {
    let mut s = state();
    let id = id(&s, name);
    s.select(Some(id));
    s
}

#[test]
fn service_list_shows_the_filter_result() {
    let mut s = state(); // alpha, beta (system), gamma (user); default filter System Enabled
    let html = render(s, full);
    assert!(html.contains("alpha") && html.contains("beta"));
    assert!(
        !html.contains("gamma"),
        "user service is outside System Enabled"
    );
    assert!(html.contains("running") && html.contains("stopped"));
    s = state();
    s.set_filter(Filter::All);
    s.set_search("gam".into());
    let html = render(s, full);
    assert!(html.contains("gamma") && !html.contains("alpha"));
}

#[test]
fn empty_list_explains_itself() {
    let mut s = state();
    s.set_search("nothing-like-this".into());
    let html = render(s, full);
    assert!(html.contains("No services match"));
    assert!(html.contains("Clear search and filter"));
}

#[test]
fn loading_shows_a_skeleton_not_an_empty_message() {
    let s = GuiState::new(
        runkit_core::Config::defaults(std::path::Path::new("/home/user")),
        runkit_core::Paths::new(std::path::Path::new("/")),
        false,
    );
    let html = render(s, full);
    assert!(html.contains("skeleton") && !html.contains("No services"));
}

#[test]
fn privilege_notice_names_runkit_and_the_key_never_sudo() {
    let mut s = state();
    s.root_mode = false;
    s.blocked = Some(Blocked {
        what: "stop sshd".into(),
        key: Some('d'),
    });
    let html = render(s, dialogs);
    let low = html.to_lowercase();
    assert!(html.contains("runkit") && html.contains("stop sshd"));
    assert!(html.contains(">d<"), "{html}");
    assert!(!low.contains("sudo") && !low.contains("doas") && !low.contains("pkexec"));
    // Under --root the action is disabled, no terminal advice.
    let mut s = state();
    s.root_mode = true;
    s.blocked = Some(Blocked {
        what: "stop sshd".into(),
        key: Some('d'),
    });
    let html = render(s, dialogs);
    assert!(html.contains("privileged actions are disabled"));
}

fn confirm_state(typed: Option<&str>) -> GuiState {
    let mut s = state();
    let id = id(&s, "alpha");
    let mut plan = plan_for(&id, Operation::Stop);
    plan.direct = vec![(
        id.clone(),
        DirectStep::Unlink {
            link: "/tmp/x".into(),
        },
    )];
    plan.warnings = vec!["it is running".into()];
    plan.needs_typed_confirm = typed.map(String::from);
    s.confirm = Some(Confirm {
        plan,
        typed: String::new(),
        opened: Instant::now(),
    });
    s
}

#[test]
fn confirm_dialog_asks_for_the_name_only_when_required() {
    let html = render(confirm_state(None), dialogs);
    assert!(html.contains("Confirm: stop alpha") && html.contains("it is running"));
    assert!(html.contains("Cancel") && !html.contains("dlg-typed"));
    let html = render(confirm_state(Some("alpha")), dialogs);
    assert!(html.contains("dlg-typed") && html.contains("alpha"));
    assert!(
        html.contains("aria-disabled=\"true\""),
        "Confirm is off until the name is typed"
    );
}

#[test]
fn diagnostics_errors_and_warnings_have_different_markup() {
    let mut s = state();
    let mut snap = (**s.snap.as_ref().unwrap()).clone();
    snap.services[1].problems = vec![Problem::DanglingLink];
    snap.user_svdirs = vec![("/home/u/service".into(), false)];
    apply(&mut s, Event::Snapshot(std::sync::Arc::new(snap)));
    let html = render(s, diag);
    assert!(html.contains("diag diag-error") && html.contains(">error<"));
    assert!(html.contains("diag diag-warn") && html.contains(">warning<"));
    assert!(html.contains("diag diag-info"));
    assert!(html.contains("broken or dangling links"));
}

#[test]
fn diagnostics_say_that_processes_are_hidden() {
    let visible = render(state(), diag);
    assert!(visible.contains("no orphaned supervisors") && !visible.contains("hidepid"));
    let mut s = state();
    let mut hidden = (**s.snap.as_ref().unwrap()).clone();
    hidden.procs_hidden = true;
    apply(&mut s, Event::Snapshot(std::sync::Arc::new(hidden)));
    let html = render(s, diag);
    assert!(html.contains("hidepid") && !html.contains("no orphaned supervisors"));
}

#[test]
fn logs_split_the_timestamp() {
    let mut s = selected("alpha");
    s.goto(Screen::Logs);
    let aid = id(&s, "alpha");
    apply(
        &mut s,
        Event::LogLines {
            id: aid,
            lines: vec![
                "2024-05-01_12:34:56.1 started".into(),
                "no stamp".into(),
                "05-01 12:34:56 info dbus: up".into(),
            ],
            reset: true,
        },
    );
    let html = render(s, full);
    assert!(html.contains("<span class=\"log-ts\">2024-05-01 12:34:56</span><span class=\"log-msg\">started</span>"), "{html}");
    assert!(html.contains("<span class=\"log-ts\"></span><span class=\"log-msg\">no stamp</span>"));
    assert!(html.contains("<span class=\"log-ts\">05-01 12:34:56</span><span class=\"log-msg\">info dbus: up</span>"), "{html}");
}

#[test]
fn system_log_lines_say_where_they_come_from() {
    let mut s = selected("alpha");
    s.goto(Screen::Logs);
    let aid = id(&s, "alpha");
    apply(
        &mut s,
        Event::LogOrigin {
            id: aid,
            origin: runkit_core::LogOrigin {
                heading: Some("From the system log, filtered by alpha".into()),
                empty: "No matching line in the system log.".into(),
            },
        },
    );
    let html = render(s, full);
    assert!(html.contains("filtered by alpha"), "{html}");
    assert!(
        html.contains("No matching line in the system log."),
        "{html}"
    );
}

#[test]
fn without_a_log_nothing_is_followed() {
    let mut s = selected("alpha");
    s.goto(Screen::Logs);
    let aid = id(&s, "alpha");
    apply(
        &mut s,
        Event::LogOrigin {
            id: aid,
            origin: runkit_core::LogOrigin {
                heading: None,
                empty: "No system log found.".into(),
            },
        },
    );
    assert!(!s.logs.following);
}

#[test]
fn names_and_log_lines_are_escaped() {
    let mut s = state();
    let mut snap = (**s.snap.as_ref().unwrap()).clone();
    snap.services[0].id = ServiceId {
        scope: Scope::System,
        name: "<img src=x onerror=1>".into(),
    };
    apply(&mut s, Event::Snapshot(std::sync::Arc::new(snap)));
    let html = render(s, full);
    assert!(!html.contains("<img"), "{html}");
    assert!(html.contains("&#60;img") || html.contains("&lt;img"));

    let mut s = selected("beta");
    s.goto(Screen::Logs);
    let bid = id(&s, "beta");
    apply(
        &mut s,
        Event::LogLines {
            id: bid,
            lines: vec!["<script>alert(1)</script>".into()],
            reset: true,
        },
    );
    let html = render(s, full);
    assert!(!html.contains("<script>alert"), "{html}");
    assert!(html.contains("&#60;script&#62;alert") || html.contains("&lt;script&gt;alert"));
}

#[test]
fn the_not_enabled_dialog_has_an_enable_button() {
    let mut s = state();
    let id = id(&s, "alpha");
    s.select(Some(id));
    s.request_op(Operation::Start);
    let e = runkit_core::PlanError::NotSupervised("alpha".into());
    apply(&mut s, Event::Planned(Err(e)));
    let html = render(s, full);
    assert!(
        html.contains("alpha is not enabled") && html.contains(">Enable<"),
        "{html}"
    );
}

#[test]
fn details_explain_unknown_state() {
    let mut s = state();
    let mut snap = (**s.snap.as_ref().unwrap()).clone();
    snap.services[1].run = runkit_core::RunState::Unknown(Unknown::NoPermission);
    apply(&mut s, Event::Snapshot(std::sync::Arc::new(snap)));
    let id = id(&s, "beta");
    s.select(Some(id));
    s.goto(Screen::Details);
    let html = render(s, full);
    assert!(html.contains("no access") && html.contains("cannot read supervise"));
}

#[test]
fn details_fill_state_pid_and_logger_from_the_process_list() {
    let mut s = state();
    let mut snap = (**s.snap.as_ref().unwrap()).clone();
    let running = |pid| runkit_core::RunState::Running {
        pid,
        since: std::time::SystemTime::UNIX_EPOCH,
        paused: false,
        want_up: false,
        got_term: false,
    };
    let row = &mut snap.services[1];
    (row.run, row.log, row.from_proc) = (running(321), Some(running(322)), true);
    apply(&mut s, Event::Snapshot(std::sync::Arc::new(snap)));
    let id = id(&s, "beta");
    s.select(Some(id));
    s.goto(Screen::Details);
    let html = render(s, full);
    for want in ["pid 321", "pid 322", "the process list (/proc)"] {
        assert!(html.contains(want), "{want}: {html}");
    }
}

#[test]
fn script_plan_never_renders_a_confirm_dialog() {
    let mut s = state();
    let id = id(&s, "alpha");
    s.select(Some(id.clone()));
    s.request_op(Operation::Stop);
    let mut plan = plan_for(&id, Operation::Stop);
    plan.script = Some(Script {
        text: "x".into(),
        nonce: "0".repeat(32),
        steps: vec![],
        actions: vec![],
    });
    apply(&mut s, Event::Planned(Ok(plan)));
    let html = render(s, dialogs);
    assert!(html.contains("Needs administrator rights") && !html.contains("Confirm:"));
}

#[test]
fn helper_dialogs_show_the_privileged_steps_and_the_report() {
    let mut s = state();
    s.helper_ok = true;
    s.root_mode = false;
    let id = id(&s, "alpha");
    s.select(Some(id.clone()));
    s.request_op(Operation::Stop);
    let mut plan = plan_for(&id, Operation::Stop);
    plan.script = Some(Script {
        text: "x".into(),
        nonce: "0".repeat(32),
        steps: vec!["stop alpha".into()],
        actions: vec![runkit_core::helper::Action::Sv {
            name: "alpha".into(),
            cmd: runkit_core::helper::SvCmd::Stop,
            wait: false,
        }],
    });
    apply(&mut s, Event::Planned(Ok(plan)));
    s.confirm_guard = std::time::Duration::ZERO;
    let c = s.confirm.take().expect("confirm");
    let plan = c.plan.clone();
    s.confirm = Some(c);
    let html = render(s, dialogs);
    assert!(html.contains("As administrator") && html.contains("1. stop alpha"));

    let mut s = state();
    s.helper_ok = true;
    s.root_mode = false;
    s.confirm = Some(Confirm {
        plan,
        typed: String::new(),
        opened: std::time::Instant::now(),
    });
    s.accept(std::time::Instant::now());
    let html = render(s, dialogs);
    assert!(html.contains("Running: stop alpha"), "{html}");
}

#[test]
fn toast_stack_is_a_polite_live_region() {
    let mut s = state();
    s.note(Level::Error, "boom");
    let html = render(s, full);
    assert!(html.contains("aria-live=\"polite\"") && html.contains("boom"));
}

#[test]
fn appearance_lists_themes_and_marks_the_active_one() {
    let mut s = state();
    s.screen = crate::state::Screen::Appearance;
    s.theme_preview_at(1);
    let html = render(s, full);
    for t in crate::theme::THEMES {
        assert!(html.contains(t.name), "{}", t.name);
    }
    assert!(html.contains("Active") && html.contains("Previewing"));
}

fn appearance_html(s: GuiState) -> String {
    render(s, super::appearance::appearance)
}

fn appearance_state() -> GuiState {
    let mut s = state();
    s.screen = crate::state::Screen::Appearance;
    s
}

#[test]
fn gallery_has_one_tile_per_theme_with_chips() {
    let html = appearance_html(appearance_state());
    assert_eq!(
        html.matches("class=\"tile\"").count(),
        crate::theme::THEMES.len()
    );
    for t in crate::theme::THEMES {
        assert!(html.contains(t.description), "{}", t.id);
        // the miniature carries the tile theme's own layout and tokens
        assert!(html.contains(&format!("data-theme=\"{}\"", t.id)));
        assert!(html.contains(&format!("data-layout=\"{}\"", t.layout.as_attr())));
        assert!(html.contains(&format!("--lt-bg-0:{};", t.palette.bg0)));
    }
    assert!(html.contains("Layout: Topbar") && html.contains("Layout: Sidebar"));
    assert!(
        html.contains("Layout: Rail")
            && html.contains("Layout: Inset")
            && html.contains("Motion: Fluid")
    );
    assert!(
        html.contains("Scheme: Auto")
            && html.contains("Scheme: Dark")
            && html.contains("Scheme: Light")
    );
    assert!(html.contains("Effects: Gliding highlight, Vibrancy"));
    assert!(
        html.contains("data-scheme=\"light\"") && html.contains("class=\"mini-dark\""),
        "Auto tile is split"
    );
    assert!(html.contains("Motion: Expressive"));
    assert!(html.contains("Effects: Cursor target, Ambient light"));
    assert!(html.contains("Effects: None"));
}

#[test]
fn gallery_marks_active_and_previewing_in_words() {
    let html = appearance_html(appearance_state());
    assert!(html.contains("Active") && !html.contains("Previewing"));
    let mut s = appearance_state();
    s.theme_preview_at(1);
    let html = appearance_html(s);
    assert!(html.contains("\u{2713} Active") && html.contains("\u{25C6} Previewing"));
}

#[test]
fn appearance_buttons_follow_pending_preview() {
    // default active, nothing pending: all three are disabled
    // (only the action row: the look controls have their own disabled state)
    let actions = |s| {
        appearance_html(s)
            .split("app-actions")
            .nth(1)
            .unwrap()
            .matches("disabled=true")
            .count()
    };
    assert_eq!(actions(appearance_state()), 3);
    let mut s = appearance_state();
    s.theme_preview_at(1);
    assert_eq!(actions(s), 0);
    // another theme committed: Reset is enabled, Apply and Revert are not
    let mut s = appearance_state();
    s.theme_active = "paper";
    assert_eq!(actions(s), 2);
    // a lone mode preview is pending
    let mut s = appearance_state();
    s.theme_active = "lumen";
    s.mode_preview_at(crate::theme::Mode::Dark);
    assert_eq!(actions(s), 0);
}

#[test]
fn look_controls_are_enabled_only_for_themes_that_offer_them() {
    let off = appearance_html(appearance_state());
    assert!(off.contains("role=\"radiogroup\"") && off.contains("aria-label=\"Pink\""));
    assert_eq!(off.matches("class=\"seg-btn\"").count(), 3);
    // Runkit: 3 mode buttons and 6 swatches disabled, with the reason in words
    assert_eq!(off.matches("disabled=true").count(), 3 + 3 + 6);
    assert!(off.contains("Available for themes that follow light and dark"));
    let mut s = appearance_state();
    s.theme_active = "lumen";
    s.mode_active = crate::theme::Mode::Dark;
    let on = appearance_html(s);
    assert_eq!(
        on.matches("disabled=true").count(),
        3 - 1 /* Reset enabled */
    );
    assert!(on.contains("aria-checked=\"true\""));
    assert!(on.contains("--i: 2"), "thumb sits on Dark");
}

#[test]
fn every_palette_token_is_mapped_for_light_dark_and_auto() {
    let css = include_str!("../../assets/app.css");
    let p = crate::theme::default_theme().palette;
    for (k, _) in p.tokens() {
        let n = k.trim_start_matches('-');
        assert!(css.contains(&format!("{k}: var(--lt-{n});")), "{k} light");
        // dark: the dark rule and the prefers-color-scheme rule for auto
        assert_eq!(
            css.matches(&format!("{k}: var(--dk-{n});")).count(),
            2,
            "{k} dark"
        );
    }
}

/// Material 3 segmented button: straight inner edges, round only at the two outer ends, 2px lines.
#[test]
fn the_rail_segmented_button_is_round_only_at_its_ends() {
    let css = include_str!("../../assets/app.css");
    let rail = ".app[data-layout=\"rail\"] .seg";
    for want in [
        format!("{rail} {{ padding: 0; border: 2px solid var(--line-strong);"),
        format!("{rail}-thumb {{ inset: 0 auto 0 0; width: calc(100% / 3); border-radius: 0;"),
        format!("{rail}-btn {{ height: 38px; border-radius: 0;"),
        format!(
            "{rail}:has(.seg-thumb + .seg-btn[aria-checked=\"true\"]) .seg-thumb, {rail}-thumb + .seg-btn {{ border-radius: var(--pill) 0 0 var(--pill); }}"
        ),
        format!(
            "{rail}:has(.seg-btn:last-child[aria-checked=\"true\"]) .seg-thumb, {rail}-btn:last-child {{ border-radius: 0 var(--pill) var(--pill) 0; }}"
        ),
        format!("{rail}-btn + .seg-btn {{ box-shadow: inset 2px 0 0 var(--line-strong); }}"),
        // forced colours drop box-shadows: the dividers must be borders there
        format!("{rail}-btn + .seg-btn {{ border-left: 2px solid ButtonText; }}"),
    ] {
        assert!(css.contains(&want), "{want}");
    }
}

/// The "Not on" tile is a `div.stat`: only `button.stat` may react to the pointer.
#[test]
fn only_stat_buttons_react_to_hover() {
    let css = include_str!("../../assets/app.css");
    for line in css.lines().filter(|l| l.contains(":hover")) {
        let selectors = line
            .replace("button.stat", "")
            .replace(":where(button).stat", "");
        let bare = selectors
            .match_indices(".stat")
            .any(|(i, _)| !selectors[i + 5..].starts_with('-'));
        assert!(!bare, "{line}");
    }
}

#[test]
fn stylesheet_guards_motion_and_effect_gates() {
    let css = include_str!("../../assets/app.css");
    assert!(css.contains("@media (prefers-reduced-motion: reduce)"));
    assert!(css.contains("[data-motion=\"none\"]"));
    for token in ["glow", "scanlines", "ambient", "target"] {
        assert!(
            css.contains(&format!("[data-effects~=\"{token}\"]")),
            "{token}"
        );
    }
    assert!(css.contains("[data-layout=\"topbar\"]") && css.contains("[data-density=\"compact\"]"));
    for want in [
        "[data-layout=\"inset\"]",
        "[data-motion=\"fluid\"]",
        "[data-scheme=\"dark\"]",
        "[data-scheme=\"auto\"]",
        "(prefers-color-scheme: dark)",
        "[data-effects~=\"highlight\"]",
        "[data-effects~=\"vibrancy\"]",
        ".mini[data-layout=\"inset\"]",
        "[data-layout=\"rail\"]",
        ".mini[data-layout=\"rail\"]",
        "@supports ((-webkit-backdrop-filter",
    ] {
        assert!(css.contains(want), "{want}");
    }
    // the reduced-motion block must silence the new motion and the glide pill
    let rm = &css[css.find("@media (prefers-reduced-motion: reduce)").unwrap()..];
    assert!(rm.contains(".fx-glide") && rm.contains("data-motion"));
    assert!(rm.contains(".app[data-layout=\"rail\"] :is(.btn, .row)::after"));
    assert!(rm.contains(".app[data-layout=\"rail\"] .btn:active"));
    assert!(
        css.split("@media (forced-colors: active)")
            .skip(1)
            .any(|c| c
                .split("\n}\n")
                .next()
                .unwrap()
                .contains("[data-layout=\"rail\"]"))
    );
}

fn xbps_html(s: GuiState) -> String {
    render(s, full)
}

fn xbps_state(tab: crate::xbps::Tab) -> GuiState {
    use crate::xbps::{Loaded, XMsg, apply_x};
    let mut s = state();
    s.screen = crate::state::Screen::Xbps;
    s.xbps.tab = tab;
    apply_x(
        &mut s,
        XMsg::Loaded(Box::new(Loaded {
            status: Err("/x is not a void-packages checkout".into()),
            missing: vec!["git"],
            packages: vec!["foo".into(), "bar".into()],
            logs: vec![],
        })),
    );
    s
}

#[test]
fn xbps_nav_entry_and_every_tab_render() {
    use crate::xbps::Tab;
    for t in Tab::ALL {
        let h = xbps_html(xbps_state(t));
        assert!(h.contains("aria-label=\"xbps-src\""), "{t:?}: nav entry");
        assert!(h.contains("aria-label=\"xbps-src sections\""), "{t:?}");
        assert!(h.contains(t.label()), "{t:?}");
    }
}

#[test]
fn xbps_missing_repo_is_actionable() {
    let h = xbps_html(xbps_state(crate::xbps::Tab::Overview));
    assert!(h.contains("Clone void-packages here") && h.contains("Missing tools: git"));
    assert!(!h.contains("Bootstrap xbps-src"), "only for a usable repo");
}

#[test]
fn xbps_template_tab_warns_about_shell_code_and_lists_problems() {
    let h = xbps_html(xbps_state(crate::xbps::Tab::Template));
    assert!(h.contains("shell code") && h.contains("to fix") && h.contains("pkgname"));
    assert!(
        h.contains("Advanced") && !h.contains("go_import_path"),
        "collapsed"
    );
}

#[test]
fn xbps_build_view_has_a_log_region_state_and_cancel() {
    let mut s = xbps_state(crate::xbps::Tab::Build);
    s.xbps_build(Some("foo".into()));
    crate::xbps::apply_x(
        &mut s,
        crate::xbps::XMsg::Build(runkit_core::xbps_src::BuildEvent::Line("<b>hi</b>".into())),
    );
    let h = xbps_html(s);
    assert!(h.contains("role=\"log\"") && h.contains("preparing") && h.contains("Cancel build"));
    assert!(
        !h.contains("<b>hi") && (h.contains("&#60;b&#62;hi") || h.contains("&lt;b&gt;hi")),
        "output is escaped"
    );
}

#[test]
fn xbps_confirm_dialog_is_modal_with_a_safe_default() {
    let mut s = xbps_state(crate::xbps::Tab::Overview);
    s.xbps_ask(crate::xbps::XConfirm::Clone);
    let h = render(s, dialogs);
    assert!(h.contains("aria-modal=\"true\"") && h.contains("data-autofocus"));
    assert!(h.contains("Clone void-packages"));
}

fn snap_state() -> GuiState {
    use crate::snapshots::tests::LIST;
    let mut s = state();
    s.screen = crate::state::Screen::Snapshots;
    s.snaps.support = Some(runkit_core::snapshots::Support {
        rollback: true,
        boot_sync: true,
    });
    s.snaps.helper_ok = true;
    s.snaps
        .loaded(&runkit_core::snapshots::Action::List, Some(LIST))
        .unwrap();
    s
}

#[test]
fn snapshots_say_why_they_are_unavailable() {
    let mut s = snap_state();
    s.snaps.helper_ok = false;
    assert!(render(s, full).contains("runkit-snapshot-helper"));
    let mut s = snap_state();
    s.snaps.support = None;
    let h = render(s, full);
    assert!(h.contains("snapper is not set up") && !h.contains("Load the list"));
}

#[test]
fn snapshots_list_escapes_text_and_protects_important_ones() {
    let mut s = snap_state();
    s.snaps.selected = Some(8);
    let h = render(s, full);
    assert!(
        h.contains("&#60;b&#62;second") || h.contains("&lt;b&gt;second"),
        "{h}"
    );
    assert!(h.contains("Mark not important") && h.contains("before deleting it"));
    let mut s = snap_state();
    s.snaps.selected = Some(7);
    assert!(!render(s, full).contains("before deleting it"));
}

/// Delete asks first; running it opens the progress dialog and hands over exactly that snapshot.
#[test]
fn snapshot_delete_is_confirmed_and_a_failure_drops_the_list() {
    use runkit_core::helper::{HelperOutcome, HelperReport};
    use runkit_core::snapshots::Action;
    let mut s = snap_state();
    s.snaps.selected = Some(7);
    let e = s.snaps.current().unwrap().clone();
    s.snaps.confirm = Some(e.clone());
    assert!(s.modal_open());
    assert!(render(s, full).contains("Delete snapshot 7"));

    let mut s = snap_state();
    let a = Action::Delete(e.reference());
    s.snap_run(a.clone());
    assert_eq!(s.snaps.job, Some(a.clone()));
    assert!(s.running.is_some());
    s.snap_done(&a, HelperReport::new(HelperOutcome::Denied, "dismissed"));
    assert!(s.report.is_some() && s.snaps.list.is_some() && s.running.is_none());
    s.close_modal();
    s.snap_run(a.clone());
    s.snap_done(
        &a,
        HelperReport::new(HelperOutcome::Failed { step: 1 }, "changed"),
    );
    assert!(s.snaps.list.is_none(), "load it again");
}

#[test]
fn column_titles_are_buttons_and_say_the_order() {
    let mut s = state();
    s.set_filter(Filter::All);
    let html = render(s, full);
    assert_eq!(html.matches("class=\"th-sort\"").count(), 5);
    assert_eq!(html.matches("aria-sort=\"ascending\"").count(), 1);
    assert_eq!(html.matches("aria-sort=\"none\"").count(), 4);
    let mut s = state();
    s.set_filter(Filter::All);
    s.sort_by(crate::state::SortKey::Name);
    let html = render(s, full);
    assert!(html.contains("aria-sort=\"descending\""));
    let at = |n: &str| html.find(&format!("title=\"{n}\"")).expect(n);
    assert!(at("gamma") < at("beta") && at("beta") < at("alpha"));
}

#[test]
fn rows_have_labelled_check_boxes_and_protected_ones_are_off() {
    let mut s = state();
    let mut snap = (**s.snap.as_ref().unwrap()).clone();
    snap.services[0].protected = true;
    apply(&mut s, Event::Snapshot(std::sync::Arc::new(snap)));
    s.set_filter(Filter::All);
    let beta = id(&s, "beta");
    s.toggle_mark(&beta);
    let html = render(s, full);
    for name in ["alpha (system)", "beta (system)", "gamma (user)"] {
        assert!(
            html.contains(&format!("aria-label=\"Tick {name}\"")),
            "{name}"
        );
    }
    let box_of = |name: &str| {
        let at = html.find(&format!("aria-label=\"Tick {name}")).unwrap();
        let start = html[..at].rfind("<input").unwrap();
        &html[start..at + html[at..].find('>').unwrap()]
    };
    assert!(
        box_of("alpha").contains("disabled=true"),
        "{}",
        box_of("alpha")
    );
    assert!(!box_of("beta").contains("disabled=true"));
    assert!(
        box_of("beta").contains("checked=true"),
        "{}",
        box_of("beta")
    );
    assert!(html.contains("Actions for 1 ticked services"));
    assert!(html.contains("1 ticked: the actions go to all of them."));
}
