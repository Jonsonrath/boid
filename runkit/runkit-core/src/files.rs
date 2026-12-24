//! Read-only view of a service directory's files for the config viewer.
//!
//! Only a fixed set of relative names is ever opened, never through a symlink that leaves the
//! service directory, never executed. Text is read with [`read_bounded`] and made display-safe.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::model::{display_safe, display_safe_text, validate_name};
use crate::paths::{Paths, read_bounded};

/// Largest file shown; a bigger one is reported as an error, not truncated.
pub const FILE_MAX: usize = 64 * 1024;
/// At most this many `control/*` entries are listed.
const CONTROL_MAX: usize = 64;
/// Fixed names (relative to the service dir) that may be read; `control/<name>` is also allowed.
const FIXED: [&str; 9] = [
    "run",
    "finish",
    "check",
    "conf",
    "down",
    "log/run",
    "log/finish",
    "log/check",
    "log/conf",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileKind {
    File,
    Dir,
    /// `target` is display-safe; `inside` = it resolves within the same service dir.
    Symlink {
        target: String,
        inside: bool,
    },
    Other,
}

/// Metadata of one file (from `lstat`: a symlink is described, not followed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub rel: String,
    pub kind: FileKind,
    pub size: u64,
    /// Permission bits including setuid/setgid/sticky.
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
}

/// `text` is display-safe and `None` unless the file is a regular file (or a symlink to one
/// inside the service dir).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileView {
    pub entry: FileEntry,
    pub text: Option<String>,
}

/// `rel` is one of the fixed names or `control/<name>` with a valid service-style name.
pub fn is_allowed_rel(rel: &str) -> bool {
    FIXED.contains(&rel) || rel.strip_prefix("control/").is_some_and(validate_name)
}

/// Resolved path of `rel` with every parent component resolved and confined to `base`; the last
/// component is left alone (it may be a symlink).
fn locate(paths: &Paths, base: &Path, rel: &str) -> Result<PathBuf, String> {
    let (parent, last) = match rel.rsplit_once('/') {
        Some((p, l)) => (base.join(p), l),
        None => (base.to_path_buf(), rel),
    };
    let parent = paths
        .resolve(&parent)
        .ok()
        .filter(|p| p.starts_with(base))
        .ok_or_else(|| format!("{rel}: parent directory is missing or leaves the service dir"))?;
    Ok(parent.join(last))
}

fn entry(rel: &str, p: &Path, inside: impl FnOnce() -> bool) -> std::io::Result<FileEntry> {
    let md = fs::symlink_metadata(p)?;
    let ft = md.file_type();
    let kind = if ft.is_file() {
        FileKind::File
    } else if ft.is_dir() {
        FileKind::Dir
    } else if ft.is_symlink() {
        let target = fs::read_link(p)?;
        FileKind::Symlink {
            target: display_safe(&target.to_string_lossy()).into_owned(),
            inside: inside(),
        }
    } else {
        FileKind::Other
    };
    Ok(FileEntry {
        rel: rel.to_owned(),
        kind,
        size: md.len(),
        mode: md.mode() & 0o7777,
        uid: md.uid(),
        gid: md.gid(),
    })
}

/// Where a symlink at `p` leads, if that is inside `base`.
fn inside_target(paths: &Paths, base: &Path, p: &Path) -> Option<PathBuf> {
    paths.resolve(p).ok().filter(|r| r.starts_with(base))
}

/// Existing viewable files of the service dir `dir`: the fixed names plus `control/*`.
pub fn list(paths: &Paths, dir: &Path) -> Vec<FileEntry> {
    let Ok(base) = paths.resolve(dir) else {
        return vec![];
    };
    let mut rels: Vec<String> = FIXED.iter().map(|s| (*s).to_owned()).collect();
    if let Some(cdir) = paths
        .resolve(&base.join("control"))
        .ok()
        .filter(|p| p.starts_with(&base))
    {
        let mut names: Vec<String> = fs::read_dir(cdir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| validate_name(n))
            .collect();
        names.sort();
        names.truncate(CONTROL_MAX);
        rels.extend(names.into_iter().map(|n| format!("control/{n}")));
    }
    rels.iter()
        .filter_map(|rel| {
            let p = locate(paths, &base, rel).ok()?;
            entry(rel, &p, || inside_target(paths, &base, &p).is_some()).ok()
        })
        .collect()
}

/// Reads `rel` of the service dir `dir`. Errors are display-ready messages.
pub fn read(paths: &Paths, dir: &Path, rel: &str) -> Result<FileView, String> {
    if !is_allowed_rel(rel) {
        return Err(format!("{}: not a viewable file", display_safe(rel)));
    }
    let base = paths
        .resolve(dir)
        .map_err(|e| format!("service directory: {e}"))?;
    let p = locate(paths, &base, rel)?;
    let target = inside_target(paths, &base, &p);
    let entry =
        entry(rel, &p, || target.is_some()).map_err(|e| format!("cannot stat {rel}: {e}"))?;
    let readable = match entry.kind {
        FileKind::File => Some(p),
        FileKind::Symlink { inside: true, .. } => target,
        _ => None,
    };
    let text = readable
        .map(|p| {
            read_bounded(&p, FILE_MAX)
                .map(|b| display_safe_text(&String::from_utf8_lossy(&b)).into_owned())
                .map_err(|e| format!("cannot read {rel}: {e}"))
        })
        .transpose()?;
    Ok(FileView { entry, text })
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use super::*;
    use crate::testkit::FixtureRoot;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn root() -> (FixtureRoot, Paths, PathBuf) {
        let mut fx = FixtureRoot::new();
        fx.available("a").log_run("a");
        let paths = fx.paths();
        let dir = paths.etc_sv().join("a");
        (fx, paths, dir)
    }

    #[test]
    fn allowed_names() {
        for ok in ["run", "log/conf", "control/t", "control/a@b"] {
            assert!(is_allowed_rel(ok), "{ok}");
        }
        for bad in [
            "",
            "../run",
            "control/..",
            "control/",
            "control/a/b",
            "supervise/status",
            "log/control/t",
            "/run",
            "run/",
            "log",
            "control",
        ] {
            assert!(!is_allowed_rel(bad), "{bad}");
        }
    }

    #[test]
    fn reads_and_lists_with_metadata() {
        let (_fx, paths, dir) = root();
        fs::write(dir.join("conf"), "A=1\x1b[31m\n").unwrap();
        fs::create_dir(dir.join("control")).unwrap();
        fs::write(dir.join("control/t"), "#!/bin/sh\n").unwrap();
        fs::write(dir.join("control/.hidden"), "x").unwrap();
        fs::write(dir.join("control/bad name"), "x").unwrap();
        let v = read(&paths, &dir, "conf").unwrap();
        assert_eq!(v.text.as_deref(), Some("A=1\\x1b[31m\n"));
        assert_eq!(v.entry.size, 9);
        assert_eq!(v.entry.kind, FileKind::File);
        fs::set_permissions(dir.join("run"), fs::Permissions::from_mode(0o750)).unwrap();
        assert_eq!(read(&paths, &dir, "run").unwrap().entry.mode, 0o750);
        let rels: Vec<_> = list(&paths, &dir).into_iter().map(|e| e.rel).collect();
        assert_eq!(rels, ["run", "conf", "log/run", "control/t"]);
        assert!(read(&paths, &dir, "finish").is_err());
        assert!(read(&paths, &dir, "../b/run").is_err());
    }

    #[test]
    fn symlinks_are_not_followed_out() {
        let (fx, paths, dir) = root();
        let secret = fx.root().join("secret");
        fs::write(&secret, "s3cret").unwrap();
        symlink(&secret, dir.join("conf")).unwrap();
        let v = read(&paths, &dir, "conf").unwrap();
        assert_eq!(v.text, None);
        assert!(matches!(
            v.entry.kind,
            FileKind::Symlink { inside: false, .. }
        ));
        // A link inside the same dir is read through.
        fs::write(dir.join("real"), "ok").unwrap();
        symlink("real", dir.join("check")).unwrap();
        let v = read(&paths, &dir, "check").unwrap();
        assert_eq!(v.text.as_deref(), Some("ok"));
        assert!(matches!(
            v.entry.kind,
            FileKind::Symlink { inside: true, .. }
        ));
        // A dangling link is reported, not an error.
        symlink("nowhere", dir.join("finish")).unwrap();
        assert_eq!(read(&paths, &dir, "finish").unwrap().text, None);
        // A control/ dir that points out is refused and not listed.
        symlink(fx.root().join("etc"), dir.join("control")).unwrap();
        assert!(read(&paths, &dir, "control/sv").is_err());
        assert!(
            list(&paths, &dir)
                .iter()
                .all(|e| !e.rel.starts_with("control/"))
        );
    }

    #[test]
    fn rejects_fifo_and_oversize() {
        let (_fx, paths, dir) = root();
        fs::write(dir.join("conf"), vec![b'x'; FILE_MAX + 1]).unwrap();
        assert!(read(&paths, &dir, "conf").unwrap_err().contains("too long"));
        fs::write(dir.join("conf"), vec![b'x'; FILE_MAX]).unwrap();
        assert!(read(&paths, &dir, "conf").unwrap().text.is_some());
        let fifo = dir.join("finish");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        let v = read(&paths, &dir, "finish").unwrap();
        assert_eq!((v.text, v.entry.kind), (None, FileKind::Other));
    }
}
