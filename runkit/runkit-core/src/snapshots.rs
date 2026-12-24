//! Btrfs snapshots through `snapper` (optional: only where snapper has a config for `/`).
//!
//! `/.snapshots` belongs to root, so every action, listing included, is a reviewed script for
//! [`crate::run_privileged`] with [`crate::exec::ScriptKind::Snapshots`]. What the script prints
//! after `done` comes back as `ScriptReport::overlay`: the fresh list as JSON, or the raw output
//! of a comparison. Rolling back needs a distribution tool that knows the subvolume layout
//! (`/usr/local/sbin/void-rollback`); without it the action is not offered.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::is_valid_nonce;
use crate::ops::{PlanError, Script, preamble, random_nonce};
use crate::paths::Paths;

/// Longest description accepted for a snapshot.
pub const DESCRIPTION_MAX: usize = 100;
/// Lines of a file comparison sent back; a full system upgrade can touch tens of thousands.
pub const FILES_MAX: usize = 5000;

pub const SNAPPER: &str = "/usr/bin/snapper";
pub const CONFIG: &str = "/etc/snapper/configs/root";
const ROLLBACK: &str = "/usr/local/sbin/void-rollback";
pub const BOOT_SYNC: &str = "/usr/local/sbin/void-boot-sync";
/// `PATH` for the distribution tools, which call each other and tools from `sbin`.
pub const TOOL_PATH: &str = "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// What this system offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Support {
    /// `void-rollback` is installed.
    pub rollback: bool,
    /// `void-boot-sync` is installed: the boot menu lists snapshots and is refreshed after changes.
    pub boot_sync: bool,
}

/// `None` when snapper or its config for `/` is missing.
pub fn detect(paths: &Paths) -> Option<Support> {
    let file = |p: &str| paths.at(p).is_file();
    (file(SNAPPER) && file(CONFIG)).then(|| Support {
        rollback: file(ROLLBACK),
        boot_sync: file(BOOT_SYNC),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Single,
    Pre,
    Post,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub number: u32,
    pub kind: Kind,
    /// The `pre` snapshot a `post` one belongs to.
    pub pre: Option<u32>,
    /// `YYYY-MM-DD HH:MM:SS`, local time.
    pub date: String,
    /// Raw text from snapper: pass it through `display_safe` before showing it.
    pub description: String,
    /// Cleanup algorithm; empty = snapper never deletes it by itself.
    pub cleanup: String,
    pub important: bool,
}

/// The snapshot an action is about, as the user saw it. The script refuses when number and date
/// no longer belong together: snapper reuses the highest number after a delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ref {
    pub number: u32,
    pub date: String,
}

impl Entry {
    pub fn reference(&self) -> Ref {
        Ref {
            number: self.number,
            date: self.date.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    List,
    Create {
        description: String,
        important: bool,
    },
    Describe {
        at: Ref,
        description: String,
    },
    SetImportant {
        at: Ref,
        important: bool,
    },
    Delete(Ref),
    /// Packages in the snapshot compared with the running system.
    Packages(Ref),
    /// Files changed since the snapshot.
    Files(Ref),
    Rollback(Ref),
}

impl Action {
    /// Changes nothing on the system.
    pub fn read_only(&self) -> bool {
        matches!(self, Action::List | Action::Packages(_) | Action::Files(_))
    }

    /// The number, date and description are of the only forms snapper is ever given.
    pub fn check(&self) -> Result<(), String> {
        if let Some(at) = self.at().filter(|a| a.number == 0 || !is_date(&a.date)) {
            return Err(format!("not a snapshot: {}", at.number));
        }
        match self {
            Action::Create { description, .. } | Action::Describe { description, .. } => {
                check_description(description)
            }
            _ => Ok(()),
        }
    }

    pub fn at(&self) -> Option<&Ref> {
        match self {
            Action::List | Action::Create { .. } => None,
            Action::Describe { at, .. } | Action::SetImportant { at, .. } => Some(at),
            Action::Delete(at)
            | Action::Packages(at)
            | Action::Files(at)
            | Action::Rollback(at) => Some(at),
        }
    }

    /// What the user reads in the dialog and the report.
    pub fn title(&self) -> String {
        let n = self.at().map_or(0, |a| a.number);
        match self {
            Action::List => "list snapshots".into(),
            Action::Create { important, .. } if *important => "create important snapshot".into(),
            Action::Create { .. } => "create snapshot".into(),
            Action::Describe { .. } => format!("change description of snapshot {n}"),
            Action::SetImportant { important, .. } if *important => {
                format!("mark snapshot {n} important")
            }
            Action::SetImportant { .. } => format!("mark snapshot {n} not important"),
            Action::Delete(_) => format!("delete snapshot {n}"),
            Action::Packages(_) => format!("compare packages with snapshot {n}"),
            Action::Files(_) => format!("compare files with snapshot {n}"),
            Action::Rollback(_) => format!("roll back to snapshot {n}"),
        }
    }
}

/// Checks a description: printable text without the characters that could end or alter the single
/// quotes it is written in (`'`), or that snapper's XML and boot menu titles handle badly.
pub fn check_description(s: &str) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err("the description is empty".into());
    }
    if s.starts_with('-') {
        return Err("the description cannot start with a dash".into());
    }
    if s.chars().count() > DESCRIPTION_MAX {
        return Err(format!(
            "the description is longer than {DESCRIPTION_MAX} characters"
        ));
    }
    match s
        .chars()
        .find(|c| !(c.is_alphanumeric() || " .,:;_+-/()#=@".contains(*c)))
    {
        Some(c) => Err(format!("the description cannot contain {c:?}")),
        None => Ok(()),
    }
}

/// `YYYY-MM-DD HH:MM:SS`, the only form written into a script.
fn is_date(s: &str) -> bool {
    s.len() == 19
        && s.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b' ',
            13 | 16 => b == b':',
            _ => b.is_ascii_digit(),
        })
}

/// Renders the script for `action`. Only fixed text, numbers, checked dates and checked
/// descriptions are written into it.
pub fn script(action: &Action, support: Support, paths: &Paths) -> Result<Script, PlanError> {
    let bad = |m: String| PlanError::NotAvailable(m);
    let nonce = random_nonce();
    debug_assert!(is_valid_nonce(&nonce));
    let title = action.title();
    let sn = format!("{SNAPPER} --no-dbus -c root");
    let mut t = preamble(&nonce, paths)?;
    let _ = writeln!(t, "\necho \"@@runkit $N step 1 {title}\"");
    let _ = writeln!(
        t,
        "trusted {SNAPPER} && trusted {CONFIG} || fail 1 untrusted"
    );
    if let Some(at) = action.at() {
        if at.number == 0 || !is_date(&at.date) {
            return Err(bad(format!("snapshot {}", at.number)));
        }
        let _ = writeln!(
            t,
            "# still the snapshot that was shown? (snapper can reuse a number)\n\
             {SNAPPER} --no-dbus --iso --csvout -c root list --columns number,date </dev/null | grep -qxF '{},{}' || fail 1 changed",
            at.number, at.date
        );
    }
    let text = |d: &str| check_description(d).map_err(bad);
    let flag = |i: bool| if i { "important=yes" } else { "important=" };
    match action {
        Action::List | Action::Packages(_) | Action::Files(_) => {}
        Action::Create {
            description,
            important,
        } => {
            text(description)?;
            let extra = if *important { " -u important=yes" } else { "" };
            let _ = writeln!(
                t,
                "{sn} create -t single -c number{extra} -d '{description}' </dev/null || fail 1 $?"
            );
        }
        Action::Describe { at, description } => {
            text(description)?;
            let _ = writeln!(
                t,
                "{sn} modify -d '{description}' {} </dev/null || fail 1 $?",
                at.number
            );
        }
        Action::SetImportant { at, important } => {
            let _ = writeln!(
                t,
                "{sn} modify -u {} {} </dev/null || fail 1 $?",
                flag(*important),
                at.number
            );
        }
        Action::Delete(at) => {
            let _ = writeln!(t, "{sn} delete {} </dev/null || fail 1 $?", at.number);
        }
        Action::Rollback(at) => {
            if !support.rollback {
                return Err(bad("void-rollback".into()));
            }
            let _ = writeln!(t, "trusted {ROLLBACK} || fail 1 untrusted");
            let _ = writeln!(
                t,
                "/usr/bin/env {TOOL_PATH} {ROLLBACK} {} --yes </dev/null 2>&1 || fail 1 $?",
                at.number
            );
        }
    }
    // The rollback tool refreshes the boot menu itself, for the restored root.
    let menu = !action.read_only() && !matches!(action, Action::Rollback(_));
    if menu && support.boot_sync {
        let _ = writeln!(
            t,
            "# boot menu entries for snapshots; the snapshot itself is already done\n\
             if trusted {BOOT_SYNC}; then /usr/bin/env {TOOL_PATH} {BOOT_SYNC} -q </dev/null 2>&1 || warn 1 bootmenu; else warn 1 bootmenu; fi"
        );
    }
    match action {
        Action::Packages(at) => {
            let _ = writeln!(
                t,
                "S=/.snapshots/{}/snapshot\n\
                 old=$(/usr/bin/xbps-query -r $S -l </dev/null) && new=$(/usr/bin/xbps-query -l </dev/null) || fail 1 $?\n\
                 echo \"@@runkit $N done\"\n\
                 echo \"$old\" | sed 's/^/< /'\n\
                 echo \"$new\" | sed 's/^/> /'",
                at.number
            );
        }
        Action::Files(at) => {
            let _ = writeln!(
                t,
                "out=$({sn} status {}..0 </dev/null) || fail 1 $?\n\
                 echo \"@@runkit $N done\"\n\
                 echo \"$out\" | head -n {FILES_MAX}",
                at.number
            );
        }
        // Every other action ends with the fresh list, so the screen needs no second prompt.
        _ => {
            let _ = writeln!(
                t,
                "echo \"@@runkit $N done\"\n\
                 {SNAPPER} --no-dbus --iso --jsonout -c root list --disable-used-space </dev/null"
            );
        }
    }
    Ok(Script {
        text: t,
        nonce,
        steps: vec![title],
        actions: vec![], // the GUI sends the action itself to runkit-snapshot-helper
    })
}

/// Parses `snapper --jsonout list`, newest first. Number 0 (the running system) is left out.
pub fn parse_list(json: &str) -> Result<Vec<Entry>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("cannot read snapper's list: {e}"))?;
    let rows = v
        .get("root")
        .and_then(|r| r.as_array())
        .ok_or("snapper's list has no entry for the config \"root\"")?;
    let mut out = Vec::new();
    for r in rows {
        let num = |k: &str| {
            r.get(k)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
        };
        let text = |k: &str| {
            r.get(k)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let number = num("number").ok_or("a snapshot in snapper's list has no number")?;
        if number == 0 {
            continue;
        }
        out.push(Entry {
            number,
            kind: match text("type").as_str() {
                "pre" => Kind::Pre,
                "post" => Kind::Post,
                _ => Kind::Single,
            },
            pre: num("pre-number"),
            date: text("date"),
            description: text("description"),
            cleanup: text("cleanup"),
            important: r
                .get("userdata")
                .and_then(|u| u.get("important"))
                .and_then(serde_json::Value::as_str)
                == Some("yes"),
        });
    }
    out.sort_by_key(|e| std::cmp::Reverse(e.number));
    Ok(out)
}

/// How one package differs between a snapshot and the running system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageChange {
    /// Not in the snapshot.
    Added { name: String, version: String },
    /// Only in the snapshot.
    Removed { name: String, version: String },
    Changed {
        name: String,
        from: String,
        to: String,
    },
}

/// Compares the two `xbps-query -l` listings (`< ` = snapshot, `> ` = now), sorted by name.
pub fn parse_packages(text: &str) -> Vec<PackageChange> {
    let mut all: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
    for line in text.lines() {
        // `< ii name-1.2_3  description`
        let mut w = line.split_whitespace();
        let (Some(side), Some(_state), Some(pkgver)) = (w.next(), w.next(), w.next()) else {
            continue;
        };
        let Some((name, version)) = pkgver.rsplit_once('-') else {
            continue;
        };
        let e = all.entry(name.to_owned()).or_default();
        match side {
            "<" => e.0 = Some(version.to_owned()),
            ">" => e.1 = Some(version.to_owned()),
            _ => {}
        }
    }
    all.into_iter()
        .filter_map(|(name, pair)| match pair {
            (None, Some(version)) => Some(PackageChange::Added { name, version }),
            (Some(version), None) => Some(PackageChange::Removed { name, version }),
            (Some(from), Some(to)) if from != to => Some(PackageChange::Changed { name, from, to }),
            _ => None,
        })
        .collect()
}

/// Whether the running root is a booted snapshot (`subvol=/@snapshots/N/snapshot`): changes made
/// now are lost or impossible until a rollback. Reads `/proc/self/mountinfo`.
pub fn booted_snapshot(paths: &Paths) -> Option<u32> {
    let f = paths.proc().join("self/mountinfo");
    let text = crate::paths::read_bounded(Path::new(&f), 1 << 20).ok()?;
    booted_from(&String::from_utf8_lossy(&text))
}

fn booted_from(mountinfo: &str) -> Option<u32> {
    // fields: id parent major:minor root mountpoint ...
    let root = mountinfo.lines().rev().find_map(|l| {
        let f: Vec<&str> = l.split(' ').collect();
        (f.get(4) == Some(&"/")).then(|| f[3].to_owned())
    })?;
    let mut parts = root.rsplit('/');
    (parts.next() == Some("snapshot"))
        .then(|| parts.next()?.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const FULL: Support = Support {
        rollback: true,
        boot_sync: true,
    };

    fn paths() -> Paths {
        Paths::with_env(
            Path::new("/tmp/runkit-test-root"),
            Some("/home/user"),
            None,
            None,
        )
    }

    fn at(number: u32) -> Ref {
        Ref {
            number,
            date: "2026-12-21 23:40:11".into(),
        }
    }

    fn every_action() -> Vec<Action> {
        vec![
            Action::List,
            Action::Create {
                description: "before the big change (test)".into(),
                important: true,
            },
            Action::Describe {
                at: at(3),
                description: "pour l été".into(),
            },
            Action::SetImportant {
                at: at(3),
                important: false,
            },
            Action::Delete(at(3)),
            Action::Packages(at(3)),
            Action::Files(at(3)),
            Action::Rollback(at(3)),
        ]
    }

    #[test]
    fn every_script_is_valid_shell_with_its_nonce_and_done_marker() {
        for a in every_action() {
            let s = script(&a, FULL, &paths()).unwrap();
            let ok = Command::new("/bin/sh")
                .args(["-n", "-c", &s.text])
                .status()
                .unwrap()
                .success();
            assert!(ok, "{a:?}\n{}", s.text);
            assert_eq!(s.steps.len(), 1);
            assert!(s.text.contains(&format!("N={}", s.nonce)));
            assert_eq!(s.text.matches("$N done\"").count(), 1, "{a:?}");
        }
    }

    #[test]
    fn actions_on_a_snapshot_check_it_is_still_the_same_one() {
        for a in every_action() {
            let s = script(&a, FULL, &paths()).unwrap().text;
            let guard = s.find("'3,2026-12-21 23:40:11' || fail 1 changed");
            assert_eq!(guard.is_some(), a.at().is_some(), "{a:?}");
            for verb in ["-c root delete ", "-c root modify ", ROLLBACK] {
                if let (Some(g), Some(v)) = (guard, s.find(verb)) {
                    assert!(g < v, "{a:?}: the check comes first");
                }
            }
        }
    }

    #[test]
    fn read_only_actions_change_nothing() {
        for a in every_action().iter().filter(|a| a.read_only()) {
            let s = script(a, FULL, &paths()).unwrap().text;
            for verb in [" create ", " modify ", " delete ", ROLLBACK, BOOT_SYNC] {
                assert!(!s.contains(verb), "{a:?} contains {verb}");
            }
        }
    }

    #[test]
    fn unsafe_input_never_reaches_a_script() {
        for d in [
            "",
            "  ",
            "-rf",
            "a'b",
            "a\"b",
            "$(id)",
            "`id`",
            "a\nb",
            "a\\b",
            "a<b",
            "\u{1b}[31m",
        ] {
            assert!(check_description(d).is_err(), "{d:?}");
            let a = Action::Create {
                description: d.into(),
                important: false,
            };
            assert!(script(&a, FULL, &paths()).is_err(), "{d:?}");
        }
        assert!(check_description(&"x".repeat(DESCRIPTION_MAX + 1)).is_err());
        assert!(check_description("Avant la mise à jour: où (v2.1)").is_ok());
        for r in [
            at(0),
            Ref {
                number: 3,
                date: "'; reboot; '".into(),
            },
            Ref {
                number: 3,
                date: String::new(),
            },
        ] {
            assert!(script(&Action::Delete(r), FULL, &paths()).is_err());
        }
    }

    #[test]
    fn rollback_needs_the_distribution_tool() {
        let none = Support {
            rollback: false,
            boot_sync: false,
        };
        assert!(script(&Action::Rollback(at(3)), none, &paths()).is_err());
        let s = script(&Action::Delete(at(3)), none, &paths()).unwrap().text;
        assert!(!s.contains(BOOT_SYNC));
    }

    #[test]
    fn detection_needs_snapper_and_its_config() {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::with_env(d.path(), Some("/home/user"), None, None);
        assert_eq!(detect(&p), None);
        let put = |f: &str| {
            let f = p.at(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        };
        put(SNAPPER);
        assert_eq!(detect(&p), None);
        put(CONFIG);
        assert!(detect(&p).is_some_and(|s| !s.rollback && !s.boot_sync));
        put(ROLLBACK);
        put(BOOT_SYNC);
        assert_eq!(detect(&p), Some(FULL));
    }

    #[test]
    fn list_is_newest_first_without_the_running_system() {
        let json = r#"{"root": [
          {"number": 0, "type": "single", "pre-number": null, "date": "", "cleanup": "", "description": "current", "userdata": null},
          {"number": 1, "type": "single", "pre-number": null, "date": "2026-12-21 23:40:11", "cleanup": "number", "description": "installer baseline", "userdata": {"important": "yes"}},
          {"number": 2, "type": "pre", "pre-number": null, "date": "2026-12-22 08:00:00", "cleanup": "number", "description": "xbps-install -Su", "userdata": {"important": "yes"}},
          {"number": 3, "type": "post", "pre-number": 2, "date": "2026-12-22 08:05:00", "cleanup": "", "description": "", "userdata": null}
        ]}"#;
        let l = parse_list(json).unwrap();
        assert_eq!(l.iter().map(|e| e.number).collect::<Vec<_>>(), [3, 2, 1]);
        assert_eq!(
            (l[0].kind, l[0].pre, l[0].important),
            (Kind::Post, Some(2), false)
        );
        assert!(l[2].important && l[2].description == "installer baseline");
        for bad in ["", "{}", "[]", r#"{"root": [{}]}"#] {
            assert!(parse_list(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn packages_are_compared_by_name() {
        let text = "< ii bash-5.2_1  shell\n< ii gtk+3-3.24_1 x\n< ii old-tool-1.0_1 x\n\
                    > ii bash-5.3_1  shell\n> ii gtk+3-3.24_1 x\n> ii new-tool-2.0_1 x\n";
        assert_eq!(
            parse_packages(text),
            [
                PackageChange::Changed {
                    name: "bash".into(),
                    from: "5.2_1".into(),
                    to: "5.3_1".into()
                },
                PackageChange::Added {
                    name: "new-tool".into(),
                    version: "2.0_1".into()
                },
                PackageChange::Removed {
                    name: "old-tool".into(),
                    version: "1.0_1".into()
                },
            ]
        );
    }

    #[test]
    fn a_booted_snapshot_is_recognised() {
        let line = |root: &str| {
            format!(
                "22 1 0:20 {root} / rw - btrfs /dev/mapper/root rw\n30 22 0:5 / /proc rw - proc proc rw\n"
            )
        };
        assert_eq!(booted_from(&line("/@snapshots/12/snapshot")), Some(12));
        assert_eq!(booted_from(&line("/@")), None);
        assert_eq!(booted_from(""), None);
    }
}
