# Keys

Press `?` in runkit for the same list. Keys are shown as typed; `Ctrl-U` clears a text box.

## Everywhere

| Key | Action |
|---|---|
| `1` to `9` | Screens: 1 Dashboard, 2 Services, 3 Details, 4 Logs, 5 Config, 6 Diagnostics, 7 Settings, 8 xbps-src, 9 Snapshots |
| `Tab` / `Shift-Tab` | Next / previous screen |
| `?` or `F1` | Help (`Esc` goes back) |
| `Esc` | Back to Services |
| `r` | Refresh now |
| `q` or `Ctrl-C` | Quit |

While a search box or a settings value is being typed into, every key goes to the box, including `q`, digits and `?`. Only `Ctrl-C` still quits. Details, Logs and Config need a service: open them from the Services list (or with `3`, `4`, `5` while a row is under the cursor there).

The Dashboard (1) has no keys of its own. Diagnostics (6) scrolls with `Up` / `Down`, `j` / `k`, `PgUp` / `PgDn`, `Home` or `g`, `End` or `G`.

## Services (2)

It opens on the System on filter. "On" means enabled: **System on** are the services the computer starts at boot, **My own on** the services in your own service folder (for example `~/.config/service`), run as you. A system service you enable yourself, such as docker, is under System on.

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | Move the cursor |
| `PgUp` / `PgDn` | Move 10 rows |
| `Home` or `g` / `End` or `G` | First / last row |
| `Enter` or `i` | Details of the row |
| `l` | Logs of the row |
| `C` | Config files of the row |
| `/` | Search by name. `Enter` keeps the search, `Esc` clears it |
| `f` / `F`, `Right` / `Left` | Next / previous filter: All Services, System on, My own on, Available, Running, Stopped, Failed/Problems |
| `s` / `S` | Next sort column / reverse the order |
| `Space` | Select or unselect the row |
| `*` | Select all visible rows (again: clear the selection) |
| `Esc` | Clear the search, then the selection |
| `P` | Show the service directory path (runkit does not open it) |
| `U` | Read the state of enabled system services as root (status snapshot, see below) |

Protected and infrastructure services cannot be selected for bulk actions. The infrastructure service (the user `turnstile-ready`) is listed only under All Services.

### Status snapshot (`U`)

The state of system services is read from the process list without root ([permissions](permissions.md#what-needs-root)). `U` opens the confirmation dialog for a read-only script that reads their state as root, with one prompt from sudo, doas or pkexec. It runs only when you press `U` and confirm, never at startup, and is not available with `--root`. The state it reads is shown for 30 seconds; nothing is changed. If the dialog stays open for more than 30 seconds, confirming it only asks you to press `U` again. The run is recorded in the audit log as kind `status`.

## Operations

Start, stop, restart and the other `sv` actions are refused, before anything runs or asks for a password, for a system service that is not enabled and has no `runsv` (`sv` could only fail): enable it with `e`. Enabling also starts it, unless the unit has a `down` file: then start it afterwards. In the GUI that notice has an Enable button, which does the same as `e`. A service enabled only in another runlevel is refused with its own message.

On the Services list they act on the selection, or on the row under the cursor when nothing is selected. On Details they act on that service. runkit plans the operation and opens the confirmation dialog before anything runs.

| Key | Action |
|---|---|
| `u` | Start (up) |
| `d` | Stop (down) |
| `R` | Restart |
| `H` | Reload (sends HUP) |
| `O` | Once: start without restarting it |
| `p` | Pause |
| `c` | Continue |
| `K` | Kill: stops the service first, so it stays down |
| `e` | Enable: default runlevel for system services, the user service directory for user services |
| `D` | Disable |

Disabling stops a running service. A service that ignores SIGTERM can be left running without supervision; `K` ends it.

## Details (3)

The operation keys above, plus:

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | Scroll |
| `l` | Logs |
| `C` | Config files |

## Logs (4)

Follows the `current` file of the first log directory of the service. `[` goes back one page at a time, through the rotated `@*` files too, and `]` comes forward again; a compressed file is named, not shown. Older lines are not available for lines from the system log. Long lines are wrapped, with the following rows indented; scrolling moves by screen row. A service without a log of its own (no `log/`, or a logger that writes to syslog) shows its lines of the system log instead, under a heading that says what they were filtered by; see [permissions](permissions.md#logs).

| Key | Action |
|---|---|
| `/` | Search (type, `Enter` keeps it, `Esc` clears it) |
| `n` / `N` | Next / previous match |
| `Space` or `p` | Pause / resume following |
| `[` / `]` | Older / newer page (`]` on the newest page follows the log again) |
| `Up` / `Down`, `j` / `k` | Scroll by one row into older lines; `End` returns to the newest |
| `PgUp` / `PgDn` | Scroll 10 rows |
| `Home` or `g` | Oldest line in the buffer |
| `End` or `G` | Back to following the newest line |
| `Esc` | Clear the search, then go back |

## Config (5)

Read-only view of the files of the service: `run`, `finish`, `check`, `conf`, `down`, `log/*` and `control/*`, whichever exist. Nothing is executed.

| Key | Action |
|---|---|
| `Up` / `Down`, or `Left` or `H` / `Right` or `h` | Previous / next file |
| `j` / `k` | Scroll the text |
| `PgUp` / `PgDn` | Scroll 10 lines |
| `Home` or `g` / `End` or `G` | Top / bottom of the text |
| `r` | Re-read the files |
| `Esc` | Back |

## Help

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | Scroll |
| `PgUp` / `PgDn` | Scroll 10 lines |
| `Home` / `End` | Top / bottom |
| `Esc` | Go back |

## Settings (7)

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | Select a setting |
| `Enter` or `e` | Edit `poll_ms` or `user_svdirs`. On `escalate`, cycle auto, sudo, doas, pkexec |
| `Enter` (while editing) | Save and apply. A bad value keeps the box open |
| `Esc` (while editing) | Cancel the edit |

Saving rewrites the config file and comments are not kept. `user_available` is read-only here; edit the file. Nothing is changed when runkit was started with `--config`. An escalator forced with `--escalate` or `RUNKIT_ESCALATE` is never written to the file.

## xbps-src (8)

Packaging from a void-packages checkout; see [XBPS_SRC.md](XBPS_SRC.md). `Left` / `Right` switch between the four tabs (Overview, Packages, Generator, Builds).

Overview:

| Key | Action |
|---|---|
| `b` | Bootstrap (`./xbps-src binary-bootstrap`), after confirmation |
| `c` | Clone void-packages; only when no checkout is found and the path does not exist |
| `p` | Set the checkout path for this session (Enter applies, Esc cancels, `Ctrl-U` clears) |
| `r` | Reload |

Packages:

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | Move the cursor |
| `PgUp` / `PgDn`, `Home` or `g` / `End` or `G` | Move 10 rows; first / last row |
| `/` | Filter by name (type, `Enter` keeps it, `Esc` clears it) |
| `b` or `Enter` | Build the selected package, after confirmation |
| `E` or `e` | Open the template in `$EDITOR` |

Generator:

| Key | Action |
|---|---|
| `Up` / `Down`, `j` / `k` | Move between fields |
| `e` or `Enter` | Edit the field (`Enter` or `Esc` stops). On the build_style row, cycles the style |
| `Space` | Cycle build_style (on its row) |
| `a` | Show or hide the advanced fields |
| `s` | Validate and save the template (asks before replacing an existing one) |

Builds:

| Key | Action |
|---|---|
| `x` | Cancel the running build, after confirmation |
| `h` | Show or hide the build history |
| `Up` / `Down`, `j` / `k`, `PgUp` / `PgDn`, `Home` / `End`, `g` / `G` | Scroll the output (`End` follows the newest line). In the history: move, `Enter` opens the log, `Esc` closes the history |

## Snapshots (9)

Needs snapper with a config for `/`; see [SNAPSHOTS.md](SNAPSHOTS.md). Every action opens the confirmation dialog, loading the list included.

| Key | Action |
|---|---|
| `r` | Load the list again |
| `c` | Create: type a description, `Tab` marks it important, `Enter` goes on, `Esc` cancels |
| `Up` / `Down`, `j` / `k`, `PgUp` / `PgDn`, `Home` or `g`, `End` or `G` | Move the cursor, or scroll a comparison |
| `Enter` or `p` / `f` | Compare packages / files with the running system (`Esc` returns to the list) |
| `E` | Change the description |
| `!` | Mark important or not important |
| `x` | Delete |
| `B` | Roll back, used from the next boot |

## Confirmation dialog

| Key | Action |
|---|---|
| `Enter` or `y` | Run exactly what is shown |
| `Esc` or `n` | Cancel; nothing changes |
| `Up` / `Down`, `PgUp` / `PgDn` | Scroll |
| the text shown, then `Enter` | Protected services (the service name), rolling back and deleting an important snapshot: type it to confirm (`y` and `n` are then typed into the box; `Esc` cancels) |

Keys are ignored for a moment after the dialog opens, so type-ahead cannot confirm it. The dialog lists each step, the warnings, and any privileged script verbatim. Protected services are `udevd`, `agetty-*`, `sulogin`, `dbus`, `elogind`, `turnstiled`, the user `turnstile-ready`, and `sshd` when runkit runs in an SSH session (`SSH_CONNECTION` is set).

## Symbols

State: `+` running, `=` paused, `~` finishing, `-` stopped, `.` no supervisor, `?` unknown or no access. Enabled: `+` enabled, `-` disabled, `~` active only (not in the default runlevel), `!` broken link. `*` selected, `!` problem detected (see Details).

## GUI (`runkit-gui`)

The desktop GUI uses the same keys with these differences:

| Key | GUI behaviour |
|---|---|
| `Tab` / `Shift-Tab` | Native focus order (buttons, inputs, rows); they do not switch screens. Click a navigation entry or press `1` to `9` |
| `s` / `S` | On Services: next sort column / reverse, as in the TUI. A click on a column title sorts by it, a second click reverses. There is no PID column |
| `Space`, `*` | On Services: tick the selected service, or all listed ones (or use the check boxes). The action keys and buttons then act on the ticked services that are listed; `Esc` clears the search, then the ticks. Protected services cannot be ticked. At most 16 steps that need administrator rights go in one request |
| `Enter`, `Space` on a focused button or check box | On Services they press that button or box |
| `Ctrl-Q` | Quit (also closing the window). A bare `q` and `Ctrl-C` do nothing, so copying text is safe |
| `1` to `9`, `0` | Same screens (`0` Snapshots, `7` Settings, `8` Appearance, `9` xbps-src); 3, 4 and 5 need a selected service |
| `9` xbps-src | Packaging group. Buttons and fields, no keys of its own besides `r` (reload the repository) and the arrows, `PgUp` / `PgDn`, `Home` / `End`, which scroll lists and output. `j`, `k`, `g` and `G` are not used there. See [XBPS_SRC.md](XBPS_SRC.md) |
| `/` | Go to Services and focus the search box |
| `Up` / `Down`, `j` / `k`, `PgUp` / `PgDn`, `Home` / `End` | Move the selection |
| `Left` / `Right` | On Services: previous / next filter, as in the TUI (not while the search box or a dialog has the focus) |
| `Enter` or `i` | Details of the selected service |
| `Esc` | Closes the open dialog; leaves a text box; otherwise clears the search, then returns to Services |
| `r` | Refresh (on Logs it re-reads the file once, on Config it reloads the file list) |
| `?` or `F1` | Help overlay (also the `?` button) |
| `u d R H O p c K e D` | The operation keys of the TUI, on Services and Details (also buttons) |
| `l`, `C` | Logs, Config of the selected service. Logs has Older and Newer buttons (`[`, `]`), a Follow toggle and a Reload button; Config lists the files and shows the chosen one |
| Appearance (`8`): `j` / `k`, `Up` / `Down` | Preview the previous or next theme (the whole app re-themes; not saved yet) |
| Appearance: `m` / `M`, `a` / `A` | Cycle the light/dark mode forward or back, and the accent colour (only when the shown theme offers them: Lumen). Previewed, not saved until `Enter` |
| Appearance: `Left` / `Right` (or `Up` / `Down`) on the Auto/Light/Dark control or an accent dot | Select the previous or next option (roving focus; these do not change the theme) |
| Appearance: `Enter` | Apply the previewed theme and save it |
| Appearance: `Esc` | Revert an unapplied preview |

Not in the GUI: `P`, and `U` (the status snapshot needs root; the state shown comes from the process list). Every key is swallowed while a text box has focus or a dialog is open (only `Esc` and `Ctrl-Q` still work).

Every operation is planned and confirmed in a dialog, as in the TUI. Steps that need administrator rights are listed in that dialog; after confirming, polkit asks for authorisation and `runkit-helper` runs them ([SECURITY.md §7](SECURITY.md#7-gui-privileged-operations)). A progress dialog stays up until it finishes, then a report lists each step. If pkexec, the helper or its policy is missing (or `--root` is used), the GUI shows a notice and runs nothing, not even the steps that would not need root; do those in the terminal UI (`runkit`, same key).
