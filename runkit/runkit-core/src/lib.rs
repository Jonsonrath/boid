//! `runkit-core`: the synchronous core of runkit, a runit service manager for Void Linux.
//!
//! No UI, no async runtime, no shell for unprivileged work. Frontends (`runkit-tui`,
//! `runkit-gui`) use only this public API. See
//! `docs/ARCHITECTURE.md` and `docs/SECURITY.md`.

pub mod boot;
mod describe;
pub mod discovery;
pub mod engine;
pub mod exec;
pub mod files;
#[cfg(all(test, feature = "testkit"))]
mod fuzz;
pub mod helper;
pub mod logs;
pub mod model;
pub mod new_service;
pub mod ops;
pub mod outdated;
pub mod paths;
mod procstate;
#[cfg(feature = "testkit")]
pub mod random;
pub mod snapshots;
pub mod status;
mod syslog;
#[cfg(feature = "testkit")]
pub mod testkit;
pub mod xbps_src;

/// Application name, used for config, state and audit directories.
pub const APP: &str = "runkit";

pub use engine::{Engine, Event, Inspect, PLAN_TTL, Request, spawn};
pub use exec::{
    Cmd, CommandRunner, EscKind, Escalator, Outcome, Output, RealRunner, ScriptReport,
    run_privileged,
};
pub use files::{FileEntry, FileKind, FileView};
pub use logs::{Cursor, LogOrigin, LogPage, LogPager, LogPos, LogSource, empty_note, older_page};
pub use model::*;
pub use ops::{
    DirectStep, Operation, Plan, PlanError, Script, Target, describe_step, op_name, plan,
    plan_error_text, target_name,
};
pub use paths::{Config, Dangling, Paths, parse_dirs, parse_poll, read_bounded};
pub use status::{History, Probe, RawStatus, Sample};
