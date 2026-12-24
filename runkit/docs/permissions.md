# Permissions

Short user-facing summary. The full design, including the threat model and the checks runkit runs before any privileged step, is in [SECURITY.md](SECURITY.md).

## What needs root

| Action | System services | User services |
|---|---|---|
| List, details, links, description | No | No |
| Read state (running, pid, uptime) | No: read from the process list (`/proc`), see below | No |
| Start, stop, restart, reload, once, pause, continue, kill | Yes | No |
| Enable, disable | Yes | No |
| Read logs | No, see [Logs](#logs) | No |

Snapshots, the list included, always need root: see [SNAPSHOTS.md](SNAPSHOTS.md).

User services are run by you, so runkit never escalates for them.

`supervise/` of a system service is readable by root only, so runkit reads the state, pid and uptime of the service and its logger from `/proc`; Details says so. The process list does not show whether a service is wanted up, whether it got a TERM, or how long it has been down, and a `finish` script that has `exec`ed another program looks like a running service. A service that crashes at once mostly shows as stopped and may not be flagged as a crash loop without `U`. When the service and its logger cannot be told apart, both show as running without a pid.

When state cannot be read at all (`/proc` mounted with `hidepid`, or only one process of a logged service that neither script names), the row shows `? no access`. The Running and Stopped filters hide those rows and the list says how many are hidden. After a privileged operation, the state of the services it touched is shown from that run for about 30 seconds.

## Escalation

- Start runkit as your own user. It refuses to start as root (unless `--root` is given).
- The escalator is the first that applies of: `--escalate`, then `RUNKIT_ESCALATE`, then `escalate` in the config file. If one of those names a tool that is not installed, runkit does not fall back to another. With none set, runkit looks for `sudo`, then `doas`, then `pkexec`, in `/usr/bin` and `/bin` only (never `$PATH`).
- Before a privileged step runs, the confirmation dialog shows the exact script. The script is sent to `<escalator> /bin/sh -s` on standard input; no script file is created.
- The escalator asks for your password on the terminal. Ctrl-C, Ctrl-Z and Ctrl-\ are ignored while it runs.
- Afterwards runkit shows the result and waits for Enter. If the step failed, the batch stops there and later steps are skipped. The state may be partly changed; runkit refreshes it.
- runkit never tries another escalator on its own. If authentication fails, nothing ran, and you can retry.
- `--root PATH` turns privileged actions off.

## Desktop GUI

The GUI (`runkit-gui`) does not use the script or `sudo`. After you confirm, it starts `/usr/libexec/runkit-helper` through `pkexec`, and polkit asks for an administrator password in its own dialog, every time. The helper performs only the listed operations (enable, disable, admin-down, and the `sv` commands). It needs `pkexec`, the helper and its policy installed (see the README); without them the GUI tells you to use the terminal UI. It also needs running `dbus` and `polkitd` services, a polkit agent in your session and an active local session (elogind); without those, authorisation fails and nothing runs. Details and limits: [SECURITY.md §7](SECURITY.md#7-gui-privileged-operations).

## Config

File `~/.config/runkit/config.toml` (or `$XDG_CONFIG_HOME/runkit/config.toml`). A missing file means defaults; unknown keys are ignored. Paths must be absolute or start with `~/`.

- `poll_ms`: refresh interval, default 2000. Values outside 100 to 60000 are clamped.
- `escalate`: `sudo`, `doas` or `pkexec`. Unset means auto-detect.
- `user_svdirs`: extra user service directories.
- `user_available`: reserved for user service definitions (default `~/.config/sv` and `~/.local/share/sv`); not used yet.

User service directories are looked for in `$SVDIR` (if absolute), `~/.config/service`, `~/service`, then `user_svdirs`. A directory is used only if it exists, is owned by you and is not one of the system service locations.

## Logs

The Logs screen reads the log file as your user. runkit does not escalate to read logs; a file you cannot read shows an error, and it refuses log files that are symlinks. A service without a log of its own shows its lines of the system log. That needs the package `socklog-void`, the service `socklog-unix` enabled, and your user in the group `socklog` (`sudo usermod -aG socklog $USER`, then log in again): `/var/log/socklog` is `2750 root:socklog`.

The lines are picked by program name (the `vlogger -t` name and the program `run` starts; for sshd also `sshd-session` and `sshd-auth`) and by the PID of the running process; the heading says so. A name that is also the name or program of another enabled service is not used, and a user's service is never matched by its program name. Anyone on the machine can write to the system log under any name (`logger -t sshd ...`), so do not treat these lines as proof of what a service did.

## xbps-src builds

Building packages from a void-packages checkout (the xbps-src screen, TUI key `8`, GUI key `9`) runs as your user. Bootstrap, clone and build never use sudo, doas or pkexec, and runkit refuses to start a build as root. The build confirmation warns that a template is shell code that runs as you, so build only templates you trust. Build logs are in `~/.local/state/runkit/xbps-src/logs/`. They are not in the audit log, which only records privileged runs. See [XBPS_SRC.md](XBPS_SRC.md).

## Audit log

Every privileged run is recorded in `~/.local/state/runkit/audit.log` (or `$XDG_STATE_HOME/runkit/audit.log`).

- One JSON record per line. An intent record is written before the run, with the script text, and a result record after it.
- The file is mode 0600 in a 0700 directory. It is rotated to `audit.log.1` when it passes 1 MiB.
- If the intent cannot be written, the run does not happen.
- If runkit starts and finds an intent without a result, it warns that a run may have been interrupted.
- The file is only a record of what runkit sent. The same user can edit it. The sudo or doas log is the authoritative record.
