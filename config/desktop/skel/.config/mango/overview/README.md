# Window overview

A frosted-glass overview of every open window, on every tag and monitor, written in Quickshell. **Super+Tab** opens it on the focused monitor and pressing it again closes it. It looks like the layout picker because it uses the same `Theme.qml` (a symlink to `../layout-picker/Theme.qml`).

```
overview/                 run in place: qs -p ~/.config/mango/overview
├── shell.qml             entry: dimmer, panel, header, grid, footer, keyboard handling
├── MangoClients.qml      MangoWC adapter: every mmsg call lives here, no visuals
├── WindowCard.qml        one window: snapshot, app icon and name, title, workspace badge
└── Theme.qml -> ../layout-picker/Theme.qml
```

## How it talks to Mango
| What | How | Notes |
|---|---|---|
| Window list | `mmsg watch all-clients` | An event stream: mango sends the whole list again on every change, so windows that open, close, move or retitle while the overview is open show up right away. |
| Monitors, active tags | `mmsg watch all-monitors` | The monitor with `"active":true` gets the overview. Tags you are looking at get a green badge. |
| Previews | `grim -T <foreign_toplevel_id>` | One snapshot per window when its card appears, through mango's `ext-image-copy-capture` + `ext-foreign-toplevel-image-capture-source`. This works for windows on hidden tags too. About 760 px wide JPEGs in `$XDG_RUNTIME_DIR/mango-overview/`, deleted when the overview closes. |
| Focus | `mmsg dispatch focusid client,<id>` | Mango switches to that window's monitor and tag and focuses it (it also brings back scratchpad and minimised windows). The overview closes once mmsg returns success. |
| Close | `mmsg dispatch killclient client,<id>` | Mango asks that window to close, like Super+C. An app with unsaved work can still show its own dialog. The card disappears when the watch stream reports the window gone. |

Why snapshots and not live video: Quickshell 0.3.2 can only capture single windows over Hyprland's `hyprland-toplevel-export` protocol, which mango doesn't have. Its `ScreencopyView` reports "non captureable object" for a toplevel here. `grim` already speaks the ext protocol, and opening the overview takes a fresh snapshot, so the previews are current when you look at them.

App names and icons come from the `.desktop` file matched to the window's `app_id` (`DesktopEntries.heuristicLookup`). Without one, the overview shows the raw `app_id`.

## Keys and mouse
| Input | Action |
|---|---|
| Super+Tab | open; press again to close |
| ←↑↓→ or h j k l | move the selection (it starts on the focused window) |
| Enter / Space | go to the selected window |
| Delete / x | close the selected window |
| G | switch between one grid and one box per workspace |
| Esc | close the overview |
| Hover | selects the card under the pointer and shows its × |
| Left click on a card | go to that window |
| Middle click on a card, or click its × | close that window; the overview stays open |
| Mouse wheel | move the selection forward / back |
| All / Workspaces switch (header) | same as G |
| Click outside the panel | close the overview |

Hover only counts once the pointer moves. A cursor that happens to rest where a card appears doesn't take the selection away from the focused window.

Super+Tab used to switch to the previous tag. That is now **Super+Shift+Tab**.

## Views
- **All:** one grid of every window, sorted by monitor, then workspace, then position on screen. Each card has a workspace badge.
- **Workspaces:** one box per workspace with a header ("Workspace 3", window count), the same order. Boxes flow left to right and wrap. The box of a workspace on screen gets a green dot and rim. ↑/↓ move through a box's rows and then on to the box above or below, ←/→ and the wheel step through all windows in order.

The view you pick is saved in Quickshell's state folder (`~/.local/state/quickshell/by-shell/<id>/view`), so the overview opens in it next time. Switching views reuses the snapshots it already took.

A window on several tags (2+3) gets its own "Workspace 2+3" box.

## Look
- The panel is the layout picker's glass: a 50% dark tint, top sheen, specular rim and 24 px corners, frosted by mango's layer blur (`layer_rule` for `mango-overview` in `rules.conf`).
- Behind it, a separate full-screen layer (`mango-overview-dim`) darkens the screen by about 27%. It has `no_blur:1`, so the wallpaper and windows stay visible and sharp around the panel. It has an empty input region, so every click goes to the panel layer whichever of the two mango stacks on top.
- The green comes from `focus_color` in `colors.conf` (matugen, follows the wallpaper). It marks the focused window's border, the selection ring and badges for tags on screen.
- Cards keep each window's real aspect ratio inside a box shaped like the monitor. The grid picks the column count that gives the largest previews in about 85% of the screen, with cards between 120 and 380 px wide.
- `MANGO_LAYOUTS_SOLID=1` and `MANGO_LAYOUTS_REDUCED_MOTION=1` work here too, because they live in the shared `Theme.qml`.

## Multiple monitors
The overview opens on the focused monitor and lists the windows of all monitors, sorted by monitor, then tag, then position. With more than one monitor, badges read `<output> · <tag>`. Picking a window on another monitor moves focus there.

## Install
Dependencies: `quickshell` (0.3+), `grim` (1.5+ for `-T`), `mmsg` (ships with mango), `flock` (util-linux), `pkill` (procps-ng).

There's nothing to copy: the keybind runs the overview from there. After pulling:
```
mmsg dispatch reload_config
```
Try it without the keybind: `qs -p ~/.config/mango/overview`.

On a machine where `~/.config/mango` is a copy and not a symlink, copy `overview/` and `layout-picker/` side by side, because the `Theme.qml` symlink points one folder up.

## Limitations
- Previews are snapshots taken when the overview opens, not live video (see above).
- Windows with no buffer (for example a minimised window on some clients) keep the app icon in place of a preview.
- Tested on one 1727×1151 (scale 1.67) laptop panel, keyboard through wtype and mouse (hover, click, ×, middle click, wheel, click outside) through ydotool. Not tested on a second monitor.
