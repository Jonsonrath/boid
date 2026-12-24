//! Engine -> UI bridge: one forwarder thread turns the engine's blocking `std` receiver into a
//! futures stream the UI task can await, so the UI thread never blocks on the engine.

use std::io::{Read, Seek, SeekFrom};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use runkit_core::Event;
use runkit_core::xbps_src::{self as x, BuildEvent, Repo};

use crate::xbps::{InfoView, Job, LOG_VIEW_MAX, Loaded, XMsg};

/// Starts the forwarder. It ends when the engine reports `Stopped` or the UI side is dropped.
/// The returned receiver yields one `()` when the forwarder has exited (used to wait for shutdown).
pub fn forward(rx: Receiver<Event>) -> (UnboundedReceiver<Event>, Receiver<()>) {
    let (utx, urx) = unbounded();
    let (done_tx, done_rx): (Sender<()>, Receiver<()>) = channel();
    std::thread::Builder::new()
        .name("runkit-gui-fwd".into())
        .spawn(move || {
            while let Ok(ev) = rx.recv() {
                let stopped = matches!(ev, Event::Stopped);
                if utx.unbounded_send(ev).is_err() || stopped {
                    break;
                }
            }
            let _ = done_tx.send(());
        })
        .expect("cannot spawn the forwarder thread");
    (urx, done_rx)
}

/// The running xbps-src build, if any (one at a time); here so the window-close hook can reach it.
static RUNNING: Mutex<Option<x::Build>> = Mutex::new(None);

/// Cancels the running build (SIGINT to its process group, SIGKILL after a grace period).
pub fn cancel_build() {
    if let Ok(g) = RUNNING.lock()
        && let Some(b) = g.as_ref()
    {
        b.cancel();
    }
}

/// Runs a blocking xbps-src job on its own thread; the answers arrive on `bus`.
pub fn run_job(job: Job, bus: UnboundedSender<XMsg>) {
    if job == Job::Cancel {
        return cancel_build();
    }
    std::thread::Builder::new()
        .name("runkit-gui-xbps".into())
        .spawn(move || work(job, &bus))
        .expect("cannot spawn the xbps-src thread");
}

fn work(job: Job, bus: &UnboundedSender<XMsg>) {
    // The UI side being gone just means the window closed.
    let send = |m| {
        let _ = bus.unbounded_send(m);
    };
    match job {
        Job::Cancel => {}
        Job::Load { repo, logs } => {
            let r = Repo::open(&repo);
            let (status, packages) = match &r {
                Ok(r) => (Ok(r.local_status()), x::list_packages(r)),
                Err(e) => (Err(e.to_string()), vec![]),
            };
            send(XMsg::Loaded(Box::new(Loaded {
                status,
                missing: x::missing_tools(),
                packages,
                logs: x::list_logs(&logs),
            })));
        }
        Job::Info { repo, name } => {
            let r = Repo::open(&repo).map_err(|e| e.to_string());
            let info = r
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|r| x::read_info(r, &name).map_err(|e| e.to_string()));
            let binpkgs = match (&r, &info) {
                (Ok(r), Ok(i)) => x::find_binpkgs(r, &name, &i.version, &i.revision),
                _ => vec![],
            };
            send(XMsg::Info(Box::new(InfoView {
                name,
                info,
                binpkgs,
            })));
        }
        Job::Clone(dest) => send(XMsg::Cloned(
            x::clone_local(&dest).map_err(|e| e.to_string()),
        )),
        Job::Build { repo, logs, pkg } => {
            let started = Repo::open(&repo).and_then(|r| match &pkg {
                Some(p) => r.build(p, &logs),
                None => r.bootstrap(&logs),
            });
            let (build, rx) = match started {
                Ok(b) => b,
                Err(e) => return send(XMsg::Started(Err(e.to_string()))),
            };
            send(XMsg::Started(Ok(build.log.clone())));
            if let Ok(mut g) = RUNNING.lock() {
                *g = Some(build);
            }
            for ev in rx {
                let end = matches!(ev, BuildEvent::Finished { .. });
                send(XMsg::Build(ev));
                if end {
                    break;
                }
            }
            if let Ok(mut g) = RUNNING.lock() {
                *g = None;
            }
        }
        Job::ReadLog(path) => {
            // The end of the file: that is where the result and the failure are.
            let text = std::fs::File::open(&path)
                .and_then(|mut f| {
                    let len = f.metadata()?.len();
                    f.seek(SeekFrom::Start(len.saturating_sub(LOG_VIEW_MAX)))?;
                    let mut b = vec![];
                    f.take(LOG_VIEW_MAX).read_to_end(&mut b)?;
                    Ok(String::from_utf8_lossy(&b).into_owned())
                })
                .map_err(|e| e.to_string());
            send(XMsg::LogText { path, text });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const WAIT: Duration = Duration::from_secs(5);

    fn assert_send<T: Send>() {}

    #[test]
    fn event_is_send() {
        assert_send::<Event>();
        assert_send::<runkit_core::Request>();
    }

    #[test]
    fn events_arrive_in_order_and_stop_ends_the_thread() {
        let (tx, rx) = channel();
        let (mut urx, done) = forward(rx);
        tx.send(Event::Warning("a".into())).unwrap();
        tx.send(Event::Error("b".into())).unwrap();
        tx.send(Event::Stopped).unwrap();
        done.recv_timeout(WAIT).expect("forwarder exits on Stopped");
        assert!(matches!(urx.try_recv(), Ok(Event::Warning(w)) if w == "a"));
        assert!(matches!(urx.try_recv(), Ok(Event::Error(e)) if e == "b"));
        assert!(matches!(urx.try_recv(), Ok(Event::Stopped)));
    }

    #[test]
    fn forwarder_stops_when_the_ui_receiver_is_dropped() {
        let (tx, rx) = channel();
        let (urx, done) = forward(rx);
        drop(urx);
        tx.send(Event::Warning("x".into())).unwrap();
        done.recv_timeout(WAIT).expect("forwarder exits");
    }

    #[test]
    fn forwarder_stops_when_the_engine_sender_is_dropped() {
        let (tx, rx) = channel::<Event>();
        let (_urx, done) = forward(rx);
        drop(tx);
        done.recv_timeout(WAIT).expect("forwarder exits");
    }
}
