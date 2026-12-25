//! System and user scans producing a `Snapshot` (see USER_SERVICES.md §3).
//! Nothing is executed; every path goes through `Paths`, symlinks are
//! resolved with `Paths::resolve` only, and files are stat-ed or read with `read_bounded`.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rustix::fs::{Access, access};

use crate::exec::Escalator;
use crate::model::{
    Enabled, Files, Link, RunState, Scope, Service, ServiceId, Snapshot, Unknown, is_protected,
};
use crate::outdated::{Proc, own_namespace, processes, processes_hidden, status_text};
use crate::paths::{Config, Dangling, Paths};
use crate::procstate::Supervisors;
use crate::status::{Probe, probe_ok, read_state};

/// Environment inputs, passed in so tests never touch the process environment.
#[derive(Debug, Clone, Default)]
struct Env {
    svdir: Option<String>,
    ssh_session: bool,
}

/// Scans system and user scopes. Nothing is executed; every path goes through
/// `Paths`. Static facts only: `problems` stays empty (the engine fills them via
/// `status::problems`), and `settling`/`status_as_of` are left for the engine's overlay merge.
/// `escalator` is stored as given (the engine passes `None` when `paths.root != "/"`).
pub fn scan(
    paths: &Paths,
    cfg: &Config,
    escalator: Option<Escalator>,
    generation: u64,
) -> Snapshot {
    let env = Env {
        svdir: std::env::var("SVDIR").ok(),
        ssh_session: std::env::var_os("SSH_CONNECTION").is_some_and(|v| !v.is_empty()),
    };
    scan_with(paths, cfg, escalator, generation, &env)
}

fn scan_with(
    paths: &Paths,
    cfg: &Config,
    escalator: Option<Escalator>,
    generation: u64,
    env: &Env,
) -> Snapshot {
    let procs = processes(paths); // the one /proc scan of a refresh
    let (mut services, active_runlevel, runlevels) = scan_system(paths, env, &procs);
    let (user_svdirs, user_rows) = scan_user(paths, cfg, env, &procs);
    services.extend(user_rows);
    Snapshot {
        services,
        active_runlevel,
        runlevels,
        user_svdirs,
        escalator,
        generation,
        taken_at: SystemTime::now(),
        procs_hidden: processes_hidden(paths),
    }
}

// ---- Filesystem helpers ------------------------------------------------------------------------

/// Non-dot entries of `dir`, sorted by name (non-UTF-8 names are lossy, so they fail
/// `validate_name` and are never operated on). Unreadable directories are empty.
fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut v: Vec<_> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (!n.starts_with('.')).then(|| (n, e.path()))
        })
        .collect();
    v.sort();
    v
}

/// Resolves `p` inside the root and returns its (symlink-free) path and metadata.
fn stat(paths: &Paths, p: &Path) -> Option<(PathBuf, Metadata)> {
    let r = paths.resolve(p).ok()?;
    let m = fs::symlink_metadata(&r).ok()?;
    Some((r, m))
}

fn exists(paths: &Paths, p: &Path) -> bool {
    stat(paths, p).is_some()
}

fn is_dir(paths: &Paths, p: &Path) -> bool {
    stat(paths, p).is_some_and(|(_, m)| m.is_dir())
}

/// Entries of a runlevel or svdir as [`Link`]s. Plain files are not services and are skipped.
fn links(paths: &Paths, dir: &Path) -> BTreeMap<String, Link> {
    entries(dir)
        .into_iter()
        .filter_map(|(name, p)| {
            let md = fs::symlink_metadata(&p).ok()?;
            let link = if md.file_type().is_symlink() {
                Link::Symlink {
                    target: fs::read_link(&p).ok()?,
                    dangling: paths.resolve(&p).is_err(),
                }
            } else if md.is_dir() {
                Link::Dir
            } else {
                return None;
            };
            Some((name, link))
        })
        .collect()
}

/// The unit directory a link leads to, if it is a live directory.
fn link_dir(paths: &Paths, base: &Path, name: &str, link: &Link) -> Option<PathBuf> {
    let p = base.join(name);
    match link {
        Link::Dir => Some(p),
        Link::Symlink {
            dangling: false, ..
        } => paths.resolve(&p).ok().filter(|r| is_dir(paths, r)),
        _ => None,
    }
}

struct Unit {
    available: bool,
    admin_down: bool,
    files: Files,
    /// Files root executes or sources (system scope only).
    exec_files: Vec<PathBuf>,
}

fn unit_facts(paths: &Paths, dir: &Path, want_exec: bool) -> Unit {
    let log = dir.join("log");
    let files = Files {
        log: exists(paths, &log.join("run")),
        check: exists(paths, &dir.join("check")),
        finish: exists(paths, &dir.join("finish")),
        control: is_dir(paths, &dir.join("control")),
        conf: exists(paths, &dir.join("conf")),
    };
    let mut exec_files = vec![];
    if want_exec {
        for base in [dir.to_path_buf(), log] {
            for f in ["run", "finish", "check", "conf"] {
                exec_files.push(base.join(f));
            }
            exec_files.extend(entries(&base.join("control")).into_iter().map(|e| e.1));
        }
        exec_files.retain(|p| exists(paths, p));
    }
    Unit {
        available: stat(paths, &dir.join("run"))
            .is_some_and(|(_, m)| m.is_file() && m.mode() & 0o111 != 0),
        admin_down: exists(paths, &dir.join("down")),
        files,
        exec_files,
    }
}

/// True when `p` (resolved) or any ancestor directory below the root is not owned by
/// `trusted_uid` or is group/world-writable. Unreadable metadata counts as untrusted.
fn path_untrusted(paths: &Paths, p: &Path, cache: &mut HashMap<PathBuf, bool>) -> bool {
    let Ok(resolved) = paths.resolve(p) else {
        return true;
    };
    resolved
        .ancestors()
        .take_while(|a| *a != paths.root)
        .any(|a| {
            *cache
                .entry(a.to_path_buf())
                .or_insert_with(|| match fs::symlink_metadata(a) {
                    Ok(m) => m.uid() != paths.trusted_uid || m.mode() & 0o022 != 0,
                    Err(_) => true,
                })
        })
}

fn untrusted_of(
    paths: &Paths,
    dir: &Path,
    exec_files: &[PathBuf],
    cache: &mut HashMap<PathBuf, bool>,
) -> Vec<PathBuf> {
    let dirs = [dir.to_path_buf(), dir.join("log"), dir.join("control")]
        .into_iter()
        .filter(|d| exists(paths, d));
    dirs.chain(exec_files.iter().cloned())
        .filter(|p| path_untrusted(paths, p, cache))
        .collect()
}

/// [`read_state`] of a `supervise/` directory, reached inside the root. The links of a runlevel are
/// absolute (`/etc/sv/NAME`): opening through them under `--root` would read the host's state.
fn state_in_root(paths: &Paths, supervise: &Path) -> RunState {
    match paths.resolve(supervise) {
        Ok(dir) => read_state(&dir),
        Err(Dangling::Io(io::ErrorKind::PermissionDenied)) => {
            RunState::Unknown(Unknown::NoPermission)
        }
        Err(Dangling::Io(k)) => RunState::Unknown(Unknown::Io(k)),
        Err(_) => RunState::Unsupervised,
    }
}

/// `access(supervise/control, W_OK)` (real uid) fails while a supervise entry exists.
fn needs_root(paths: &Paths, sup: &Path) -> bool {
    paths.resolve(sup).map_or_else(
        |_| fs::symlink_metadata(sup).is_ok(),
        |dir| access(dir.join("control"), Access::WRITE_OK).is_err(),
    )
}

// ---- System scope ------------------------------------------------------------------------------

fn scan_system(
    paths: &Paths,
    env: &Env,
    procs: &HashMap<u32, Proc>,
) -> (Vec<Service>, Option<String>, Vec<String>) {
    // Step 4: `/var/service` resolves to the active runlevel dir, or runit is not init.
    let active_dir = paths
        .resolve(&paths.var_service())
        .ok()
        .filter(|d| is_dir(paths, d));
    let active_rl = active_dir
        .as_ref()
        .and_then(|d| d.file_name()?.to_str().map(str::to_owned));

    // Step 2: real directories only; `current`, `previous` and `current.new` are symlinks.
    let runlevels: Vec<String> = entries(&paths.runsvdir_etc())
        .into_iter()
        .filter(|(_, p)| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .map(|(n, _)| n)
        .collect();

    // Step 3.
    let default_dir = paths.default_runlevel_dir();
    let default_links = links(paths, &default_dir);
    let active_links = active_dir.as_ref().map(|d| links(paths, d));
    let other: Vec<(&String, BTreeMap<String, Link>)> = runlevels
        .iter()
        .filter(|rl| *rl != "default" && Some(*rl) != active_rl.as_ref())
        .map(|rl| (rl, links(paths, &paths.runlevel_dir(rl))))
        .collect();

    // Steps 1 and 5: rows are the union of /etc/sv entries and every runlevel link.
    let etc: BTreeMap<String, PathBuf> = entries(&paths.etc_sv())
        .into_iter()
        .filter_map(|(n, p)| {
            let (r, m) = stat(paths, &p)?;
            m.is_dir().then_some((n, r))
        })
        .collect();
    let mut names: Vec<&String> = etc
        .keys()
        .chain(default_links.keys())
        .chain(active_links.iter().flat_map(BTreeMap::keys))
        .chain(other.iter().flat_map(|(_, l)| l.keys()))
        .collect();
    names.sort();
    names.dedup();

    let supervisors = active_dir
        .as_deref()
        .map(|d| Supervisors::new(paths, procs, d));
    // A unit that an active link of another name leads to is supervised under that name.
    let active_targets: HashMap<PathBuf, &String> = active_dir
        .iter()
        .zip(&active_links)
        .flat_map(|(d, l)| {
            l.iter()
                .filter_map(|(n, link)| Some((link_dir(paths, d, n, link)?, n)))
        })
        .collect();
    let mut cache = HashMap::new();
    let mut rows = Vec::with_capacity(names.len());
    for name in names {
        let absent = Link::Absent;
        let def = default_links.get(name).unwrap_or(&absent);
        let act = active_links
            .as_ref()
            .and_then(|l| l.get(name))
            .unwrap_or(&absent);
        let default_target = link_dir(paths, &default_dir, name, def);
        let active_target = active_dir
            .as_ref()
            .and_then(|d| link_dir(paths, d, name, act));
        let other_rls: Vec<String> = other
            .iter()
            .filter(|(_, l)| l.contains_key(name))
            .map(|(rl, _)| (*rl).clone())
            .collect();
        let other_target = other
            .iter()
            .find_map(|(rl, l)| link_dir(paths, &paths.runlevel_dir(rl), name, l.get(name)?));

        // What runsvdir really supervises wins: the active link's target, then /etc/sv/NAME.
        let dir = active_target
            .clone()
            .or_else(|| etc.get(name).cloned())
            .or(default_target)
            .or(other_target);
        let control_path = match (&active_target, &active_dir) {
            (Some(_), Some(ad)) => Some(ad.join(name)),
            _ => dir.clone(),
        };

        let unit = dir.as_deref().map(|d| unit_facts(paths, d, true));
        let has_log = unit.as_ref().is_some_and(|u| u.files.log);
        let id = ServiceId {
            scope: Scope::System,
            name: name.clone(),
        };
        let (run, log, root_needed) = if active_rl.is_none() {
            let no_runit = RunState::Unknown(Unknown::NoRunit);
            (no_runit.clone(), has_log.then_some(no_runit), false)
        } else if let Some(cp) = &control_path {
            // Step 8: a service in no active svdir may still have `supervise.NAME` under
            // /run/runit when its unit dir lost the `supervise` link; used as a read-only hint.
            let own = paths.resolve(cp).map(|d| d.join("supervise"));
            let alt = paths.run_runit().join(format!("supervise.{name}"));
            let sup = match own {
                Ok(own) if fs::symlink_metadata(&own).is_ok() => own,
                _ if fs::symlink_metadata(&alt).is_ok() => alt,
                _ => cp.join("supervise"),
            };
            let log = has_log.then(|| state_in_root(paths, &cp.join("log/supervise")));
            (state_in_root(paths, &sup), log, needs_root(paths, &sup))
        } else {
            (RunState::Unsupervised, None, false)
        };

        let in_tree = *act != Link::Absent;
        let hinted = supervisors.as_ref().is_some_and(|s| s.has(name))
            && (run == RunState::Unknown(Unknown::NoPermission)
                || (!in_tree && run == RunState::Unsupervised));
        let (mut run, mut log) = (run, log);
        let (mut from_proc, mut log_from_proc) = (false, false);
        let denied = RunState::Unknown(Unknown::NoPermission);
        let aliased =
            *act == Link::Absent && dir.as_ref().is_some_and(|d| active_targets.contains_key(d));
        if run == denied
            && !aliased
            && let Some(s) = &supervisors
            && let Some((main, logger)) = s.state(name, dir.as_deref())
        {
            (run, from_proc) = (main, true);
            if log.as_ref() == Some(&denied)
                && let Some(l) = logger
            {
                (log, log_from_proc) = (Some(l), true);
            }
        }
        let (exec_files, untrusted) = match (&dir, &unit) {
            (Some(d), Some(u)) => (
                u.exec_files.clone(),
                untrusted_of(paths, d, &u.exec_files, &mut cache),
            ),
            _ => (vec![], vec![]),
        };
        rows.push(Service {
            protected: is_protected(&id, env.ssh_session),
            id,
            dir,
            control_path,
            available: unit.as_ref().is_some_and(|u| u.available),
            enabled: Enabled {
                default_rl: def.clone(),
                active: act.clone(),
                user: Link::Absent,
                other: other_rls,
            },
            admin_down: unit.as_ref().is_some_and(|u| u.admin_down),
            files: unit.as_ref().map(|u| u.files).unwrap_or_default(),
            exec_files,
            untrusted,
            run,
            log,
            problems: vec![],
            needs_root: root_needed,
            supervisor_hint: hinted,
            from_proc,
            log_from_proc,
            infra: false,
            status_as_of: None,
            settling: false,
            description: None,
        });
    }
    (rows, active_rl, runlevels)
}

// ---- User scope --------------------------------------------------------------------------------

/// Candidate paths are absolute host paths; under a fixture root they are re-rooted.
fn under_root(paths: &Paths, p: &Path) -> PathBuf {
    if p.starts_with(&paths.root) {
        p.to_path_buf()
    } else {
        paths.at(&p.to_string_lossy())
    }
}

/// USER_SERVICES.md §3 steps 1-3: candidates, resolved, deduplicated; system locations and
/// directories not owned by the invoking uid are rejected.
fn user_candidates(paths: &Paths, cfg: &Config, env: &Env) -> Vec<PathBuf> {
    let mut cands: Vec<PathBuf> = vec![];
    if let Some(s) = env
        .svdir
        .as_deref()
        .map(Path::new)
        .filter(|p| p.is_absolute())
    {
        cands.push(under_root(paths, s));
    }
    cands.push(paths.home.join(".config/service"));
    cands.push(paths.home.join("service"));
    cands.extend(
        cfg.user_svdirs
            .iter()
            .filter(|p| p.is_absolute())
            .map(|p| under_root(paths, p)),
    );

    let system: Vec<PathBuf> = [
        paths.var_service(),
        paths.run_runit(),
        paths.runsvdir_etc(),
        paths.etc_sv(),
    ]
    .into_iter()
    .flat_map(|p| {
        let r = paths.resolve(&p).ok();
        [Some(p), r]
    })
    .flatten()
    .collect();
    let uid = rustix::process::getuid().as_raw();

    let mut out: Vec<PathBuf> = vec![];
    for raw in cands {
        let Some((resolved, md)) = stat(paths, &raw) else {
            continue;
        };
        let in_system = system
            .iter()
            .any(|s| raw.starts_with(s) || resolved.starts_with(s));
        if md.is_dir() && md.uid() == uid && !in_system && !out.contains(&resolved) {
            out.push(resolved);
        }
    }
    out
}

fn scan_user(
    paths: &Paths,
    cfg: &Config,
    env: &Env,
    procs: &HashMap<u32, Proc>,
) -> (Vec<(PathBuf, bool)>, Vec<Service>) {
    let mut dirs = vec![];
    let mut rows = vec![];
    for svdir in user_candidates(paths, cfg, env) {
        let mut live = false;
        for (name, link) in links(paths, &svdir) {
            let control = svdir.join(&name);
            let dir = link_dir(paths, &svdir, &name, &link);
            let unit = dir.as_deref().map(|d| unit_facts(paths, d, false));
            let sup = control.join("supervise");
            live |= paths
                .resolve(&sup)
                .is_ok_and(|d| probe_ok(&d) == Probe::Alive);
            let id = ServiceId {
                scope: Scope::User {
                    svdir: svdir.clone(),
                },
                name: name.clone(),
            };
            rows.push(Service {
                infra: name == "turnstile-ready",
                protected: is_protected(&id, env.ssh_session),
                id,
                dir,
                control_path: Some(control.clone()),
                available: unit.as_ref().is_some_and(|u| u.available),
                enabled: Enabled {
                    default_rl: Link::Absent,
                    active: Link::Absent,
                    user: link,
                    other: vec![],
                },
                admin_down: unit.as_ref().is_some_and(|u| u.admin_down),
                files: unit.as_ref().map(|u| u.files).unwrap_or_default(),
                exec_files: vec![],
                untrusted: vec![],
                run: state_in_root(paths, &sup),
                log: unit
                    .as_ref()
                    .filter(|u| u.files.log)
                    .map(|_| state_in_root(paths, &control.join("log/supervise"))),
                problems: vec![],
                needs_root: needs_root(paths, &sup),
                supervisor_hint: false,
                from_proc: false,
                log_from_proc: false,
                status_as_of: None,
                settling: false,
                description: None,
            });
        }
        live = live
            || procs.iter().any(|(&pid, p)| {
                p.scans(paths, &svdir) && status_text(paths, pid).is_some_and(|s| own_namespace(&s))
            });
        dirs.push((svdir, live));
    }
    (dirs, rows)
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use super::*;
    use crate::testkit::FixtureRoot;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn scan_env(fx: &FixtureRoot, svdir: Option<&str>) -> Snapshot {
        let p = fx.paths();
        let env = Env {
            svdir: svdir.map(str::to_owned),
            ssh_session: false,
        };
        scan_with(&p, &Config::defaults(&p.home), None, 7, &env)
    }

    fn scan_fx(fx: &FixtureRoot) -> Snapshot {
        scan_env(fx, None)
    }

    fn get<'a>(s: &'a Snapshot, name: &str) -> &'a Service {
        s.services
            .iter()
            .find(|x| x.id.name == name && x.id.scope == Scope::System)
            .unwrap_or_else(|| panic!("no system row {name}"))
    }

    fn user<'a>(s: &'a Snapshot, name: &str) -> &'a Service {
        s.services
            .iter()
            .find(|x| x.id.name == name && matches!(x.id.scope, Scope::User { .. }))
            .unwrap_or_else(|| panic!("no user row {name}"))
    }

    fn fixture(name: &str) -> Vec<u8> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/status");
        fs::read(dir.join(format!("{name}.bin"))).unwrap()
    }

    fn is_root() -> bool {
        rustix::process::getuid().is_root()
    }

    /// The links of a runlevel are absolute, so under `--root` the OS would follow them to the
    /// host. `host` stands for the running system: the same absolute path exists there and in the
    /// root, with different states.
    #[test]
    fn states_are_read_below_the_root_behind_absolute_links() {
        let mut host = FixtureRoot::new();
        host.available("a")
            .supervisor_alive("a")
            .status("a", &fixture("running"))
            .log_supervisor_alive("a")
            .log_status("a", &fixture("running"));
        let unit = host.root().join("etc/sv/a");
        let mut fx = FixtureRoot::new();
        fx.active_runlevel("default");
        symlink(&unit, fx.root().join("etc/runit/runsvdir/default/a")).unwrap();
        let copy = fx.paths().at(unit.to_str().unwrap());
        fs::create_dir_all(copy.join("log/supervise")).unwrap();
        for f in ["run", "log/run"] {
            fs::write(copy.join(f), "#!/bin/sh\n").unwrap();
        }

        // nothing supervises the copy inside the root
        let s = scan_fx(&fx);
        let a = get(&s, "a");
        assert_eq!(a.run, RunState::Unsupervised);
        assert_eq!(a.log, Some(RunState::Unsupervised));

        // and its own supervisor is found there
        let _main = live_fifo(&copy.join("supervise"));
        let _log = live_fifo(&copy.join("log/supervise"));
        fs::write(copy.join("supervise/status"), fixture("down-cmd")).unwrap();
        fs::write(copy.join("log/supervise/status"), fixture("down-cmd")).unwrap();
        let s = scan_fx(&fx);
        let a = get(&s, "a");
        assert!(matches!(a.run, RunState::Down { .. }), "{:?}", a.run);
        assert!(matches!(a.log, Some(RunState::Down { .. })), "{:?}", a.log);
    }

    fn user_unit(svdir: &Path, name: &str) {
        let d = svdir.join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("run"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(d.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A `supervise/ok` FIFO with a held read end; keep the returned fd alive.
    fn live_fifo(sup: &Path) -> rustix::fd::OwnedFd {
        use rustix::fs::{CWD, FileType, Mode, OFlags, mknodat, open};
        fs::create_dir_all(sup).unwrap();
        mknodat(
            CWD,
            sup.join("ok"),
            FileType::Fifo,
            Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        open(
            sup.join("ok"),
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap()
    }

    /// `runsvdir` (pid 2) scanning the default runlevel, with the given boot time.
    fn proc_tree(fx: &mut FixtureRoot) {
        fx.active_runlevel("default").process(
            2,
            1,
            0,
            'S',
            10,
            "runsvdir -P /etc/runit/runsvdir/default",
        );
        fs::write(fx.root().join("proc/stat"), "btime 1000\n").unwrap();
    }

    /// An enabled service whose `supervise/` this user may not open.
    fn hidden(fx: &mut FixtureRoot, name: &str) {
        fx.available(name).supervisor_alive(name);
        // relative: the OS, not `Paths`, follows the link when `supervise/ok` is opened
        let rl = fx.root().join("etc/runit/runsvdir/default");
        symlink(format!("../../../sv/{name}"), rl.join(name)).unwrap();
        fx.no_perm(name);
    }

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs)
    }

    #[test]
    fn unreadable_status_is_filled_from_proc() {
        let mut fx = FixtureRoot::new();
        proc_tree(&mut fx);
        for n in ["sshd", "cron", "faked", "orphan"] {
            hidden(&mut fx, n);
        }
        fx.log_run("sshd");
        fs::write(
            fx.root().join("etc/sv/sshd/run"),
            "#!/bin/sh\nexec sshd -D\n",
        )
        .unwrap();
        fs::write(
            fx.root().join("etc/sv/sshd/log/run"),
            "#!/bin/sh\nexec vlogger -t sshd\n",
        )
        .unwrap();
        fx.log_supervisor_alive("sshd");
        fs::write(fx.root().join("etc/sv/sshd/log/supervise/.denied"), "").unwrap();
        fx.process(10, 2, 0, 'S', 100, "runsv sshd")
            .process(11, 10, 0, 'S', 200, "vlogger -t sshd")
            .process(12, 10, 0, 'T', 500, "sshd -D")
            .process(13, 10, 0, 'Z', 500, "sshd -D")
            // older than its runsv: that pid belonged to another process before
            .process(14, 10, 0, 'S', 50, "sshd -D")
            .process(20, 2, 0, 'S', 100, "runsv cron")
            // a user's own runsvdir and runsv, and a root runsv nobody's runsvdir started
            .process(
                30,
                1,
                1000,
                'S',
                10,
                "runsvdir -P /etc/runit/runsvdir/default",
            )
            .process(31, 30, 1000, 'S', 20, "runsv faked")
            .process(32, 31, 1000, 'S', 30, "faked")
            .process(40, 1, 0, 'S', 20, "runsv orphan");
        let s = scan_fx(&fx);
        let sshd = get(&s, "sshd");
        assert!(sshd.from_proc);
        assert_eq!(
            sshd.run,
            RunState::Running {
                pid: 12,
                since: at(1005),
                paused: true,
                want_up: false,
                got_term: false
            }
        );
        assert_eq!(sshd.log.as_ref().and_then(RunState::pid), Some(11));
        let cron = get(&s, "cron");
        assert!(matches!(cron.run, RunState::Down { .. }) && cron.run.since().is_none());
        assert!(cron.supervisor_hint && cron.log.is_none());
        // the fake one does not count
        assert_eq!(get(&s, "faked").run, RunState::Unsupervised);
        let orphan = get(&s, "orphan");
        assert_eq!(orphan.run, RunState::Unknown(Unknown::NoPermission));
        assert!(!orphan.from_proc);
    }

    #[test]
    fn without_a_visible_runsvdir_the_state_stays_unknown() {
        // hidepid: no process of root is listed
        let mut fx = FixtureRoot::new();
        fx.active_runlevel("default");
        hidden(&mut fx, "sshd");
        let s = scan_fx(&fx);
        assert_eq!(
            get(&s, "sshd").run,
            RunState::Unknown(Unknown::NoPermission)
        );
    }

    #[test]
    fn target_of_a_renamed_link_is_not_called_unsupervised() {
        let mut fx = FixtureRoot::new();
        proc_tree(&mut fx);
        hidden(&mut fx, "real");
        let rl = fx.root().join("etc/runit/runsvdir/default");
        fs::rename(rl.join("real"), rl.join("alias")).unwrap();
        fx.process(10, 2, 0, 'S', 100, "runsv alias")
            .process(11, 10, 0, 'S', 200, "sleep 1");
        let s = scan_fx(&fx);
        assert_eq!(get(&s, "alias").run.pid(), Some(11));
        assert_eq!(
            get(&s, "real").run,
            RunState::Unknown(Unknown::NoPermission)
        );
    }

    #[test]
    fn processes_of_a_nested_pid_namespace_are_not_the_hosts() {
        // a container's root runsvdir with the same path; two NSpid values, or none at all
        for nspid in ["5 1", ""] {
            let mut fx = FixtureRoot::new();
            proc_tree(&mut fx);
            hidden(&mut fx, "sshd");
            fx.process(5, 1, 0, 'S', 10, "runsvdir -P /etc/runit/runsvdir/default")
                .process(6, 5, 0, 'S', 20, "runsv sshd")
                .process(7, 6, 0, 'S', 30, "sleep 1000")
                .nspid(5, nspid)
                .nspid(6, nspid)
                .nspid(7, nspid);
            let s = scan_fx(&fx);
            assert_eq!(get(&s, "sshd").run, RunState::Unsupervised, "{nspid:?}");
            assert!(!get(&s, "sshd").supervisor_hint);
        }
    }

    #[test]
    fn a_child_that_cannot_be_read_is_never_stopped() {
        let mut fx = FixtureRoot::new();
        proc_tree(&mut fx);
        for n in ["long", "broken", "nameless"] {
            hidden(&mut fx, n);
        }
        // a command line longer than what is read
        let huge = format!("sleep {}", "x".repeat(70 * 1024));
        fx.process(10, 2, 0, 'S', 100, "runsv long")
            .process(11, 10, 0, 'S', 200, &huge)
            .process(20, 2, 0, 'S', 100, "runsv broken")
            .process(21, 20, 0, 'S', 200, "sleep 1");
        let s = scan_fx(&fx);
        assert_eq!(get(&s, "long").run.pid(), Some(11));
        // no runsv of that name: a plain "no supervisor"
        assert_eq!(get(&s, "nameless").run, RunState::Unsupervised);

        // a directory in place of the file: reading it fails
        let unreadable = |fx: &FixtureRoot, pid: u32| {
            let f = fx.root().join(format!("proc/{pid}/cmdline"));
            fs::remove_file(&f).unwrap();
            fs::create_dir(f).unwrap();
        };
        unreadable(&fx, 21);
        let s = scan_fx(&fx);
        assert_eq!(
            get(&s, "broken").run,
            RunState::Unknown(Unknown::NoPermission)
        );
        // a runsv that cannot be read could be anyone's: nothing is called unsupervised
        unreadable(&fx, 20);
        let s = scan_fx(&fx);
        for n in ["broken", "nameless"] {
            assert_eq!(
                get(&s, n).run,
                RunState::Unknown(Unknown::NoPermission),
                "{n}"
            );
        }
        assert_eq!(get(&s, "long").run.pid(), Some(11));
    }

    #[test]
    fn only_runsv_own_scripts_are_told_by_their_arguments() {
        let mut fx = FixtureRoot::new();
        proc_tree(&mut fx);
        for n in ["args", "finishing", "script"] {
            hidden(&mut fx, n);
        }
        fx.process(10, 2, 0, 'S', 100, "runsv args")
            .process(11, 10, 0, 'S', 200, "sleep control/x ./finish")
            .process(20, 2, 0, 'S', 100, "runsv finishing")
            .process(21, 20, 0, 'S', 200, "/bin/sh ./finish -1 15")
            // runsv runs `control/u` before `run`: nothing of the service runs yet
            .process(30, 2, 0, 'S', 100, "runsv script")
            .process(31, 30, 0, 'S', 200, "/bin/sh control/u");
        let s = scan_fx(&fx);
        assert!(matches!(
            get(&s, "args").run,
            RunState::Running { pid: 11, .. }
        ));
        assert!(matches!(
            get(&s, "finishing").run,
            RunState::Finishing { pid: 21, .. }
        ));
        assert!(matches!(get(&s, "script").run, RunState::Down { .. }));
    }

    #[test]
    fn enabling_a_system_service_raises_the_system_count_by_one() {
        use crate::model::Filter;
        let mut fx = FixtureRoot::new();
        fx.available("sshd")
            .link("sshd", "default")
            .active_runlevel("default");
        fx.available("docker");
        let count = |f: Filter| {
            let s = scan_fx(&fx);
            s.services.iter().filter(|r| f.matches(r)).count()
        };
        let before = (count(Filter::SystemEnabled), count(Filter::UserEnabled));
        // what `Enable` does for a system service: a link in the default runlevel
        let rl = fx.root().join("etc/runit/runsvdir/default");
        symlink("/etc/sv/docker", rl.join("docker")).unwrap();
        assert_eq!(count(Filter::SystemEnabled), before.0 + 1);
        assert_eq!(count(Filter::UserEnabled), before.1);
    }

    #[test]
    fn default_is_active() {
        let mut fx = FixtureRoot::new();
        fx.available("sshd")
            .link("sshd", "default")
            .active_runlevel("default");
        fx.available("cron");
        let s = scan_fx(&fx);
        assert_eq!(s.active_runlevel.as_deref(), Some("default"));
        assert_eq!(s.runlevels, ["default"]);
        assert_eq!((s.generation, s.escalator.clone()), (7, None));
        let sshd = get(&s, "sshd");
        assert!(matches!(
            sshd.enabled.default_rl,
            Link::Symlink {
                dangling: false,
                ..
            }
        ));
        assert_eq!(sshd.enabled.active, sshd.enabled.default_rl);
        assert!(sshd.enabled.other.is_empty() && sshd.available);
        assert_eq!(sshd.run, RunState::Unsupervised);
        assert!(sshd.problems.is_empty() && !sshd.needs_root && !sshd.infra);
        let cron = get(&s, "cron");
        assert_eq!(cron.enabled.active, Link::Absent);
        assert_eq!(cron.control_path, cron.dir);
    }

    #[test]
    fn single_active_lists_other_runlevels() {
        let mut fx = FixtureRoot::new();
        fx.available("sshd")
            .link("sshd", "default")
            .link("sshd", "other");
        fx.available("rescue").link("rescue", "single");
        fx.active_runlevel("single");
        let s = scan_fx(&fx);
        assert_eq!(s.active_runlevel.as_deref(), Some("single"));
        assert_eq!(s.runlevels, ["default", "other", "single"]);
        let sshd = get(&s, "sshd");
        assert_eq!(sshd.enabled.active, Link::Absent);
        assert!(matches!(sshd.enabled.default_rl, Link::Symlink { .. }));
        assert_eq!(sshd.enabled.other, ["other"]);
        let rescue = get(&s, "rescue");
        assert!(matches!(rescue.enabled.active, Link::Symlink { .. }));
        assert_eq!(rescue.enabled.default_rl, Link::Absent);
        let want = fx.root().join("etc/runit/runsvdir/single/rescue");
        assert_eq!(rescue.control_path.as_deref(), Some(want.as_path()));
    }

    #[test]
    fn dangling_and_real_dir_entries() {
        let mut fx = FixtureRoot::new();
        fx.dangling("gone", "default")
            .real_dir_entry("local", "default");
        fx.active_runlevel("default");
        let s = scan_fx(&fx);
        let gone = get(&s, "gone");
        assert!(matches!(
            gone.enabled.active,
            Link::Symlink { dangling: true, .. }
        ));
        assert_eq!(gone.dir, None);
        assert_eq!(gone.run, RunState::Unsupervised);
        let local = get(&s, "local");
        assert_eq!(local.enabled.active, Link::Dir);
        assert!(local.available);
        assert_eq!(local.dir, local.control_path);
        assert!(
            local
                .dir
                .as_ref()
                .unwrap()
                .ends_with("runsvdir/default/local")
        );
    }

    #[test]
    fn symlink_escaping_root_is_dangling() {
        let mut fx = FixtureRoot::new();
        fx.active_runlevel("default");
        let rl = fx.root().join("etc/runit/runsvdir/default");
        symlink("../../../../../../../../etc", rl.join("esc")).unwrap();
        let s = scan_fx(&fx);
        assert!(matches!(
            get(&s, "esc").enabled.active,
            Link::Symlink { dangling: true, .. }
        ));
    }

    #[test]
    fn previous_and_current_new_are_not_runlevels() {
        let mut fx = FixtureRoot::new();
        fx.available("a")
            .link("a", "default")
            .active_runlevel("default");
        let rd = fx.root().join("etc/runit/runsvdir");
        for l in ["current", "previous", "current.new"] {
            symlink("/etc/runit/runsvdir/default", rd.join(l)).unwrap();
        }
        let s = scan_fx(&fx);
        assert_eq!(s.runlevels, ["default"]);
    }

    #[test]
    fn missing_var_service_is_no_runit() {
        let mut fx = FixtureRoot::new();
        fx.available("a").log_run("a").link("a", "default");
        let s = scan_fx(&fx);
        assert_eq!(s.active_runlevel, None);
        let a = get(&s, "a");
        assert_eq!(a.run, RunState::Unknown(Unknown::NoRunit));
        assert_eq!(a.log, Some(RunState::Unknown(Unknown::NoRunit)));
        assert!(!a.needs_root && a.enabled.active == Link::Absent);
        assert!(matches!(a.enabled.default_rl, Link::Symlink { .. }));
    }

    #[test]
    fn dot_names_and_plain_files_are_skipped() {
        let mut fx = FixtureRoot::new();
        fx.available("a").active_runlevel("default");
        fs::create_dir(fx.root().join("etc/sv/.hidden")).unwrap();
        fs::write(fx.root().join("etc/sv/README"), "x").unwrap();
        let s = scan_fx(&fx);
        let names: Vec<_> = s.services.iter().map(|x| x.id.name.as_str()).collect();
        assert_eq!(names, ["a"]);
    }

    #[test]
    fn unit_files_status_and_log() {
        let mut fx = FixtureRoot::new();
        fx.available("web")
            .log_run("web")
            .down_file("web")
            .link("web", "default");
        fx.active_runlevel("default")
            .supervise_symlink_to_run("web")
            .supervisor_alive("web");
        fx.log_supervisor_alive("web");
        let svc = fx.root().join("etc/sv/web");
        fs::write(svc.join("check"), "").unwrap();
        fs::create_dir(svc.join("control")).unwrap();
        fs::write(svc.join("control/t"), "").unwrap();
        let s = scan_fx(&fx);
        let w = get(&s, "web");
        assert!(w.admin_down);
        assert_eq!(
            w.files,
            Files {
                log: true,
                check: true,
                finish: false,
                control: true,
                conf: false
            }
        );
        assert!(w.log.is_some());
        assert_ne!(w.run, RunState::Unsupervised);
        let names: Vec<_> = w
            .exec_files
            .iter()
            .map(|p| p.strip_prefix(&svc).unwrap().to_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["run", "check", "control/t", "log/run"]);
    }

    #[test]
    fn invalid_name_is_a_row_that_fails_validation() {
        let mut fx = FixtureRoot::new();
        fx.active_runlevel("default");
        fs::create_dir(fx.root().join("etc/sv/bad name\u{1b}x")).unwrap();
        let s = scan_fx(&fx);
        let row = &s.services[0];
        assert!(!crate::model::validate_name(&row.id.name));
        assert!(row.dir.is_some());
    }

    #[test]
    fn link_name_differs_from_target_uses_link_path() {
        let mut fx = FixtureRoot::new();
        fx.available("real").active_runlevel("default");
        let rl = fx.root().join("etc/runit/runsvdir/default");
        symlink("/etc/sv/real", rl.join("alias")).unwrap();
        let s = scan_fx(&fx);
        let alias = get(&s, "alias");
        assert_eq!(alias.dir, Some(fx.root().join("etc/sv/real")));
        assert_eq!(alias.control_path, Some(rl.join("alias")));
        let real = get(&s, "real");
        assert_eq!(real.enabled.active, Link::Absent);
        assert_eq!(real.control_path, real.dir);
    }

    #[test]
    fn target_outside_etc_sv_is_listed_with_resolved_dir() {
        let mut fx = FixtureRoot::new();
        fx.active_runlevel("default");
        let ext = fx.root().join("opt/ext");
        fs::create_dir_all(&ext).unwrap();
        fs::write(ext.join("run"), "").unwrap();
        fs::set_permissions(ext.join("run"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("/opt/ext", fx.root().join("etc/runit/runsvdir/default/ext")).unwrap();
        let s = scan_fx(&fx);
        let e = get(&s, "ext");
        assert_eq!(e.dir, Some(ext));
        assert!(e.available);
    }

    #[test]
    fn supervise_log_entries_never_make_rows() {
        let mut fx = FixtureRoot::new();
        fx.available("a")
            .link("a", "default")
            .active_runlevel("default");
        for d in ["supervise.a", "supervise.a-log", "supervise.ghost"] {
            fs::create_dir_all(fx.root().join("run/runit").join(d)).unwrap();
        }
        let s = scan_fx(&fx);
        let names: Vec<_> = s.services.iter().map(|x| x.id.name.as_str()).collect();
        assert_eq!(names, ["a"]);
    }

    #[test]
    fn run_runit_supervise_is_a_fallback_for_unlinked_units() {
        let mut fx = FixtureRoot::new();
        fx.available("o").active_runlevel("default");
        let _reader = live_fifo(&fx.root().join("run/runit/supervise.o"));
        let s = scan_fx(&fx);
        // Supervised but in no active svdir: status::problems turns this into Orphaned.
        assert!(!matches!(get(&s, "o").run, RunState::Unsupervised));
        assert_eq!(get(&s, "o").enabled.active, Link::Absent);
    }

    #[test]
    fn proc_hint_and_orphan() {
        if is_root() {
            return;
        }
        let mut fx = FixtureRoot::new();
        fx.available("sshd")
            .link("sshd", "default")
            .active_runlevel("default");
        fx.available("stray");
        fx.supervise_symlink_to_run("sshd")
            .supervisor_alive("sshd")
            .no_perm("sshd");
        fx.supervise_symlink_to_run("stray").no_perm("stray");
        fx.proc_runsv("sshd", 0)
            .proc_runsv("stray", 0)
            .proc_runsv("other", 0);
        fx.proc_runsv("nobody-run", 1000);
        let s = scan_fx(&fx);
        let sshd = get(&s, "sshd");
        assert_eq!(sshd.run, RunState::Unknown(Unknown::NoPermission));
        assert!(sshd.supervisor_hint);
        let stray = get(&s, "stray");
        assert!(stray.supervisor_hint && stray.enabled.active == Link::Absent);
        assert!(
            s.services
                .iter()
                .all(|x| x.id.name != "other" && x.id.name != "nobody-run")
        );
    }

    #[test]
    fn proc_hint_ignores_non_root_runsv() {
        let mut fx = FixtureRoot::new();
        fx.available("a")
            .link("a", "default")
            .active_runlevel("default");
        fx.proc_runsv("a", 1000);
        let s = scan_fx(&fx);
        assert!(!get(&s, "a").supervisor_hint);
    }

    #[test]
    fn untrusted_exec_file_is_flagged() {
        let mut fx = FixtureRoot::new();
        fx.available("bad")
            .available("good")
            .writable_by_group("bad");
        fx.active_runlevel("default");
        let s = scan_fx(&fx);
        let run = fx.root().join("etc/sv/bad/run");
        assert_eq!(get(&s, "bad").untrusted, [run]);
        assert!(get(&s, "good").untrusted.is_empty());
    }

    #[test]
    fn untrusted_covers_dirs_children_and_foreign_owner() {
        let mut fx = FixtureRoot::new();
        fx.available("d").log_run("d").active_runlevel("default");
        let dir = fx.root().join("etc/sv/d");
        fs::set_permissions(dir.join("log"), fs::Permissions::from_mode(0o777)).unwrap();
        let s = scan_fx(&fx);
        let d = get(&s, "d");
        assert!(d.untrusted.contains(&dir.join("log")));
        assert!(
            d.untrusted.contains(&dir.join("log/run")),
            "children of a bad dir"
        );
        assert!(!d.untrusted.contains(&dir.join("run")));

        // A different trusted uid makes everything untrusted.
        let mut p = fx.paths();
        p.trusted_uid = p.trusted_uid.wrapping_add(1);
        let s = scan_with(&p, &Config::defaults(&p.home), None, 1, &Env::default());
        assert!(get(&s, "d").untrusted.contains(&dir.join("run")));
    }

    #[test]
    fn untrusted_follows_symlinked_files() {
        let mut fx = FixtureRoot::new();
        fx.available("l").active_runlevel("default");
        let svc = fx.root().join("etc/sv/l");
        let shared = fx.root().join("opt/shared");
        fs::create_dir_all(&shared).unwrap();
        fs::write(shared.join("finish"), "").unwrap();
        fs::set_permissions(shared.join("finish"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("/opt/shared/finish", svc.join("finish")).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o775)).unwrap();
        let s = scan_fx(&fx);
        assert_eq!(get(&s, "l").untrusted, [svc.join("finish")]);
    }

    #[test]
    fn needs_root_uses_access() {
        if is_root() {
            return;
        }
        let mut fx = FixtureRoot::new();
        for n in ["rw", "ro", "none"] {
            fx.available(n).link(n, "default");
        }
        fx.active_runlevel("default");
        fx.supervise_symlink_to_run("rw")
            .supervise_symlink_to_run("ro");
        for n in ["rw", "ro"] {
            fs::write(
                fx.root().join(format!("run/runit/supervise.{n}/control")),
                "",
            )
            .unwrap();
        }
        let c = fx.root().join("run/runit/supervise.ro/control");
        fs::set_permissions(c, fs::Permissions::from_mode(0o400)).unwrap();
        let s = scan_fx(&fx);
        assert!(!get(&s, "rw").needs_root);
        assert!(get(&s, "ro").needs_root);
        assert!(
            !get(&s, "none").needs_root,
            "no supervise entry: nothing to write"
        );
    }

    #[test]
    fn protected_flags_follow_ssh_session() {
        let mut fx = FixtureRoot::new();
        for n in ["sshd", "dbus", "agetty-tty1"] {
            fx.available(n);
        }
        fx.active_runlevel("default");
        let p = fx.paths();
        let cfg = Config::defaults(&p.home);
        let on = Env {
            svdir: None,
            ssh_session: true,
        };
        let s = scan_with(&p, &cfg, None, 1, &on);
        assert!(get(&s, "sshd").protected && get(&s, "dbus").protected);
        assert!(get(&s, "agetty-tty1").protected);
        let s = scan_with(&p, &cfg, None, 1, &Env::default());
        assert!(!get(&s, "sshd").protected && get(&s, "dbus").protected);
    }

    #[test]
    fn user_scope_basics_and_turnstile_infra() {
        let mut fx = FixtureRoot::new();
        let sv = fx.user_svdir();
        user_unit(&sv, "mine");
        user_unit(&sv, "turnstile-ready");
        fs::create_dir_all(fx.root().join("home/user/avail/linked")).unwrap();
        fs::write(fx.root().join("home/user/avail/linked/run"), "").unwrap();
        symlink("/home/user/avail/linked", sv.join("linked")).unwrap();
        symlink("/nowhere", sv.join("dead")).unwrap();
        let s = scan_fx(&fx);
        let resolved = fx.paths().resolve(&sv).unwrap();
        assert_eq!(s.user_svdirs, [(resolved.clone(), false)]);
        let mine = user(&s, "mine");
        assert_eq!(
            mine.id.scope,
            Scope::User {
                svdir: resolved.clone()
            }
        );
        assert_eq!(mine.enabled.user, Link::Dir);
        assert_eq!(mine.control_path, Some(resolved.join("mine")));
        assert!(mine.available && mine.untrusted.is_empty() && mine.exec_files.is_empty());
        assert_eq!(mine.run, RunState::Unsupervised);
        let ts = user(&s, "turnstile-ready");
        assert!(ts.infra && ts.protected && !mine.infra && !mine.protected);
        let linked = user(&s, "linked");
        assert!(matches!(
            linked.enabled.user,
            Link::Symlink {
                dangling: false,
                ..
            }
        ));
        assert!(!linked.available, "run without an exec bit");
        assert_eq!(linked.dir, Some(fx.root().join("home/user/avail/linked")));
        let dead = user(&s, "dead");
        assert!(matches!(
            dead.enabled.user,
            Link::Symlink { dangling: true, .. }
        ));
        assert_eq!(dead.dir, None);
    }

    #[test]
    fn user_svdir_is_live_when_a_supervisor_answers() {
        let mut fx = FixtureRoot::new();
        let sv = fx.user_svdir();
        user_unit(&sv, "x");
        let _reader = live_fifo(&sv.join("x/supervise"));
        let s = scan_fx(&fx);
        assert!(s.user_svdirs[0].1);
        assert_ne!(user(&s, "x").run, RunState::Unsupervised);
    }

    #[test]
    fn empty_user_svdir_is_live_when_runsvdir_runs_for_it() {
        let mut fx = FixtureRoot::new();
        fx.user_svdir();
        let proc = fx.root().join("proc/90");
        std::fs::create_dir_all(&proc).unwrap();
        let stat = format!("90 (runsvdir) S 80 {}9000 0 0\n", "0 ".repeat(17));
        std::fs::write(proc.join("stat"), stat).unwrap();
        std::fs::write(proc.join("status"), "NSpid:\t90\n").unwrap();
        for (dir, live) in [("service", false), (".config/service", true)] {
            let cmdline = format!("runsvdir\0-P\0/home/user/{dir}\0");
            std::fs::write(proc.join("cmdline"), cmdline).unwrap();
            assert_eq!(scan_fx(&fx).user_svdirs[0].1, live, "{dir}");
        }
    }

    #[test]
    fn svdir_pointing_at_system_dirs_is_rejected() {
        let mut fx = FixtureRoot::new();
        fx.available("a")
            .link("a", "default")
            .active_runlevel("default");
        for bad in [
            "/var/service",
            "/etc/runit/runsvdir/default",
            "/etc/sv",
            "/run/runit",
        ] {
            let s = scan_env(&fx, Some(bad));
            assert!(s.user_svdirs.is_empty(), "{bad} must be rejected");
            assert!(s.services.iter().all(|x| x.id.scope == Scope::System));
        }
        // Config candidates are subject to the same rule.
        let p = fx.paths();
        let mut cfg = Config::defaults(&p.home);
        cfg.user_svdirs = vec![PathBuf::from("/var/service")];
        let s = scan_with(&p, &cfg, None, 1, &Env::default());
        assert!(s.user_svdirs.is_empty());
    }

    #[test]
    fn relative_svdir_is_ignored_and_svdir_dedups() {
        let mut fx = FixtureRoot::new();
        let sv = fx.user_svdir();
        user_unit(&sv, "x");
        let home_sv = sv.to_str().unwrap().to_owned();
        for env in [Some("relative/dir"), Some(home_sv.as_str()), None] {
            let s = scan_env(&fx, env);
            assert_eq!(s.user_svdirs.len(), 1, "{env:?}");
            assert_eq!(s.services.len(), 1);
        }
        // `~/service` as a link to the same directory also dedups.
        symlink(&sv, fx.root().join("home/user/service")).unwrap();
        let s = scan_env(&fx, Some(home_sv.as_str()));
        assert_eq!(s.user_svdirs.len(), 1);
    }

    #[test]
    fn candidate_order_and_config_svdirs() {
        let mut fx = FixtureRoot::new();
        let a = fx.user_svdir();
        user_unit(&a, "x");
        let b = fx.root().join("home/user/service");
        user_unit(&b, "y");
        let c = fx.root().join("home/user/extra");
        user_unit(&c, "z");
        let p = fx.paths();
        let mut cfg = Config::defaults(&p.home);
        cfg.user_svdirs = vec![c.clone(), fx.root().join("home/user/missing")];
        let s = scan_with(&p, &cfg, None, 1, &Env::default());
        let dirs: Vec<_> = s.user_svdirs.iter().map(|d| d.0.clone()).collect();
        assert_eq!(dirs, [a, b, c]);
        assert_eq!(s.services.len(), 3);
    }

    #[test]
    fn escalator_is_stored_as_given() {
        let fx = FixtureRoot::new();
        let p = fx.paths();
        let esc = Escalator {
            kind: crate::exec::EscKind::Sudo,
            path: PathBuf::from("/usr/bin/sudo"),
        };
        let s = scan_with(
            &p,
            &Config::defaults(&p.home),
            Some(esc.clone()),
            3,
            &Env::default(),
        );
        assert_eq!(s.escalator, Some(esc));
        assert_eq!(s.generation, 3);
    }

    #[test]
    fn fifo_in_place_of_run_does_not_hang_or_count_as_available() {
        let mut fx = FixtureRoot::new();
        fx.available("f")
            .active_runlevel("default")
            .fifo_instead_of("f", "run");
        let s = scan_fx(&fx);
        assert!(!get(&s, "f").available);
    }
}
