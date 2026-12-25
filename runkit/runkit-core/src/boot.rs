//! When each supervised service started after boot, from the world-readable `/proc/PID/stat`.
//! A service that was restarted since shows the start of its current process.

use std::collections::BTreeMap;

use crate::outdated::{USER_HZ, processes, processes_hidden, supervised};
use crate::paths::Paths;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Boot {
    /// Seconds from kernel start until `runsvdir` began to start services; `None` without runit.
    pub supervision: Option<f64>,
    /// Service and the seconds from kernel start until its process started, earliest first.
    pub services: Vec<(String, f64)>,
    /// `/proc` hides other users' processes: the times above would be wrong or missing.
    pub hidden: bool,
}

pub fn boot(paths: &Paths) -> Boot {
    if processes_hidden(paths) {
        return Boot {
            hidden: true,
            ..Boot::default()
        };
    }
    let seconds = |ticks: i64| ticks as f64 / USER_HZ as f64;
    let procs = processes(paths);
    let mut first: BTreeMap<&str, i64> = BTreeMap::new();
    // svlogd is the logger next to a service, not the service
    for (name, _, p) in supervised(&procs).filter(|(_, _, p)| !p.is("svlogd")) {
        let t = first.entry(name).or_insert(p.ticks);
        *t = p.ticks.min(*t);
    }
    let mut services: Vec<(String, f64)> = first
        .into_iter()
        .map(|(n, t)| (n.to_owned(), seconds(t)))
        .collect();
    services.sort_by(|a, b| a.1.total_cmp(&b.1));
    Boot {
        // per-user runsvdir processes start later
        supervision: procs
            .values()
            .filter(|p| p.is("runsvdir"))
            .map(|p| p.ticks)
            .min()
            .map(seconds),
        services,
        hidden: false,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn put(root: &Path, pid: u32, parent: u32, cmdline: &str, ticks: i64) {
        let d = root.join("proc").join(pid.to_string());
        fs::create_dir_all(&d).unwrap();
        let zeros = "0 ".repeat(17);
        fs::write(
            d.join("stat"),
            format!("{pid} (x) S {parent} {zeros}{ticks} 0 0\n"),
        )
        .unwrap();
        fs::write(d.join("cmdline"), cmdline).unwrap();
    }

    #[test]
    fn services_in_start_order_without_loggers() {
        let d = tempfile::tempdir().unwrap();
        let paths = Paths::with_env(d.path(), Some("/home/user"), None, None);
        assert_eq!(boot(&paths), Boot::default());
        let r = d.path();
        put(r, 5, 1, "runsvdir\0-P\0/run/runit\0", 400);
        put(r, 90, 80, "runsvdir\0/home/user/service\0", 9000);
        put(r, 10, 5, "runsv\0sshd\0", 401);
        put(r, 11, 5, "runsv\0dbus\0", 401);
        put(r, 20, 10, "svlogd\0-tt\0", 402);
        put(r, 21, 10, "/usr/bin/sshd\0-D\0", 650);
        put(r, 22, 11, "dbus-daemon\0--system\0", 410);
        let b = boot(&paths);
        assert_eq!(b.supervision, Some(4.0));
        assert_eq!(b.services, [("dbus".into(), 4.1), ("sshd".into(), 6.5)]);
    }
}
