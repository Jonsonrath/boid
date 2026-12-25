//! The root component: wires the state signal, the engine event task, the global keyboard handler
//! and request sending. Rendering lives in `views`.

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use dioxus::prelude::*;
use futures_channel::mpsc::{UnboundedReceiver as EventStream, UnboundedSender, unbounded};
use futures_channel::oneshot;
use futures_util::StreamExt;
use runkit_core::helper::{self, HelperOutcome, HelperReport};
use runkit_core::{Config, Event, Paths, RealRunner, Request};

use crate::bridge;
use crate::keys::{Action, KeyIn, key_action};
use crate::prefs::Prefs;
use crate::state::{GuiState, Job, Screen, apply};
use crate::theme;
use crate::views;
use crate::xbps::{self, XMsg};

/// Focus the safe button of the open dialog, remembering where focus was.
const FOCUS_IN: &str = "window.__rkTrigger=window.__rkTrigger||document.activeElement;\
var b=document.querySelector('.dialog [data-autofocus]');if(b)b.focus({preventScroll:true});";
/// Give focus back to what opened the dialog (or the window root when that is gone).
const FOCUS_BACK: &str = "var t=window.__rkTrigger;window.__rkTrigger=null;\
if(t){(t.isConnected?t:document.querySelector('.app')).focus();}";
const SCROLL_ROW: &str = "var r=document.querySelector('.row[aria-selected=true]');\
if(r)r.scrollIntoView({block:'nearest'});";
const SCROLL_LOG: &str = "var l=document.getElementById('log');if(l)l.scrollTop=l.scrollHeight;";
/// Esc in a text box, Enter in the search: leave it and return to the keyboard map.
pub const LEAVE_INPUT: &str =
    "document.activeElement.blur();document.querySelector('.app').focus();";

/// What `main` hands to the app through the launch context.
#[derive(Clone)]
pub struct Launch {
    pub tx: Sender<Request>,
    /// Taken once by the event task.
    pub events: Arc<Mutex<Option<EventStream<Event>>>>,
    pub cfg: Config,
    pub paths: Paths,
    pub config_override: bool,
    pub prefs: Prefs,
    pub gui_prefs: PathBuf,
}

/// Runs a state change and sends the requests it returns. Provided as context: views call
/// `use_context::<Dispatch>().run(|s| s.request_op(op))`.
#[derive(Clone)]
pub struct Dispatch {
    tx: Sender<Request>,
    pub state: Signal<GuiState>,
    /// Answers of the xbps-src jobs (`bridge::run_job`); the receiver is taken once by the app task.
    bus: UnboundedSender<XMsg>,
    bus_rx: Arc<Mutex<Option<EventStream<XMsg>>>>,
}

impl Dispatch {
    pub fn new(tx: Sender<Request>, state: Signal<GuiState>) -> Dispatch {
        let (bus, rx) = unbounded();
        Dispatch {
            tx,
            state,
            bus,
            bus_rx: Arc::new(Mutex::new(Some(rx))),
        }
    }

    pub fn run(&self, f: impl FnOnce(&mut GuiState) -> Vec<Request>) {
        let mut state = self.state;
        let reqs = f(&mut state.write());
        let jobs = std::mem::take(&mut state.write().xbps.jobs);
        for j in jobs {
            bridge::run_job(j, self.bus.clone());
        }
        self.send(reqs);
    }

    fn send(&self, reqs: Vec<Request>) {
        let mut state = self.state;
        for r in reqs {
            if self.tx.send(r).is_err() {
                // The engine is gone: surface it once, the views show the banner.
                let mut s = state.write();
                if !s.stopped {
                    apply(&mut s, Event::Stopped);
                }
            }
        }
    }
}

/// Runs a helper on its own thread: pkexec blocks for as long as the authorisation dialog is up.
async fn run_helper(call: impl FnOnce() -> HelperReport + Send + 'static) -> HelperReport {
    let (tx, rx) = oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("runkit-gui-helper".into())
        .spawn(move || {
            let _ = tx.send(call());
        });
    if let Err(e) = spawned {
        return HelperReport::not_run(&format!("cannot start a thread: {e}"));
    }
    rx.await
        .unwrap_or_else(|_| HelperReport::new(HelperOutcome::Unknown, "the helper thread died"))
}

#[component]
pub fn App() -> Element {
    let launch = use_context::<Launch>();
    let state = use_signal(|| {
        let mut s = GuiState::new(
            launch.cfg.clone(),
            launch.paths.clone(),
            launch.config_override,
        );
        s.theme_active = launch.prefs.theme;
        s.mode_active = launch.prefs.mode;
        s.accent_active = launch.prefs.accent;
        s.theme_cursor = theme::THEMES
            .iter()
            .position(|t| t.id == s.theme_active)
            .unwrap_or(0);
        s.gui_prefs = Some(launch.gui_prefs.clone());
        s.xbps = xbps::XbpsState::new(
            launch.prefs.xbps_repo.clone(),
            std::env::var_os("RUNKIT_VOID_PACKAGES").map(PathBuf::from),
            &launch.paths.home,
        );
        s.helper_ok = helper::available(&launch.paths);
        s.snaps.helper_ok = helper::snapshots_available(&launch.paths);
        s
    });
    let dispatch = use_context_provider(|| Dispatch::new(launch.tx.clone(), state));

    let task = dispatch.clone();
    let events = launch.events.clone();
    use_coroutine(move |_rx: UnboundedReceiver<()>| {
        let (task, events) = (task.clone(), events.clone());
        async move {
            let Some(mut stream) = events.lock().ok().and_then(|mut g| g.take()) else {
                return;
            };
            while let Some(ev) = stream.next().await {
                task.run(|s| apply(s, ev));
            }
        }
    });

    let jobs = dispatch.clone();
    use_coroutine(move |_rx: UnboundedReceiver<()>| {
        let jobs = jobs.clone();
        async move {
            let Some(mut stream) = jobs.bus_rx.lock().ok().and_then(|mut g| g.take()) else {
                return;
            };
            while let Some(m) = stream.next().await {
                jobs.run(|s| {
                    xbps::apply_x(s, m);
                    vec![]
                });
            }
        }
    });

    let on_key = {
        let dispatch = dispatch.clone();
        move |e: KeyboardEvent| {
            let m = e.modifiers();
            let k = KeyIn {
                key: e.key(),
                ctrl: m.ctrl(),
                other_mod: m.alt() || m.meta(),
            };
            let Some(action) = key_action(&dispatch.state.read(), &k) else {
                return;
            };
            e.prevent_default();
            match action {
                Action::Quit => dioxus::desktop::window().close(),
                Action::FocusSearch => {
                    dispatch.run(|s| s.perform(action));
                    document::eval("document.getElementById('search').focus()");
                }
                Action::Blur => {
                    dispatch.run(|s| s.perform(action));
                    document::eval(LEAVE_INPUT);
                }
                _ => dispatch.run(|s| s.perform(action)),
            }
        }
    };

    let job = use_memo(move || {
        let s = state.read();
        s.job.is_some() || s.snaps.job.is_some()
    });
    let (helper_dispatch, paths) = (dispatch.clone(), launch.paths.clone());
    use_effect(move || {
        if !job() {
            return;
        }
        let mut state = helper_dispatch.state;
        let (services, snapshots) = {
            let mut s = state.write();
            (s.job.take(), s.snaps.job.take())
        };
        let (dispatch, paths) = (helper_dispatch.clone(), paths.clone());
        spawn(async move {
            if let Some(Job { ops, steps }) = services {
                let report =
                    run_helper(move || helper::run(&paths, &RealRunner, &ops, &steps)).await;
                dispatch.run(|s| s.helper_done(report));
            } else if let Some(action) = snapshots {
                let a = action.clone();
                let report =
                    run_helper(move || helper::run_snapshots(&paths, &RealRunner, &a)).await;
                dispatch.run(|s| {
                    s.snap_done(&action, report);
                    vec![]
                });
            }
        });
    });

    // Focus management lives in the webview: move focus into a dialog when one opens, return it
    // to the trigger when it closes, and keep the selected row visible.
    let modal = use_memo(move || state.read().dialog());
    use_effect(move || {
        document::eval(if modal() != 0 { FOCUS_IN } else { FOCUS_BACK });
    });
    let selected = use_memo(move || state.read().selected.clone());
    use_effect(move || {
        let _ = selected();
        document::eval(SCROLL_ROW);
    });
    let log_len = use_memo(move || {
        let s = state.read();
        match s.screen {
            Screen::Logs if s.logs.following => Some(s.logs.received),
            Screen::Xbps => s.xbps.build.as_ref().map(|b| b.received),
            _ => None,
        }
    });
    use_effect(move || {
        if log_len().is_some() {
            document::eval(SCROLL_LOG);
        }
    });

    let s = state.read();
    let t = s.theme();
    rsx! {
        div {
            class: "app no-detail",
            "data-theme": t.id,
            "data-layout": t.layout.as_attr(),
            "data-density": t.density.as_attr(),
            "data-motion": t.motion.as_attr(),
            "data-scheme": theme::scheme_attr(t, s.mode()),
            "data-effects": t.effects.attr(),
            style: theme::root_style(t, s.accent()),
            tabindex: "0",
            onmounted: move |e| async move {
                let _ = e.set_focus(true).await;
            },
            onkeydown: on_key,
            {views::body(&s, &dispatch)}
        }
    }
}
