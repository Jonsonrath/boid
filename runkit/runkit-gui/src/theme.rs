//! Built-in themes: compiled-in data only (no user CSS or JS). A theme is applied by the root
//! element's `data-*` attributes and inline custom properties (`root_style`); app.css holds the
//! `runkit` values as the fallback, and a test keeps the two in sync.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Vertical navigation on the left (the original shell).
    Sidebar,
    /// Horizontal navigation across the top, content full width.
    Topbar,
    /// A floating, inset sidebar on a translucent material plus a unified toolbar with a large title.
    Inset,
    /// An expanded navigation rail with pill indicators beside one rounded content pane (Material 3 Expressive).
    Rail,
}

impl Layout {
    pub fn as_attr(self) -> &'static str {
        match self {
            Layout::Sidebar => "sidebar",
            Layout::Topbar => "topbar",
            Layout::Inset => "inset",
            Layout::Rail => "rail",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Comfortable,
    Compact,
}

impl Density {
    pub fn as_attr(self) -> &'static str {
        match self {
            Density::Comfortable => "comfortable",
            Density::Compact => "compact",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    #[allow(dead_code)] // no built-in uses it yet; CSS handles it for future themes
    None,
    Subtle,
    Expressive,
    /// Spring-like curves, sheet dialogs, crossfading screens.
    Fluid,
}

impl Motion {
    pub fn as_attr(self) -> &'static str {
        match self {
            Motion::None => "none",
            Motion::Subtle => "subtle",
            Motion::Expressive => "expressive",
            Motion::Fluid => "fluid",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Dark,
    Light,
    /// Has a light and a dark palette (`Theme::palette_dark`) and follows the system or `Mode`.
    Auto,
}

/// The user's light/dark choice for `Scheme::Auto` themes (`gui.toml` `appearance`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Auto,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Auto, Mode::Light, Mode::Dark];

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Light => "light",
            Mode::Dark => "dark",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Auto => "Auto",
            Mode::Light => "Light",
            Mode::Dark => "Dark",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.as_str() == s)
    }
}

/// System accent colour for themes with `accents` (`gui.toml` `accent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Accent {
    #[default]
    Blue,
    Purple,
    Pink,
    Orange,
    Green,
    Graphite,
}

/// One accent in one scheme. `fill` carries white text (buttons, selection); `text` is for accent
/// coloured text and icons on the surfaces.
#[derive(Debug, Clone, Copy)]
pub struct AccentSet {
    pub fill: &'static str,
    pub text: &'static str,
    pub hi: &'static str,
    pub soft: &'static str,
}

impl Accent {
    pub const ALL: [Accent; 6] = [
        Accent::Blue,
        Accent::Purple,
        Accent::Pink,
        Accent::Orange,
        Accent::Green,
        Accent::Graphite,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Accent::Blue => "blue",
            Accent::Purple => "purple",
            Accent::Pink => "pink",
            Accent::Orange => "orange",
            Accent::Green => "green",
            Accent::Graphite => "graphite",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Accent::Blue => "Blue",
            Accent::Purple => "Purple",
            Accent::Pink => "Pink",
            Accent::Orange => "Orange",
            Accent::Green => "Green",
            Accent::Graphite => "Graphite",
        }
    }

    pub fn parse(s: &str) -> Option<Accent> {
        Accent::ALL.into_iter().find(|a| a.as_str() == s)
    }

    /// The swatch colour shown in the picker (the light-scheme fill).
    pub fn swatch(self) -> &'static str {
        self.set(false).fill
    }

    pub fn set(self, dark: bool) -> AccentSet {
        let (fill, text, hi, soft) = match (self, dark) {
            (Accent::Blue, false) => ("#0066cc", "#0060c0", "#0074e7", "rgb(0 102 204 / 0.12)"),
            (Accent::Purple, false) => ("#8944ab", "#8843aa", "#9b55bd", "rgb(137 68 171 / 0.12)"),
            (Accent::Pink, false) => ("#c8286b", "#b42861", "#dd2a75", "rgb(200 40 107 / 0.12)"),
            (Accent::Orange, false) => ("#b04e00", "#a24700", "#be5906", "rgb(176 78 0 / 0.12)"),
            (Accent::Green, false) => ("#1d7a35", "#1d7231", "#27863a", "rgb(29 122 53 / 0.12)"),
            (Accent::Graphite, false) => ("#636366", "#636366", "#76767a", "rgb(99 99 102 / 0.12)"),
            (Accent::Blue, true) => ("#0a73e4", "#79b9ff", "#0f73e6", "rgb(77 163 255 / 0.18)"),
            (Accent::Purple, true) => ("#9d53d1", "#cda6f0", "#a04ce0", "rgb(192 140 240 / 0.18)"),
            (Accent::Pink, true) => ("#d6336c", "#ff93b0", "#e51765", "rgb(255 107 154 / 0.18)"),
            (Accent::Orange, true) => ("#be5700", "#ffa546", "#ba5b10", "rgb(255 159 58 / 0.18)"),
            (Accent::Green, true) => ("#1f863b", "#5ed079", "#2a863f", "rgb(76 208 112 / 0.18)"),
            (Accent::Graphite, true) => {
                ("#75757a", "#b9b9bd", "#76767b", "rgb(174 174 178 / 0.18)")
            }
        };
        AccentSet {
            fill,
            text,
            hi,
            soft,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effects {
    pub pointer_glow: bool,
    pub cursor_target: bool,
    pub ambient: bool,
    pub scanlines: bool,
    /// Token `highlight`: one pill that glides between hovered nav items, toolbar buttons and
    /// segmented controls (`FX_JS` sibling in main.rs).
    pub glide_highlight: bool,
    /// Token `vibrancy`: translucent, blurred "material" surfaces (sidebar, toolbar, sheets).
    pub vibrancy: bool,
}

impl Effects {
    /// Space-separated tokens for `data-effects`, matched with `[data-effects~=glow]`.
    pub fn attr(&self) -> String {
        [
            (self.pointer_glow, "glow"),
            (self.cursor_target, "target"),
            (self.ambient, "ambient"),
            (self.scanlines, "scanlines"),
            (self.glide_highlight, "highlight"),
            (self.vibrancy, "vibrancy"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, t)| *t)
        .collect::<Vec<_>>()
        .join(" ")
    }
}

/// CSS colour values by role. `accent` is `--purple` and `accent2` is `--blue` in app.css (the
/// names stay so no view changes); `--info` is always `var(--blue)`.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg0: &'static str,
    pub bg1: &'static str,
    pub bg2: &'static str,
    pub bg3: &'static str,
    pub line: &'static str,
    pub line_strong: &'static str,
    pub text: &'static str,
    pub text_dim: &'static str,
    pub text_faint: &'static str,
    pub accent: &'static str,
    pub accent2: &'static str,
    pub accent_soft: &'static str,
    pub accent2_soft: &'static str,
    pub on_accent: &'static str,
    pub glow: &'static str,
    pub accent_hi: &'static str,
    pub ok: &'static str,
    pub warn: &'static str,
    pub err: &'static str,
    pub ok_soft: &'static str,
    pub warn_soft: &'static str,
    pub err_soft: &'static str,
    pub backdrop: &'static str,
    pub shadow: &'static str,
    pub ring: &'static str,
    pub tint: &'static str,
}

impl Palette {
    /// This palette with the accent tokens replaced by `a` (for `Theme::accents` themes).
    pub fn with_accent(mut self, a: Accent, dark: bool) -> Palette {
        let c = a.set(dark);
        self.accent = c.fill;
        self.accent2 = c.text;
        self.accent_hi = c.hi;
        self.on_accent = "#ffffff"; // every accent fill is chosen for white text
        self.accent_soft = c.soft;
        self.accent2_soft = c.soft;
        self
    }

    /// `(css variable, value)` for every token.
    pub fn tokens(&self) -> [(&'static str, &'static str); 26] {
        [
            ("--bg-0", self.bg0),
            ("--bg-1", self.bg1),
            ("--bg-2", self.bg2),
            ("--bg-3", self.bg3),
            ("--line", self.line),
            ("--line-strong", self.line_strong),
            ("--text", self.text),
            ("--text-dim", self.text_dim),
            ("--text-faint", self.text_faint),
            ("--purple", self.accent),
            ("--blue", self.accent2),
            ("--purple-soft", self.accent_soft),
            ("--blue-soft", self.accent2_soft),
            ("--on-accent", self.on_accent),
            ("--glow", self.glow),
            ("--accent-hi", self.accent_hi),
            ("--ok", self.ok),
            ("--warn", self.warn),
            ("--err", self.err),
            ("--ok-soft", self.ok_soft),
            ("--warn-soft", self.warn_soft),
            ("--err-soft", self.err_soft),
            ("--backdrop", self.backdrop),
            ("--shadow", self.shadow),
            ("--ring", self.ring),
            ("--tint", self.tint),
        ]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub scheme: Scheme,
    /// The light palette for `Scheme::Auto`, otherwise the only one.
    pub palette: Palette,
    /// The dark palette, `Some` exactly for `Scheme::Auto` themes.
    pub palette_dark: Option<Palette>,
    /// Offers the accent colour picker (the palettes' accent tokens are then overridden).
    pub accents: bool,
    pub font_ui: &'static str,
    /// Pixels for `--r-1..--r-3`.
    pub radius: [u8; 3],
    pub layout: Layout,
    pub density: Density,
    pub effects: Effects,
    pub motion: Motion,
}

pub const DEFAULT_ID: &str = "runkit";

pub const THEMES: &[Theme] = &[
    Theme {
        id: "runkit",
        name: "Runkit",
        description: "Violet-tinted dark with a left sidebar, pointer glow, selection scanlines and subtle motion.",
        scheme: Scheme::Dark,
        palette: Palette {
            bg0: "#0c0b14",
            bg1: "#12111c",
            bg2: "#1a1828",
            bg3: "#252238",
            line: "#34304d",
            line_strong: "#66618c",
            text: "#e8e6f4",
            text_dim: "#a8a5c2",
            text_faint: "#908dae",
            accent: "#b9a0ff",
            accent2: "#6cb8ff",
            accent_soft: "rgb(185 160 255 / 0.14)",
            accent2_soft: "rgb(108 184 255 / 0.14)",
            on_accent: "#14101f",
            glow: "rgb(185 160 255 / 0.35)",
            accent_hi: "#cbb8ff",
            ok: "#7ee2a4",
            warn: "#f3c872",
            err: "#ff8196",
            ok_soft: "rgb(126 226 164 / 0.12)",
            warn_soft: "rgb(243 200 114 / 0.12)",
            err_soft: "rgb(255 129 150 / 0.13)",
            backdrop: "rgb(6 5 12 / 0.72)",
            shadow: "rgb(0 0 0 / 0.7)",
            ring: "rgb(185 160 255 / 0.08)",
            tint: "rgb(185 160 255 / 0.05)",
        },
        palette_dark: None,
        accents: false,
        font_ui: "\"Inter\", \"Cantarell\", system-ui, sans-serif",
        radius: [3, 6, 10],
        layout: Layout::Sidebar,
        density: Density::Comfortable,
        effects: Effects {
            pointer_glow: true,
            cursor_target: false,
            ambient: false,
            scanlines: true,
            glide_highlight: false,
            vibrancy: false,
        },
        motion: Motion::Subtle,
    },
    Theme {
        id: "foundry",
        name: "Foundry",
        description: "Amber phosphor on graphite with a top navigation bar, compact rows, sharp corners, a cursor target and expressive motion.",
        scheme: Scheme::Dark,
        palette: Palette {
            bg0: "#0f0d0a",
            bg1: "#161310",
            bg2: "#1f1b16",
            bg3: "#2a251e",
            line: "#3a342b",
            line_strong: "#716654",
            text: "#efe6d6",
            text_dim: "#b5a995",
            text_faint: "#9a8f7c",
            accent: "#f2a53a",
            accent2: "#5fb3a1",
            accent_soft: "rgb(242 165 58 / 0.14)",
            accent2_soft: "rgb(95 179 161 / 0.14)",
            on_accent: "#1a1208",
            glow: "rgb(242 165 58 / 0.35)",
            accent_hi: "#ffbf63",
            ok: "#8fd694",
            warn: "#f2c14e",
            err: "#ff7f6e",
            ok_soft: "rgb(143 214 148 / 0.12)",
            warn_soft: "rgb(242 193 78 / 0.12)",
            err_soft: "rgb(255 127 110 / 0.13)",
            backdrop: "rgb(8 6 3 / 0.74)",
            shadow: "rgb(0 0 0 / 0.7)",
            ring: "rgb(242 165 58 / 0.1)",
            tint: "rgb(242 165 58 / 0.05)",
        },
        palette_dark: None,
        accents: false,
        font_ui: "\"IBM Plex Sans Condensed\", \"Roboto Condensed\", \"DejaVu Sans Condensed\", \"DejaVu Sans Mono\", ui-monospace, monospace",
        radius: [2, 3, 4],
        layout: Layout::Topbar,
        density: Density::Compact,
        effects: Effects {
            pointer_glow: false,
            cursor_target: true,
            ambient: true,
            scanlines: false,
            glide_highlight: false,
            vibrancy: false,
        },
        motion: Motion::Expressive,
    },
    Theme {
        id: "paper",
        name: "Paper",
        description: "Light warm paper with ink-blue accents, a left sidebar, rounder corners, subtle motion and no decorative effects.",
        scheme: Scheme::Light,
        palette: Palette {
            bg0: "#f6f3ec",
            bg1: "#ece8dd",
            bg2: "#e3ded1",
            bg3: "#d6d0c0",
            line: "#cfc8b6",
            line_strong: "#867e64",
            text: "#1d1b18",
            text_dim: "#4a463e",
            text_faint: "#5e594d",
            accent: "#2a4a9a",
            accent2: "#1e585d",
            accent_soft: "rgb(42 74 154 / 0.12)",
            accent2_soft: "rgb(31 111 139 / 0.12)",
            on_accent: "#ffffff",
            glow: "rgb(42 74 154 / 0.25)",
            accent_hi: "#3a5cb4",
            ok: "#1d5b32",
            warn: "#6a4a00",
            err: "#97261e",
            ok_soft: "rgb(29 107 58 / 0.12)",
            warn_soft: "rgb(138 90 0 / 0.12)",
            err_soft: "rgb(179 38 30 / 0.1)",
            backdrop: "rgb(40 36 28 / 0.45)",
            shadow: "rgb(60 50 30 / 0.25)",
            ring: "rgb(42 74 154 / 0.1)",
            tint: "rgb(42 74 154 / 0.05)",
        },
        palette_dark: None,
        accents: false,
        font_ui: "\"Source Serif 4\", \"Charter\", \"DejaVu Serif\", Georgia, serif",
        radius: [4, 8, 14],
        layout: Layout::Sidebar,
        density: Density::Comfortable,
        effects: Effects {
            pointer_glow: false,
            cursor_target: false,
            ambient: false,
            scanlines: false,
            glide_highlight: false,
            vibrancy: false,
        },
        motion: Motion::Subtle,
    },
    Theme {
        id: "lumen",
        name: "Lumen",
        description: "Translucent inset sidebar with large titles and fluid motion; follows system light/dark.",
        scheme: Scheme::Auto,
        palette: Palette {
            bg0: "#f5f5f7",
            bg1: "#ffffff",
            bg2: "#f0f0f4",
            bg3: "#e9e9ee",
            line: "rgb(60 60 67 / 0.16)",
            line_strong: "rgb(60 60 67 / 0.57)",
            text: "#1d1d1f",
            text_dim: "#67676c",
            text_faint: "#69696e",
            accent: "#0066cc",
            accent2: "#0060c0",
            accent_soft: "rgb(0 102 204 / 0.12)",
            accent2_soft: "rgb(0 102 204 / 0.12)",
            on_accent: "#ffffff",
            glow: "rgb(0 0 0 / 0.1)",
            accent_hi: "#0074e7",
            ok: "#1e7234",
            warn: "#a24700",
            err: "#c4001a",
            ok_soft: "rgb(30 122 56 / 0.12)",
            warn_soft: "rgb(168 74 0 / 0.12)",
            err_soft: "rgb(196 0 26 / 0.1)",
            backdrop: "rgb(0 0 0 / 0.28)",
            shadow: "rgb(0 0 0 / 0.22)",
            ring: "rgb(0 0 0 / 0.06)",
            tint: "rgb(0 0 0 / 0.04)",
        },
        palette_dark: Some(Palette {
            bg0: "#1c1c1e",
            bg1: "#2c2c2e",
            bg2: "#343436",
            bg3: "#3d3d40",
            line: "rgb(235 235 245 / 0.14)",
            line_strong: "rgb(235 235 245 / 0.4)",
            text: "#f5f5f7",
            text_dim: "#aeaeb2",
            text_faint: "#a7a7ac",
            accent: "#0a73e4",
            accent2: "#79b9ff",
            accent_soft: "rgb(77 163 255 / 0.18)",
            accent2_soft: "rgb(77 163 255 / 0.18)",
            on_accent: "#ffffff",
            glow: "rgb(255 255 255 / 0.1)",
            accent_hi: "#0f73e6",
            ok: "#30d158",
            warn: "#ff9f0a",
            err: "#ff8f87",
            ok_soft: "rgb(48 209 88 / 0.16)",
            warn_soft: "rgb(255 159 10 / 0.16)",
            err_soft: "rgb(255 105 97 / 0.16)",
            backdrop: "rgb(0 0 0 / 0.5)",
            shadow: "rgb(0 0 0 / 0.55)",
            ring: "rgb(255 255 255 / 0.08)",
            tint: "rgb(255 255 255 / 0.05)",
        }),
        accents: true,
        font_ui: "\"Inter\", \"SF Pro Text\", \"Cantarell\", system-ui, sans-serif",
        radius: [6, 8, 12],
        layout: Layout::Inset,
        density: Density::Comfortable,
        effects: Effects {
            pointer_glow: false,
            cursor_target: false,
            ambient: false,
            scanlines: false,
            glide_highlight: true,
            vibrancy: true,
        },
        motion: Motion::Fluid,
    },
    Theme {
        id: "material3-expressive",
        name: "Material 3 Expressive",
        description: "Tonal blue-violet surfaces with a navigation rail and springy motion; follows system light/dark.",
        scheme: Scheme::Auto,
        palette: Palette {
            bg0: "#f9f9ff",
            bg1: "#f3f3fb",
            bg2: "#ededf5",
            bg3: "#e2e2e9",
            line: "#c5c5d6",
            line_strong: "#767685",
            text: "#1b1b20",
            text_dim: "#464554",
            text_faint: "#5d5d6c",
            accent: "#4458ae",
            accent2: "#86513b",
            accent_soft: "#e0e0ff",
            accent2_soft: "#ffdbcd",
            on_accent: "#ffffff",
            glow: "rgb(68 88 174 / 0.08)",
            accent_hi: "#244193",
            ok: "#1a6c3a",
            warn: "#7c5801",
            err: "#ba1a1a",
            ok_soft: "#a4f4b9",
            warn_soft: "#ffdeae",
            err_soft: "#ffdad6",
            backdrop: "rgb(0 0 0 / 0.32)",
            shadow: "rgb(0 0 0 / 0.2)",
            ring: "rgb(68 88 174 / 0.12)",
            tint: "rgb(68 88 174 / 0.05)",
        },
        palette_dark: Some(Palette {
            bg0: "#131318",
            bg1: "#1b1b20",
            bg2: "#2a292f",
            bg3: "#34343a",
            line: "#464554",
            line_strong: "#908f9f",
            text: "#e2e2e9",
            text_dim: "#c5c5d6",
            text_faint: "#aaaaba",
            accent: "#c0c1fe",
            accent2: "#f8b89e",
            accent_soft: "#44455e",
            accent2_soft: "#6b3925",
            on_accent: "#022c72",
            glow: "rgb(192 193 254 / 0.10)",
            accent_hi: "#d7d7ff",
            ok: "#89d89e",
            warn: "#f1be69",
            err: "#ffb4ab",
            ok_soft: "#005227",
            warn_soft: "#5e4100",
            err_soft: "#93000a",
            backdrop: "rgb(0 0 0 / 0.5)",
            shadow: "rgb(0 0 0 / 0.6)",
            ring: "rgb(192 193 254 / 0.12)",
            tint: "rgb(192 193 254 / 0.05)",
        }),
        accents: false,
        font_ui: "\"Roboto Flex\", \"Roboto\", \"Google Sans Text\", \"Inter\", \"Cantarell\", system-ui, sans-serif",
        radius: [8, 12, 28],
        layout: Layout::Rail,
        density: Density::Comfortable,
        effects: Effects {
            pointer_glow: true,
            cursor_target: false,
            ambient: false,
            scanlines: false,
            glide_highlight: false,
            vibrancy: false,
        },
        motion: Motion::Expressive,
    },
];

pub fn by_id(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id)
}

pub fn default_theme() -> &'static Theme {
    &THEMES[0]
}

/// Unknown ids fall back to the default.
pub fn resolve(id: &str) -> &'static Theme {
    by_id(id).unwrap_or_else(default_theme)
}

/// The palettes a theme shows for `accent`: one for fixed-scheme themes, light then dark for
/// `Scheme::Auto`.
pub fn palettes(t: &Theme, accent: Accent) -> Vec<Palette> {
    let tune = |p: Palette, dark| {
        if t.accents {
            p.with_accent(accent, dark)
        } else {
            p
        }
    };
    let mut v = vec![tune(t.palette, false)];
    v.extend(t.palette_dark.map(|d| tune(d, true)));
    v
}

/// The root element's inline `style`: the light (`--lt-*`) and dark (`--dk-*`) copy of every palette
/// token, font and radii; app.css maps one copy to the tokens by `data-scheme`. Every theme must emit
/// the same property names: Dioxus keeps an old inline property that the new style does not set, so a
/// token emitted by only some themes would outlive a theme switch.
pub fn root_style(t: &Theme, accent: Accent) -> String {
    let mut s = String::new();
    let pals = palettes(t, accent);
    // a fixed theme has one palette, used for both copies
    for (p, pre) in [(pals.first(), "--lt"), (pals.last(), "--dk")] {
        for (k, v) in p.into_iter().flat_map(Palette::tokens) {
            s.push_str(&format!("{pre}-{}:{v};", &k[2..]));
        }
    }
    let [r1, r2, r3] = t.radius;
    s.push_str(&format!(
        "--info:var(--blue);--font-ui:{};--r-1:{r1}px;--r-2:{r2}px;--r-3:{r3}px",
        t.font_ui
    ));
    s
}

/// The `data-scheme` value: the fixed scheme, or the user's `Mode` for `Scheme::Auto` themes.
pub fn scheme_attr(t: &Theme, mode: Mode) -> &'static str {
    match t.scheme {
        Scheme::Dark => "dark",
        Scheme::Light => "light",
        Scheme::Auto => mode.as_str(),
    }
}

/// `--bg-0` as RGB for the native window background (no flash before the CSS applies). For `auto`
/// it follows `GTK_THEME=...:dark`.
// Limitation: no portal/gsettings lookup (no new deps), so a system dark preference set only in the
// desktop settings shows the light window colour for a frame; upgrade with a D-Bus call if needed.
pub fn window_bg(t: &Theme, mode: Mode) -> (u8, u8, u8) {
    let dark = match mode {
        Mode::Dark => true,
        Mode::Light => false,
        Mode::Auto => std::env::var("GTK_THEME").is_ok_and(|v| v.ends_with(":dark")),
    };
    let pal = match t.palette_dark {
        Some(d) if dark => d,
        _ => t.palette,
    };
    let h = pal.bg0.trim_start_matches('#');
    let c = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0);
    (c(0), c(2), c(4))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// `#rrggbb` or `rgb(r g b / a)`: channels 0..=1 and the alpha.
    fn rgba(c: &str) -> ([f64; 3], f64) {
        if let Some(h) = c.strip_prefix('#') {
            let ch = |i| f64::from(u8::from_str_radix(&h[i..i + 2], 16).unwrap()) / 255.0;
            return ([ch(0), ch(2), ch(4)], 1.0);
        }
        let v: Vec<f64> = c
            .trim_start_matches("rgb(")
            .trim_end_matches(')')
            .split([' ', '/'])
            .filter(|p| !p.is_empty())
            .map(|p| p.parse().unwrap())
            .collect();
        ([v[0] / 255.0, v[1] / 255.0, v[2] / 255.0], v[3])
    }

    /// `top` at `share` over the opaque `bottom` (also CSS `color-mix(in srgb, ...)`).
    fn mix(top: &str, share: f64, bottom: &str) -> String {
        let ((t, alpha), (b, _)) = (rgba(top), rgba(bottom));
        let a = alpha * share;
        let [r, g, b] = [0, 1, 2].map(|i| ((t[i] * a + b[i] * (1.0 - a)) * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    fn over(top: &str, bottom: &str) -> String {
        mix(top, 1.0, bottom)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let l = |h| {
            let [r, g, b] = rgba(h).0.map(|c| {
                if c <= 0.03928 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (x, y) = (l(a), l(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Every pair of colours app.css puts on each other, as `(what, foreground, background, least)`.
    /// Text needs 4.5:1, borders and symbols 3:1. Disabled controls are faint text (see
    /// `disabled_controls_are_not_dimmed`); the focus frame is `--blue`, in the rail layout
    /// `--purple`. Decorative hairlines (`--line`) carry no meaning.
    fn pairs(t: &Theme, p: &Palette) -> Vec<(&'static str, String, String, f64)> {
        let mut v = vec![];
        let mut add = |what, fg: &str, bg: &str, least| v.push((what, fg.into(), bg.into(), least));
        // `--bg-3` carries the selected row (with everything a row shows) only in the sidebar and
        // topbar layouts; elsewhere it is the plain badge and the focused search field
        let rows_on_bg3 = matches!(t.layout, Layout::Sidebar | Layout::Topbar);
        let surfaces = [p.bg0, p.bg1, p.bg2, p.bg3];
        let full = &surfaces[..if rows_on_bg3 { 4 } else { 3 }];
        if !rows_on_bg3 {
            add("text on a badge", p.text, p.bg3, 4.5);
            add("dim text on a badge", p.text_dim, p.bg3, 4.5);
            add("search placeholder", p.text_faint, p.bg3, 4.5);
        }
        // the inset layout uses the accent only as a fill and a frame, `--blue` for its text
        let inset = t.layout == Layout::Inset;
        for &bg in full {
            add("text", p.text, bg, 4.5);
            add("dim text", p.text_dim, bg, 4.5);
            add("faint and disabled text", p.text_faint, bg, 4.5);
            // inset fields are framed with `--blue` on `--bg-2`, see app.css
            if !(inset && bg == p.bg2) {
                add("accent frame", p.accent, bg, 3.0);
            }
            if !inset {
                add("accent text", p.accent, bg, 4.5);
            }
            add("info text and focus frame", p.accent2, bg, 4.5);
            for c in [p.ok, p.warn, p.err] {
                add("state text", c, bg, 4.5);
            }
            // badges, notices and diagnostics: a soft fill over the surface
            for (fg, soft) in [
                (p.ok, p.ok_soft),
                (p.warn, p.warn_soft),
                (p.err, p.err_soft),
                (p.accent2, p.accent2_soft),
                (if inset { p.accent2 } else { p.accent }, p.accent_soft), // "enabled"
            ] {
                add("badge", fg, &over(soft, bg), 4.5);
            }
            // diagnostics text and tonal buttons
            for soft in [p.accent_soft, p.accent2_soft, p.warn_soft, p.err_soft] {
                add("text on a soft fill", p.text, &over(soft, bg), 4.5);
            }
        }
        // control borders, on the window, the panels and the raised surface
        for bg in [p.bg0, p.bg1, p.bg2] {
            add("control border", p.line_strong, bg, 3.0);
        }
        add("primary button", p.on_accent, p.accent, 4.5);
        add("primary button, hovered", p.on_accent, p.accent_hi, 4.5);
        match t.layout {
            Layout::Sidebar | Layout::Topbar => add("danger button", p.on_accent, p.err, 4.5),
            Layout::Inset => {
                add("danger button", p.bg0, p.err, 4.5);
                // a selected row is filled with the accent, its badges darker on it
                let badge = mix("#000000", 0.22, p.accent);
                add("badge in a selected row", p.on_accent, &badge, 4.5);
                // the window is a gradient and chips are a tint of the text colour
                let tinted = mix(p.accent2, 0.09, p.bg0);
                for c in [p.text, p.text_dim] {
                    add("text on the gradient", c, &tinted, 4.5);
                }
                for share in [0.06, 0.11] {
                    add("chip", p.text, &mix(p.text, share, p.bg0), 4.5);
                }
            }
            Layout::Rail => {
                add("danger button", p.bg0, p.err, 4.5);
                add("toast", p.bg0, p.text, 4.5);
                let selected = mix(p.accent, 0.16, p.bg0);
                for c in [p.text, p.text_dim, p.text_faint, p.accent] {
                    add("selected row", c, &selected, 4.5);
                }
                for (fg, soft) in [
                    (p.ok, p.ok_soft),
                    (p.warn, p.warn_soft),
                    (p.err, p.err_soft),
                    (p.accent2, p.accent_soft),
                    (p.accent2, p.accent2_soft),
                ] {
                    add("badge in a selected row", fg, &over(soft, &selected), 4.5);
                }
            }
        }
        v
    }

    #[test]
    fn ids_are_sane_and_default_resolves() {
        let mut seen = std::collections::HashSet::new();
        for t in THEMES {
            assert!(seen.insert(t.id), "duplicate {}", t.id);
            assert!(!t.id.is_empty() && !t.name.is_empty() && !t.description.is_empty());
            assert!(
                t.id.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            );
        }
        assert_eq!(by_id(DEFAULT_ID).unwrap().id, DEFAULT_ID);
        assert_eq!(resolve("nope").id, DEFAULT_ID);
        assert_eq!(THEMES.len(), 5);
        assert!(
            THEMES
                .iter()
                .any(|t| t.scheme == Scheme::Auto && t.palette_dark.is_some())
        );
        assert!(
            THEMES
                .iter()
                .all(|t| (t.scheme == Scheme::Auto) == t.palette_dark.is_some())
        );
        assert!(THEMES.iter().any(|t| t.scheme == Scheme::Light));
        assert!(THEMES.iter().any(|t| t.scheme == Scheme::Dark));
        let d = default_theme();
        assert!(
            THEMES
                .iter()
                .any(|t| t.layout != d.layout && t.effects != d.effects && t.motion != d.motion)
        );
    }

    #[test]
    fn palettes_meet_contrast() {
        let mut bad = std::collections::BTreeSet::new();
        for t in THEMES {
            let accents: &[Accent] = if t.accents {
                &Accent::ALL
            } else {
                &[Accent::Blue]
            };
            for &a in accents {
                for (i, p) in palettes(t, a).iter().enumerate() {
                    let id = format!("{} {a:?} palette {i}", t.id);
                    for bg in [p.bg0, p.bg1] {
                        assert!(contrast(p.text, bg) >= 7.0, "{id}: text on {bg}");
                    }
                    for (what, fg, bg, least) in pairs(t, p) {
                        let c = contrast(&over(&fg, &bg), &bg);
                        if c < least {
                            bad.insert(format!("{id}: {what}: {fg} on {bg} is {c:.2}"));
                        }
                    }
                    // the colour swatches of the picker are symbols on a panel
                    if t.accents {
                        let c = contrast(a.set(i == 1).text, p.bg1);
                        assert!(c >= 3.0, "{id}: swatch ring is {c:.2}");
                    }
                }
            }
        }
        assert!(
            bad.is_empty(),
            "{} pairs:\n{}",
            bad.len(),
            Vec::from_iter(bad).join("\n")
        );
    }

    /// Opacity would push text below 4.5:1, whatever the palette: disabled controls change colour
    /// and border instead, and no other text is faded.
    #[test]
    fn disabled_controls_are_not_dimmed() {
        let css = include_str!("../assets/app.css");
        let rules = || css.split('}').filter_map(|r| r.rsplit_once('{'));
        let mut disabled = 0;
        for (selector, body) in rules() {
            let off = selector.contains(":disabled") || selector.contains("aria-disabled");
            if off && !selector.contains(":not(:disabled") && !selector.contains(":not([aria") {
                disabled += usize::from(body.contains("var(--text-faint)"));
                assert!(!body.contains("opacity: 0."), "{selector}");
            }
            if selector.contains(".kbd") || selector.contains(".chip-count") {
                assert!(!body.contains("opacity"), "{selector}");
            }
        }
        assert!(disabled > 0, "disabled controls need a rule of their own");
    }

    #[test]
    fn runkit_matches_the_css_fallback() {
        let css = include_str!("../assets/app.css");
        let start = css.find(":root {").unwrap();
        let block = &css[start..start + css[start..].find("\n}").unwrap()];
        let mut stripped = String::new();
        let mut rest = block;
        while let Some(a) = rest.find("/*") {
            stripped.push_str(&rest[..a]);
            rest = &rest[a + rest[a..].find("*/").unwrap() + 2..];
        }
        stripped.push_str(rest);
        let vars: HashMap<&str, &str> = stripped
            .split(';')
            .filter_map(|d| d.split_once(':'))
            .map(|(k, v)| (k.trim().trim_start_matches('{').trim(), v.trim()))
            .collect();
        let t = default_theme();
        for (k, v) in t.palette.tokens() {
            assert_eq!(vars.get(k), Some(&v), "{k}");
        }
        assert_eq!(vars["--font-ui"], t.font_ui);
        assert_eq!(vars["--info"], "var(--blue)");
        let [a, b, c] = t.radius;
        assert_eq!(vars["--r-1"], format!("{a}px"));
        assert_eq!(vars["--r-2"], format!("{b}px"));
        assert_eq!(vars["--r-3"], format!("{c}px"));
    }

    #[test]
    fn root_style_and_window_bg() {
        for t in THEMES {
            let s = root_style(t, Accent::Blue);
            let dark = t.palette_dark.unwrap_or(t.palette);
            for (pre, p) in [("--lt", t.palette), ("--dk", dark)] {
                for (k, v) in p.tokens() {
                    assert!(
                        s.contains(&format!("{pre}-{}:{v};", &k[2..])),
                        "{} {k}",
                        t.id
                    );
                }
            }
            assert!(!s.contains("color-scheme"), "data-scheme drives it");
            assert!(s.contains("--font-ui:") && s.contains("--r-3:"));
            assert!(t.palette.bg0.len() == 7 && t.palette.bg0.starts_with('#'));
        }
        assert_eq!(window_bg(default_theme(), Mode::Auto), (0x0c, 0x0b, 0x14));
        let lumen = resolve("lumen");
        assert_eq!(window_bg(lumen, Mode::Light), (0xf5, 0xf5, 0xf7));
        assert_eq!(window_bg(lumen, Mode::Dark), (0x1c, 0x1c, 0x1e));
        assert_eq!(default_theme().effects.attr(), "glow scanlines");
        assert_eq!(lumen.effects.attr(), "highlight vibrancy");
        let m3 = resolve("material3-expressive");
        assert_eq!(window_bg(m3, Mode::Light), (0xf9, 0xf9, 0xff));
        assert_eq!(window_bg(m3, Mode::Dark), (0x13, 0x13, 0x18));
        assert_eq!(m3.effects.attr(), "glow");
        assert_eq!(scheme_attr(lumen, Mode::Dark), "dark");
        assert_eq!(scheme_attr(default_theme(), Mode::Light), "dark");
    }

    /// Dioxus keeps old inline properties that a new `style` does not set, so a switch is only
    /// complete when all themes set the same names, and never the tokens app.css maps.
    #[test]
    fn every_theme_sets_the_same_inline_properties() {
        let names = |t: &Theme| -> Vec<String> {
            root_style(t, Accent::Blue)
                .split(';')
                .filter_map(|d| d.split_once(':'))
                .map(|(k, _)| k.to_string())
                .collect()
        };
        let want = names(default_theme());
        for (k, _) in default_theme().palette.tokens() {
            assert!(!want.iter().any(|n| n == k), "{k} must come from app.css");
        }
        for t in THEMES {
            assert_eq!(names(t), want, "{}", t.id);
        }
    }

    #[test]
    fn accent_overrides_only_apply_to_opted_in_themes() {
        let lumen = resolve("lumen");
        let pink = root_style(lumen, Accent::Pink);
        assert!(pink.contains("--lt-purple:#c8286b;") && pink.contains("--dk-blue:#ff93b0;"));
        let fixed = default_theme();
        assert_eq!(
            root_style(fixed, Accent::Pink),
            root_style(fixed, Accent::Blue)
        );
        for a in Accent::ALL {
            assert_eq!(Accent::parse(a.as_str()), Some(a));
        }
        for m in Mode::ALL {
            assert_eq!(Mode::parse(m.as_str()), Some(m));
        }
        assert_eq!((Accent::parse("teal"), Mode::parse("night")), (None, None));
    }
}
