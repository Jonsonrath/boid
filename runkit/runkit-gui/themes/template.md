# Theme Authoring Guide (runkit-gui)

This directory holds documentation only. Themes are compiled into the binary; there are no external theme files, no user-supplied CSS or JS, and nothing is loaded at runtime from here.

## A. Theme architecture

**How a theme is applied.** A `Theme` struct (`runkit-gui/src/theme.rs`) is rendered by `app.rs` onto the root `div.app` as `data-theme`, `data-scheme`, `data-layout`, `data-density`, `data-motion`, `data-effects` plus an inline `style` built by `theme::root_style` (every palette token, `--info`, `--font-ui`, `--r-1..3`, `color-scheme`). The stylesheet `runkit-gui/assets/app.css` reads those custom properties and attributes. Its `:root` block holds the Runkit values as a fallback; the test `runkit_matches_the_css_fallback` keeps that block equal to the default theme.

**Where things live.**

| Concern | Code |
|---|---|
| Definitions | `THEMES` in `theme.rs` (first entry is the default, `DEFAULT_ID = "runkit"`) |
| Registration / discovery | Add a `Theme` to `THEMES`. The Appearance gallery (`views/appearance.rs`) iterates it; nothing else lists themes |
| Colours | `Palette` tokens (26, see B) |
| Layouts | `Layout` enum + `as_attr()` + `.app[data-layout="…"]` CSS (and `.mini[data-layout="…"]` for the preview) |
| Density | `Density` enum + `.app[data-density="compact"]` token overrides |
| Effects | `Effects` struct (`attr()` gives space-separated tokens) + `.app[data-effects~="…"]` CSS; `POINTER_JS`, `FX_JS` and `GLIDE_JS` in `main.rs` for glow position, the cursor-target spring, the gliding highlight and the `.theming` colour crossfade |
| Motion | `Motion` enum (`none`/`subtle`/`expressive`) + `.app[data-motion="…"]` duration/easing token blocks; `@media (prefers-reduced-motion: reduce)` override in `app.css` |
| Persistence | `prefs.rs`: `<config dir>/gui.toml`, `theme = "<id>"`, written atomically (temp file + rename). Missing, malformed or unknown values give Runkit. Independent of `--config` and of the service config |
| Native window colour | `theme::window_bg(t, mode)` reads the palette's `bg0` (the dark palette in dark mode; must be `#rrggbb`) so there is no flash before CSS applies |

**Runtime flow.** `state.rs` keeps `theme_active` (saved) and `theme_preview` (unsaved). `GuiState::theme()` returns the preview, else the active one. Apply saves via `prefs::save` (a save error is a toast; the theme stays for the session). Revert drops the preview. Reset applies and saves the default.

## A2. Lumen (Scheme::Auto, Inset, Fluid, accents, Look controls)

- `Theme` has two extra fields: `palette_dark: Option<Palette>` (`None` for every theme except `Scheme::Auto`, where it is `Some` and `palette` is the light one) and `accents: bool` (default `false`). `Effects` has two extra bools, `glide_highlight` and `vibrancy`; every literal must set them.
- `root_style` emits `--lt-<token>` (light) and `--dk-<token>` (dark) for every theme, never the tokens themselves; app.css maps them by `data-scheme` (`light`, `dark`, or `auto` = light plus `@media (prefers-color-scheme: dark)`). Fixed-scheme themes emit their one palette as both copies. Every theme must emit the same property names, because Dioxus keeps an old inline property that the new style does not set (`every_theme_sets_the_same_inline_properties`). Tests: `palettes_meet_contrast` checks both palettes and all accents; `every_palette_token_is_mapped_for_light_dark_and_auto` checks the CSS mapping.
- gui.toml keys: `appearance = "auto|light|dark"` (`Mode`; only meaningful for Auto themes) and `accent = "blue|purple|pink|orange|green|graphite"` (`Accent`; only for themes with `accents: true`, which override accent/accent2/accent_hi/on_accent/soft in `Palette::with_accent`; `accent` is the fill under white text, `accent2` the text-safe variant). Each key falls back on its own; old files with only `theme` load.
- Look controls (Appearance screen, above the gallery): `.seg` (Auto/Light/Dark, gliding thumb) and `.swatch` dots, both `role=radiogroup` with roving tabindex and arrow keys, disabled with a reason for themes that lack the feature. Preview, Apply, Revert and Reset follow the theme semantics; keys `m`/`M` and `a`/`A`.
- `Layout::Inset` (`data-layout="inset"`): floating sidebar on a material, group headers (Monitor, Service, System; always in the markup, shown by inset CSS only), toolbar with large title and subtitle, one title per screen (`.dup-title` is visually hidden), segmented action clusters (`.op-group`, `display: contents` elsewhere), grouped dashboard panel, Uptime column hidden when empty or below 1000 px, icon rail below 860 px. `.mini[data-layout="inset"]` draws the miniature; Auto themes are drawn as two halves split vertically.
- `Motion::Fluid` (`data-motion="fluid"`): spring curves, short rise crossfade, sheet dialogs, sliding toasts; covered by the reduced-motion block.
- Effect tokens `highlight` (one pill per nav, toolbar or segmented group, `GLIDE_JS` in main.rs, fine pointer only, hidden under reduced motion) and `vibrancy` (backdrop blur inside an `@supports` guard, solid under `prefers-reduced-transparency`).
- `window_bg(t, mode)`: for `auto` it only reads `GTK_THEME` ending in `:dark` (a comment there marks the limit).

## A3. Material 3 Expressive (Layout::Rail)

- `Layout::Rail` (`data-layout="rail"`) is CSS only. Used by `material3-expressive` (`Scheme::Auto`, `accents: false`, effect `glow`, `Motion::Expressive`).
- Expanded navigation rail on the window surface: group headers (`.nav-group`) and a per-item pill (`.nav-item::before`, grows with a clip-path inset). The sliding `.nav-indicator` is hidden. Below 860 px the rail collapses to icon-over-label. Screen content sits on one rounded pane (`.main`).
- Tonal roles: window `--bg-2`, pane `--bg-0`. `accent_soft` and `accent2_soft` are OPAQUE secondary and tertiary container colours in this theme (other themes use translucent tints); the CSS uses them as solid fills.
- State layers are an inset `box-shadow` of `currentColor` at 8% (hover) and 12% (pressed), so they transition. Buttons morph from pill to `--r-1` on press, the one place `border-radius` animates; reduced motion keeps it constant.
- The press ripple (`::after` on `.btn` and `.row`) reuses `POINTER_JS`'s `--mx`/`--my`. It needs the `glow` effect and a fine pointer, and is hidden under reduced motion and forced colours.
- Local tokens on the rail root rule (`--pill`, `--r-join`, `--r-card`, `--ripple`, `--d-ripple`, `--state…`) instead of raw numbers.
- Below 860 px the rail collapses to `--rail-w: 88px`: icon over label, the pill (56x32) behind the icon only, group headers become hairline dividers.
- Selected rows use a local `--sel` (16% `--purple` mixed into `--bg-0`) so they differ from the tonal nav pill and buttons; `.op-group` is a connected button group (`--r-join` inner corners); Kill is an error-container button (`--err-soft` fill, `--err` text) set apart by spacing; filter chips stay on one scrollable line; pressed chips and the checked segment show a check glyph.
- Forced colours: the pane and nav get CanvasText borders, focus and selection use Highlight outlines, the ripple is hidden. `.mini[data-layout="rail"]` draws the miniature (nav on `--bg-2`, pane on `--bg-0`).

## B. Specification template

Copy, fill in, then implement the Rust literal below.

```markdown
### Theme: <name>
- id: <lowercase letters, digits, '-'; unique>
- name: <display name>
- description: <one sentence shown on the gallery tile>
- design direction: <what it is for, what it references, what it deliberately avoids>
- scheme: dark | light | auto (auto needs `palette_dark`)
- palette: <26 tokens, see table>
- typography (font_ui): <stack, with installed fallbacks ending in a generic family>
- spacing / density: comfortable | compact
- radius: [r1, r2, r3] px
- layout: sidebar | topbar | inset | rail | <new variant>
- component styling notes: <only if beyond tokens; each needs a CSS rule>
- visual effects: pointer_glow / cursor_target / ambient / scanlines / glide_highlight / vibrancy (true/false each)
- pointer interactions: <which effect, which elements, fine-pointer only>
- motion: none | subtle | expressive | fluid; transition/animation notes
- reduced-motion behaviour: <what remains (crossfade only, no movement)>
- accessibility: contrast ratios measured, state never by colour alone
```

**Palette tokens** (`Palette::tokens()` order; CSS variable in brackets):

| Field | Role |
|---|---|
| `bg0` [`--bg-0`] | App background; must be `#rrggbb` (used for the window colour) |
| `bg1`, `bg2`, `bg3` | Raised surfaces: panels, controls, selected/hover fills |
| `line`, `line_strong` | Subtle and strong borders |
| `text`, `text_dim`, `text_faint` | Primary, secondary, tertiary text |
| `accent` [`--purple`] | Primary accent (selection, primary button) |
| `accent2` [`--blue`] | Secondary accent; also `--info` |
| `accent_soft`, `accent2_soft` | Translucent tints of the accents |
| `on_accent` | Text on a solid `accent` |
| `glow` | Pointer glow colour |
| `accent_hi` | Hover/high variant of `accent` |
| `ok`, `warn`, `err` | Status colours |
| `ok_soft`, `warn_soft`, `err_soft` | Translucent status backgrounds |
| `backdrop` | Dialog backdrop |
| `shadow` | Shadow colour |
| `ring` | Focus/ring halo |
| `tint` | Faint surface tint |

The CSS names `--purple` and `--blue` are historical; they mean accent and accent2 in every theme.

**Rust skeleton** (every field of `Theme`, `Palette`, `Effects`):

```rust
Theme {
    id: "my-theme",
    name: "My Theme",
    description: "One sentence.",
    scheme: Scheme::Dark, // Scheme::Light, or Scheme::Auto with palette_dark: Some(..)
    palette: Palette {
        bg0: "#000000", bg1: "#000000", bg2: "#000000", bg3: "#000000",
        line: "#000000", line_strong: "#000000",
        text: "#000000", text_dim: "#000000", text_faint: "#000000",
        accent: "#000000", accent2: "#000000",
        accent_soft: "rgb(0 0 0 / 0.14)", accent2_soft: "rgb(0 0 0 / 0.14)",
        on_accent: "#000000", glow: "rgb(0 0 0 / 0.35)", accent_hi: "#000000",
        ok: "#000000", warn: "#000000", err: "#000000",
        ok_soft: "rgb(0 0 0 / 0.12)", warn_soft: "rgb(0 0 0 / 0.12)", err_soft: "rgb(0 0 0 / 0.13)",
        backdrop: "rgb(0 0 0 / 0.7)", shadow: "rgb(0 0 0 / 0.7)",
        ring: "rgb(0 0 0 / 0.1)", tint: "rgb(0 0 0 / 0.05)",
    },
    palette_dark: None, // Some(Palette{..}) only for Scheme::Auto
    accents: false,
    font_ui: "\"Name\", system-ui, sans-serif",
    radius: [3, 6, 10],
    layout: Layout::Sidebar, // Layout::Topbar, Layout::Inset, Layout::Rail
    density: Density::Comfortable, // Density::Compact
    effects: Effects { pointer_glow: false, cursor_target: false, ambient: false, scanlines: false, glide_highlight: false, vibrancy: false },
    motion: Motion::Subtle, // Motion::None, Motion::Expressive, Motion::Fluid
},
```

**Accessibility thresholds enforced by `palettes_meet_contrast`** (WCAG relative luminance contrast, every theme):

- `text` on `bg0` and on `bg1`: at least 7.0:1.
- `text_dim`, `text_faint`, `ok`, `warn`, `err`, `accent2`, each on `bg0`: at least 4.5:1.
- `accent2` and `text_dim` on `bg1`: at least 4.5:1.
- `on_accent` on `accent`: at least 4.5:1.
- `accents` themes: all of the above for every accent in `Accent::ALL`.
- `Scheme::Auto` themes: both palettes.

Color values in these checked fields must be `#rrggbb` (the test parses hex). `accent` on `bg0` and `line_strong` are not tested; still aim for at least 4.5:1 for text and 3:1 for UI boundaries, and verify manually.

## C. Implementation steps

1. **Inspect.** Read `theme.rs`, `views/appearance.rs`, and the `data-layout/density/motion/effects` sections of `app.css`. Look at the five existing themes (Runkit, Foundry, Paper, Lumen, Material 3 Expressive) as examples.
2. **Create the theme with existing interfaces.** Fill the literal from B and append it to `THEMES`. If layout, effects and motion already exist, no CSS is needed. Do not edit existing entries.
3. **New layout variant** (only if needed): add a `Layout` variant and its `as_attr` arm; add a `.app[data-layout="<x>"]` CSS block (including the density interplay and the `max-width: 859px` rule; the existing topbar collapses nav labels there, so check the layout at 660 px); add `.mini[data-layout="<x>"]` rules next to the existing ones so the gallery miniature shows the new layout.
4. **New effect or animation:** add a bool to `Effects` and a token in `Effects::attr`; add the field to every existing `Effects` literal (all `false`); add CSS under `.app[data-effects~="<token>"]`, gated by `@media (hover: hover) and (pointer: fine)` for pointer effects and neutralised under `prefers-reduced-motion`. JS is allowed only as static code compiled into `main.rs` (like `POINTER_JS`/`FX_JS`), must re-check the root's `data-effects`, reduced motion and pointer type, and must never read user input into styles. Add the effect to `effects_words` in `appearance.rs` so the tile chip names it. New motion profiles follow the `[data-motion="…"]` token-block pattern and must be covered by the reduced-motion override.
5. **Register.** Adding to `THEMES` is the registration. Keep ids lowercase `[a-z0-9-]`.
6. **Preview.** Automatic: the gallery renders a tile and a miniature shell using the theme's own tokens. Open Appearance and confirm the miniature renders correctly (nav placement, three rows, status bar, badges legible).
7. **Tests.**
   - Cover automatically (no edit, but must pass): `ids_are_sane_and_default_resolves`, `palettes_meet_contrast`, `root_style_and_window_bg` (all in `theme.rs`); `gallery_has_one_tile_per_theme_with_chips`, `appearance_lists_themes_and_marks_the_active_one` (`views/tests.rs`).
   - Must be updated: the `assert_eq!(THEMES.len(), 5)` in `ids_are_sane_and_default_resolves` (bump the count for each new theme); gallery chip assertions in `gallery_has_one_tile_per_theme_with_chips` if your effects or layout produce new chip text.
   - Add: a test for each new layout, effect token or motion profile (extend `stylesheet_guards_motion_and_effect_gates`, which asserts the CSS contains the layout, density, motion and effect selectors and the reduced-motion media query); a state or view test if behaviour changes.
   - Unrelated persistence tests: `roundtrip_and_fallbacks` (`prefs.rs`), `theme_preview_apply_revert_reset` and `theme_save_failure_keeps_the_theme_and_toasts` (`state.rs`), `appearance_keys_drive_the_gallery` (`keys.rs`) run unchanged.
8. **Verify.**
   - `just gui-check` (clippy `-D warnings`, `cargo test -p runkit-gui --all-features`, escalation grep guard).
   - `just ci` (whole workspace).
   - Run it against a throwaway config: `XDG_CONFIG_HOME=$(mktemp -d) just gui -- --root <fixture root>`. Preview and apply the theme, restart, confirm it persists; delete or corrupt `gui.toml` and confirm Runkit returns.
   - Screenshots of Services, Details and Appearance at 1280, 900 and 660 px wide, in the new theme. Check keyboard focus rings, selected rows and badges. Also test with `prefers-reduced-motion: reduce`.

## D. Design guidelines

- A theme has a stated design direction.
- Gradients and decorative effects only where they carry meaning. No hardcoded colours, sizes or durations in CSS: use the palette, radius, density and motion tokens.
- Never convey state by colour alone: keep text labels, icons or shape alongside status colour (the badges and the "Active" / "Previewing" marks use words).
- Respect `prefers-reduced-motion`: no movement, only short fades. Pointer effects only for a fine, hovering pointer. Keep forced colours working.
- Keep contrast at or above the thresholds in B for every state, including hover and selection.

## E. Rules for changes

- Use the architecture above: a `Theme` entry in `THEMES`, tokens and the existing attributes. No parallel theming mechanism, external theme files or user-supplied CSS or JS.
- Themes are presentation only and never change privileges or service management: the names the CI guard rejects in `runkit-gui/src` (`Escalator`, `run_privileged`, `exec::`, `Request::Overlay`) stay out; see `just gui-check`.
- Every new theme needs a working gallery preview, miniature included.
- Everything must pass `just gui-check` and `just ci`.
- Update the theme list in the README, and `docs/keys.md` if keys change.
