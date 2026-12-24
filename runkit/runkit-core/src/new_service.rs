//! Writes a new user service: `run` for one command and, unless told otherwise, a `log/run`.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, RenameFlags, renameat_with};

use crate::model::validate_name;

/// Creates `svdir/name` and returns it. The directory appears complete and in one step, because a
/// running `runsvdir` starts it as soon as it sees it (names with a leading dot are ignored).
pub fn create(
    svdir: &Path,
    name: &str,
    command: &[String],
    search: &str,
    log: bool,
) -> Result<PathBuf, String> {
    if !validate_name(name) {
        return Err(format!("{name:?} is not a valid service name"));
    }
    let run = run_script(command, search)?;
    let at = svdir.join(name);
    let tmp = svdir.join(format!(".{name}.new-{}", std::process::id()));
    let result = write(&tmp, &run, log).and_then(|()| {
        // Never replaces anything, not even an empty directory.
        renameat_with(CWD, &tmp, CWD, &at, RenameFlags::NOREPLACE).map_err(io::Error::from)
    });
    match result {
        Ok(()) => Ok(at),
        Err(e) => {
            let _ = fs::remove_dir_all(&tmp);
            Err(match e.kind() {
                io::ErrorKind::AlreadyExists => format!("{} already exists", at.display()),
                _ => format!("cannot create {}: {e}", at.display()),
            })
        }
    }
}

fn write(dir: &Path, run: &str, log: bool) -> io::Result<()> {
    let mkdir = |p: &Path| DirBuilder::new().mode(0o755).create(p);
    let script = |p: PathBuf, text: &str| {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o755)
            .open(p)?;
        f.write_all(text.as_bytes())
    };
    mkdir(dir)?;
    script(dir.join("run"), run)?;
    if log {
        mkdir(&dir.join("log"))?;
        // Only the owner can read what the program prints.
        DirBuilder::new().mode(0o700).create(dir.join("log/main"))?;
        script(dir.join("log/run"), "#!/bin/sh\nexec svlogd -tt ./main\n")?;
    }
    Ok(())
}

fn run_script(command: &[String], search: &str) -> Result<String, String> {
    let (program, args) = command
        .split_first()
        .filter(|(p, _)| !p.is_empty())
        .ok_or("no command given")?;
    if command.iter().any(|a| a.contains('\0')) {
        return Err("a NUL byte in the command".into());
    }
    // runsvdir may run with another PATH and always with another directory: store the full path.
    let runs = |p: &Path| {
        fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let found = if program.contains('/') {
        std::path::absolute(program).ok().filter(|p| runs(p))
    } else {
        search
            .split(':')
            .filter(|d| d.starts_with('/'))
            .map(|d| Path::new(d).join(program))
            .find(|p| runs(p))
    };
    let found = found.ok_or_else(|| format!("{program}: no such program"))?;
    let found = found.to_str().ok_or("the program path is not UTF-8")?;
    let mut line = quote(found);
    for a in args {
        line.push(' ');
        line.push_str(&quote(a));
    }
    Ok(format!("#!/bin/sh\nexec 2>&1\nexec {line}\n"))
}

/// One shell word that stands for exactly `s`.
fn quote(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@%,".contains(c);
    if !s.is_empty() && s.chars().all(plain) {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_runs_the_command_with_exactly_these_arguments() {
        let d = tempfile::tempdir().unwrap();
        let args = [
            "printf", "%s|", "a b", "$HOME", "it's", "", "`id`", "x\ny", "*", "-n",
        ];
        let command: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let at = create(d.path(), "demo", &command, "rel:/bin:/usr/bin", true).unwrap();
        let out = std::process::Command::new(at.join("run")).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text, args[2..].join("|") + "|");
        assert!(at.join("log/run").is_file() && at.join("log/main").is_dir());
        // Nothing is replaced and no half-made directory stays behind.
        let again = create(d.path(), "demo", &command, "/bin:/usr/bin", false);
        assert!(again.unwrap_err().contains("already exists"));
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn bad_input_creates_nothing() {
        let d = tempfile::tempdir().unwrap();
        let sh = ["/bin/sh".to_string()];
        for name in ["", "../x", ".hidden", "a b", "-x"] {
            assert!(create(d.path(), name, &sh, "/bin", true).is_err(), "{name}");
        }
        for c in ["", "no-such-program", "/etc", "/bin/no-such-program"] {
            assert!(create(d.path(), "a", &[c.to_string()], "/bin", true).is_err());
        }
        assert!(create(d.path(), "a", &[], "/bin", true).is_err());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
    }
}
