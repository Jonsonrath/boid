# MangoWC + Noctalia (Void)

```
~/.config/mango/
├── config.conf   env, startup, monitor, input, layout, appearance (sources the two below)
├── binds.conf    keys, mouse, gestures, lid, resize mode
├── rules.conf    window + layer rules
├── colors.conf   generated border colours (matugen), do not edit
├── matugen/      matugen config.toml + colors.conf template
├── overview/       Super+Tab window overview (Quickshell), see overview/README.md
└── README.md
```
Border colours come from matugen (dark mode, `scheme-vibrant`, most saturated source colour), run on Noctalia's current wallpaper. The focused border uses the palette's primary colour and unfocused borders use `outline_variant`. `scripts/mango-matugen-borders` runs at Mango startup and from Noctalia's `wallpaper_changed` hook (`~/.config/noctalia/50-mango-borders.toml`). Mango reloads as soon as `colors.conf` changes. If `colors.conf` is missing, the static colours in `config.conf` are used instead.

## Session (Void)
- Log in through noctalia-greeter (greetd) and pick **Mango (Boid)**; it runs `/usr/local/bin/mango-session` (dbus-run-session + mango).
- Mango starts PipeWire and Noctalia once (`exec_once`). A config reload never starts a second copy, and Noctalia exits when Mango quits.
- Noctalia handles the bar, launcher, notifications, wallpaper, OSDs, lock, idle (lock after 10 min) and polkit. It uses its native Mango backend over `MANGO_INSTANCE_SIGNATURE`.
- Portals: `mango-portals.conf` (wlr for screencast and screenshots, gtk for the rest). The session env is pushed to the D-Bus activation environment at startup (no systemd).
- Lid: closing it locks through Noctalia; elogind's system-wide policy (`/etc/elogind/logind.conf.d/`) suspends afterwards.

## Keys
| Keys | Action |
|---|---|
| Super+Q | kitty |
| Super+Space | Noctalia launcher |
| Super+C | close window |
| Super+T / F / Shift+F | float / fullscreen / maximize |
| Super+Arrows | focus in that direction |
| Super+Shift+Arrows | swap tiled window in that direction (floating: move) |
| Super+J / K | focus next / previous |
| Super+H / L | move the split edge left / right (50/50 split: L widens the left window) |
| Super+Shift+H / L | move the split edge up / down |
| Super+R | resize mode: hjkl or arrows, Esc or Return to leave |
| Super+D | flip the current split between horizontal and vertical |
| Super+N | cycle layouts: dwindle → tile → monocle (tabs) → deck → scroller |
| Super+Shift+N | layout picker: every Mango layout with a preview (press again to close) |
| Super+1–9 | view tag |
| Super+Shift+1–9 | send window to tag (you stay where you are) |
| Super+Tab | window overview: every window on every tag. Click or Enter to go there, middle click or × to close one, G to group by workspace (press again to close) |
| Super+Shift+Tab | previous tag |
| Super+^ (key left of 1) | workspace overview of occupied tags |
| Alt+Tab | Noctalia window switcher |
| Super+Shift+minus / Super+minus | send to scratchpad / show scratchpad |
| Super+Ctrl+Arrows | join the neighbour into a tab group |
| Super+Ctrl+J / K | next / previous tab in the group |
| Super+G | leave the group |
| Super+Alt+←/→, +Shift | focus monitor / move window to monitor |
| Super+B / S / , / Esc | bar / control center / settings / lock |
| Super+V / W / E | clipboard / wallpaper / files |
| Print or Super+Shift+S | drag a rectangle, screenshot only that area (clipboard + file) |
| Shift+Print / Ctrl+Print | screen / window screenshot |
| Volume, brightness, media keys | Noctalia (these work on the lock screen too) |
| Super+Shift+Ctrl+R / C | reload config / exit Mango |
| Super+drag left / right | move / resize |
| 3-finger swipe ←/→ | next / previous occupied tag |
| 3-finger swipe ↑/↓ | overview on / off |
| 4-finger swipe ←/→ | focus window right / left |

## Notes
- **Layout:** `dwindle` is the default on every tag. It alternates horizontal and vertical splits automatically. Mango has no sway-style manual split tree, and Super+D is the nearest equivalent.
- **Swallowing:** GUI apps launched from kitty replace the kitty window until they close (`is_term` on kitty).
- **Gaps and borders:** 12 px inner and outer gaps and 2 px borders, kept even with a single window.
- **Frosted glass:** unfocused windows are 88% opaque with a light blur behind them. The focused window is fully opaque, so SceneFX draws no blur on it. Opacity and border colour fade over 150 ms when focus changes. Video players stay opaque, and layer blur is on (`blur_layer=1`) for the layout picker and the window overview, and Noctalia's own surfaces are excluded from it by their `no_blur` layer rule.
- **Reliable Super+N:** `focus_on_activate=0` stops an app's focus request (Claude/Electron on XWayland sends one when it is moved or left) from pulling the view back to its tag. Such apps get the urgent border instead. `allow_shortcuts_inhibit=0` means no focused app can swallow compositor shortcuts. The trade-off is that VMs and remote desktops can't capture Super either.
- **Keyboard:** German layout. Bindings resolve through it, so `minus` and `comma` are the keys labelled with those characters on a German keyboard.
- **Touchpad:** tap to click, clickfinger, natural scrolling off. Touchpad changes need a relogin.

## Not supported in Mango
- **Named workspaces:** tags are numbered 1–9 only.
- **Dynamic workspaces:** the tags always exist. The gestures and Super+scroll skip empty tags.
- **Display profiles:** there are no display profiles. `monitor_rule` is applied at startup and when a monitor is plugged in. Unknown monitors use their preferred mode and are placed automatically.
- **Battery-aware behaviour:** this is left to Noctalia's power profiles and logind.

## Useful commands
```
mango -p                         # validate the config
mmsg get focusing-client         # app_id/title for window rules
mmsg get all-layers              # layer names for layer_rule
mmsg dispatch <func>,<args>      # call any compositor function
```

## Install on Void
Shipped by the ISO in the user skeleton (`config/desktop/skel/`): `~/.config/mango`, `~/.config/quickshell/mango-layouts` (Super+Shift+N picker), `~/.config/noctalia`. Border colours: `/usr/local/bin/mango-matugen-borders` (matugen). The Super+Tab overview runs in place from `~/.config/mango/overview`.

## Auto-sync to GitHub (NOT enabled)
The Fedora setup had `mango-git-autosync` (a systemd user timer that ran `git add -A mango`, commit and push every minute). It is **not** shipped enabled and the systemd units are not ported. The script is kept under `/usr/share/doc/void-iso/mango-autosync/` for reference. Read docs/config-migration.md (section "Mango autosync") before enabling anything: the script has no secret guard of its own.
