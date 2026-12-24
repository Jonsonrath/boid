//! GUI-only preferences (`<config dir>/gui.toml`), separate from the service config so `--config`
//! and runkit-core stay untouched. Contents: `theme = "<id>"`, `appearance = "auto|light|dark"`
//! and `accent = "blue|purple|pink|orange|green|graphite"`. Each key falls back on its own.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::theme::{self, Accent, DEFAULT_ID, Mode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefs {
    pub theme: &'static str,
    pub mode: Mode,
    pub accent: Accent,
    /// The void-packages checkout of the xbps-src section (`None` = the default location).
    pub xbps_repo: Option<PathBuf>,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            theme: DEFAULT_ID,
            mode: Mode::default(),
            accent: Accent::default(),
            xbps_repo: None,
        }
    }
}

/// The saved preferences; anything missing, unreadable, malformed or unknown gives the default
/// for that key (old files with only `theme` still load).
pub fn load(path: &Path) -> Prefs {
    let table = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.parse::<toml::Table>().ok())
        .unwrap_or_default();
    let get = |k: &str| table.get(k).and_then(|v| v.as_str());
    Prefs {
        theme: get("theme")
            .and_then(theme::by_id)
            .map_or(DEFAULT_ID, |t| t.id),
        mode: get("appearance").and_then(Mode::parse).unwrap_or_default(),
        accent: get("accent").and_then(Accent::parse).unwrap_or_default(),
        xbps_repo: get("xbps_repo")
            .filter(|p| p.starts_with('/'))
            .map(PathBuf::from),
    }
}

/// Atomic: write a temp file next to the target, then rename it over.
pub fn save(path: &Path, p: &Prefs) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("toml.tmp");
    let mut f = std::fs::File::create(&tmp)?;
    let mut text = format!(
        "theme = \"{}\"\nappearance = \"{}\"\naccent = \"{}\"\n",
        p.theme,
        p.mode.as_str(),
        p.accent.as_str()
    );
    if let Some(r) = &p.xbps_repo {
        // a TOML string, so quotes and backslashes in the path survive
        text += &format!(
            "xbps_repo = {}\n",
            toml::Value::from(r.display().to_string())
        );
    }
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use runkit_core::random::{run, soup};

    use super::*;

    #[test]
    fn roundtrip_and_fallbacks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub/gui.toml");
        assert_eq!(load(&p), Prefs::default(), "missing");
        let want = Prefs {
            theme: "lumen",
            mode: Mode::Dark,
            accent: Accent::Pink,
            xbps_repo: Some("/src/void \"x\"".into()),
        };
        save(&p, &want).unwrap();
        assert_eq!(load(&p), want);
        save(
            &p,
            &Prefs {
                theme: "paper",
                ..Prefs::default()
            },
        )
        .unwrap();
        assert_eq!(load(&p).theme, "paper");
        for bad in ["\u{0}garbage{{", "theme = \"nope\"\n", "theme = 3\n", ""] {
            std::fs::write(&p, bad).unwrap();
            assert_eq!(load(&p), Prefs::default(), "{bad:?}");
        }
        // old files with only `theme` load; bad values fall back per key
        std::fs::write(&p, "theme = \"lumen\"\n").unwrap();
        assert_eq!(
            load(&p),
            Prefs {
                theme: "lumen",
                ..Prefs::default()
            }
        );
        std::fs::write(
            &p,
            "theme = \"lumen\"\nappearance = \"night\"\naccent = \"green\"\n",
        )
        .unwrap();
        assert_eq!(
            load(&p),
            Prefs {
                theme: "lumen",
                mode: Mode::Auto,
                accent: Accent::Green,
                xbps_repo: None
            }
        );
        std::fs::write(&p, "appearance = 4\naccent = \"teal\"\n").unwrap();
        assert_eq!(load(&p), Prefs::default());
    }

    #[test]
    fn random_files_never_panic() {
        const WORDS: &[&str] = &[
            "theme",
            "appearance",
            "accent",
            "xbps_repo",
            "auto",
            "dark",
            "blue",
            "[",
            "]",
            "{",
            "}",
            "\"\"\"",
            "~/",
            "true",
            "1979-05-27",
            "1e999",
        ];
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("gui.toml");
        run(soup(WORDS), |text| {
            std::fs::write(&file, text).unwrap();
            load(&file);
        });
    }
}
