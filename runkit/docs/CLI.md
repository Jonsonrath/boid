# Command line

`runkit` alone starts the terminal UI. Four commands print once and exit. All but `new` only read; they never ask for a password and, like the rest of runkit, refuse to run as root.

| Command | Prints | Exit status |
|---|---|---|
| `runkit list` | every service: scope, enabled, state, pid, time in that state | 0 |
| `runkit doctor` | only services that need attention, and why | 1 if there are any, else 0 |
| `runkit new NAME COMMAND [ARG...]` | creates a user service and prints where | 0 |
| `runkit boot` | a timeline of when each service started after boot | 0 |

`list` and `doctor` take `--json`; all take the options `--root` and `--config`. Status 1 is also used for errors, with the message on standard error; 2 means wrong arguments.

## What `doctor` finds

- The problems the UI shows (broken links, no supervisor, missing run script, ...). A crash loop needs several samples over time, so only the running UI finds it.
- Services that need a restart: their program was replaced or removed after the process started, usually by an upgrade. This compares `/proc/PID/stat` with the change time of the file, which works without root. **Only the program itself is checked, not the libraries it uses**: after an update of glibc or OpenSSL, restart the affected services or reboot.

The Diagnostics screen shows the same restart check, taken when the screen is opened.

With `/proc` mounted with `hidepid` a normal user sees only their own processes. The state of system services is then `no-access`, `doctor`
and Diagnostics say that the restart check and the search for orphaned supervisors do not cover other users' services, and `boot` says that it cannot tell. Press `U` in runkit to
read the states as root.

## What `boot` shows

```
kernel and early boot 4.0 s, last service 2.5 s after that

udevd    0.00 s  #
dbus     0.02 s  #
sshd     2.50 s  ..........................................#

started or restarted later:
  late after 2h29m
```

Times count from the moment runit began to start services. runit keeps no history, so a service that was restarted shows its current process, and "started" does not mean "ready". Loggers (`svlogd`) are left out.

## What `new` creates

`runkit new sync syncthing serve --no-browser` writes `sync/run` and `sync/log/run` (`svlogd` into `sync/log/main`, readable by you only) into your service directory: `$SVDIR`, `~/.config/service` or `~/service`, whichever exists first; `~/.config/service` is created if there is none. `--no-log` before the command leaves the logger out.

The command is stored with its full path and exactly the arguments you gave; nothing in them is expanded later. An existing service is never replaced. A supervised directory starts the service by itself; otherwise the output says how to supervise it. To remove a service, stop it and delete its directory.

## JSON

```json
{
  "version": 1,
  "processes_hidden": false,
  "services": [
    {
      "name": "sshd",
      "scope": "system",
      "enabled": true,
      "state": "no-access",
      "pid": null,
      "seconds": null,
      "problems": [],
      "restart_needed": false
    }
  ]
}
```

- `scope`: `system` or `user`.
- `state`: `running`, `paused`, `finishing`, `stopped`, `unsupervised`, `no-access` (only root can read it and `/proc` does not tell) or `unknown`.
- `problems`: `crash-loop`, `finish-stuck`, `term-ignored`, `run-missing`, `log-down`, `no-supervisor`, `orphaned`, `dangling-link`, `invalid-name`, `untrusted`.
- `processes_hidden`: `/proc` shows only your own processes (`hidepid`). `restart_needed` is then `false` also where it is not known.
- `version` changes when a field is removed or changes meaning; new fields can appear at any time.

- `pid` and `seconds` are `null` when there is no process or the time is not known.

Example: `runkit doctor --json | jq -r '.services[] | select(.restart_needed) | .name'`
