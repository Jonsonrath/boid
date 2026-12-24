# Layout picker

A frosted-glass picker for MangoWC's tiling layouts, written in Quickshell. **Super+Shift+N** opens it on the focused monitor. Super+N still cycles layouts as before.

```
layout-picker/            installed as ~/.config/quickshell/mango-layouts/
├── shell.qml             entry: panel window, header, grid, footer, keyboard handling
├── MangoIpc.qml          MangoWC adapter: every mmsg call lives here, no visuals
├── Layouts.js            titles, descriptions and preview geometry per layout name
├── LayoutCard.qml        one card: preview, name, symbol, description, states
├── LayoutPreview.qml     the miniature screen with its windows
└── Theme.qml             design tokens (colours, spacing, radii, type, motion)
```

## How it talks to Mango
| What | Command | Notes |
|---|---|---|
| Supported layouts | `mmsg get layouts` | The grid is built from this list, so a Mango upgrade that adds a layout shows up on its own (with a generic preview until `Layouts.js` knows it). |
| Current layout, monitor, tag | `mmsg watch all-monitors` | An event stream: one JSON line per change, nothing is polled. The monitor with `"active":true` is the focused one. |
| Switch | `mmsg dispatch setlayout,<name>` | Applies to the focused monitor's current tag. |

`setlayout` replies `{"success":true}` even for names it doesn't know. So the picker only counts a switch as done when the watch stream reports the new `layout_symbol`, and then it closes. If that doesn't arrive within 1.5 s, or mmsg exits non-zero, the footer shows the error and the picker stays open. If Mango can't be reached at all (no `MANGO_INSTANCE_SIGNATURE`, or mango isn't running), the panel says "Not connected" and shows no layouts.

`MangoIpc.qml` only imports `QtQuick` and `Quickshell.Io`, and the UI only reads its properties and calls `setLayout()`.

## Keys
| Key | Action |
|---|---|
| Super+Shift+N | open; press again to close |
| ←↑↓→ or h j k l | move the selection (it starts on the active layout) |
| Enter / Space | apply the selected layout |
| Click | apply that layout |
| Esc, or click outside | close without changing anything |

## Glass
The panel is a tinted, translucent surface with a top sheen and a specular rim. The blur behind it comes from Mango (SceneFX), not from Qt:
- `blur_layer=1` in `config.conf` turns on blur for layer surfaces. Noctalia's layers keep `no_blur:1` (`rules.conf`), so they look the same as before.
- SceneFX uses the surface's alpha as the blur mask. The picker is one fullscreen layer that is fully transparent except for the panel, so only the panel's rounded shape is frosted. For the same reason the panel has no soft drop shadow: a shadow would be frosted too and show up as a halo.
- With `blur_optimized=1` (already set) the blur samples the wallpaper, not the windows behind the panel. It costs almost nothing.
- `layer_rule=no_shadow:1,no_animation:1,layer_name:^mango-layouts$`: the picker runs its own 200 ms fade and scale, so Mango's layer animation and shadow are switched off for it.

Fallbacks, set as environment variables (for example in `config.conf` with `env=`):
- `MANGO_LAYOUTS_SOLID=1`: a near-opaque panel, for when blur is off or too costly. The default tint is 50%, so it stays readable without blur too.
- `MANGO_LAYOUTS_REDUCED_MOTION=1`: no transitions.

The accent colour is `focus_color` from `~/.config/mango/colors.conf` (matugen, follows the wallpaper). It falls back to blue if that file is missing.

## Install
Dependencies: `quickshell` (0.3+, Qt 6), `mmsg` (ships with mango), `flock` (util-linux), `pkill` (procps-ng). The Inter font is optional; Qt substitutes a font if it's missing.

Void Linux:
```
sudo xbps-install -S quickshell util-linux procps-ng
```
If `xbps-query -Rs quickshell` finds nothing in your repos, build it from https://git.outfoxxed.me/quickshell/quickshell (CMake, Qt 6 base/declarative/wayland, wayland-protocols).

Void: `quickshell` from the official repo.

Then, from the repo root:
```
cp -r mango/layout-picker ~/.config/quickshell/mango-layouts
cp mango/{config.conf,binds.conf,rules.conf} ~/.config/mango/
mmsg dispatch reload_config
```
Try it without the keybind: `qs -c mango-layouts`, or `qs -p mango/layout-picker` straight from the repo.

## Design notes
- It runs only while it's open: the keybind starts `qs -c mango-layouts`, and the process quits on close. There's no daemon and no idle cost. `flock` stops a double press from starting two copies. Noctalia is a native program, not Quickshell, so this is the only Quickshell instance.
- The previews follow Mango's own arrange code (`src/layout/*.c`): grid fills rows and centres the short last row, fair puts the extra windows in the right-hand columns, deck keeps one visible stack card, and scroller shows windows running off both edges. Every `vertical_*` preview is the transposed horizontal one.
- The previews use the focused monitor's aspect ratio (clamped to 1.2–2.4), so on an ultrawide they look ultrawide. The grid uses up to 7 columns and drops columns on narrow outputs.

## Limitations
- `setlayout` always targets the focused monitor's current tag. The picker opens on that monitor, so what you see is what changes.
- Mango has no event or query for "blur is enabled", so the solid fallback has to be switched on by hand.
- A layout not listed in `Layouts.js` gets a single-window placeholder preview and a generic description.
- Only the open/switch/close flow was tested here, on one 1727×1151 (scale 1.67) laptop panel. It wasn't tested on an ultrawide or a second monitor.
