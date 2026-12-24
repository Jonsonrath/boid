# Architecture

## Crates

| Crate | Builds | Role |
|---|---|---|
| `runkit-core` | library | everything that touches the system: discovery, status, planning, privilege escalation, logs, xbps-src, snapshots |
| `runkit-tui` | `runkit` | terminal UI (Ratatui) and the one-shot commands (`list`, `doctor`, `new`, `boot`) |
| `runkit-gui` | `runkit-gui` | desktop GUI (Dioxus), glibc only |
| `runkit-helper` | `runkit-helper`, `runkit-snapshot-helper` | the programs the GUI runs as root through `pkexec` |

`runkit-core` is synchronous: no UI and no async runtime. The frontends hold the latest snapshot of the services and draw from it.

## Modules of `runkit-core`

| Module | Contents |
|---|---|
| `model` | shared types, filters, search, name validation, protected services, script marker grammar |
| `paths` | every filesystem location behind one root prefix, symlink resolution, bounded reads, the config file |
| `status`, `procstate` | parsing `supervise/status`, problem heuristics, state from `/proc` without root |
| `discovery` | system and user service scans |
| `ops` | validation, pure planning, script rendering |
| `exec`, `helper` | running commands, escalation, the audit log, the GUI helper protocol |
| `engine` | the worker thread: requests in, events out |
| `files`, `describe`, `logs`, `syslog` | service files, package descriptions, service and system logs |
| `boot`, `outdated`, `new_service` | the `boot`, restart-needed and `new` features |
| `snapshots`, `xbps_src` | snapper snapshots, void-packages builds |
| `testkit` | fixture trees and a fake command runner (feature `testkit`) |

Every path goes through `Paths`, so tests (and `--root`) can run against a fake root. Nothing found in a service directory is executed while reading it, and every string from outside is escaped before it is shown.

## Threads

One worker thread (`engine`) does all non-interactive I/O: it refreshes on a timer (`poll_ms`, default 2 s), follows logs and runs the steps that need no root. Three things stay off it:

- A privileged script runs on the frontend's thread, because the terminal has to be suspended for the password prompt.
- The GUI runs `runkit-helper` on a thread of its own.
- An xbps-src build has its own threads, which stream the output and can cancel the process group.

## Planning

`ops::plan` is pure: it turns the requested operations and the current snapshot into a `Plan`, which is shown to the user and then run unchanged.

- Names and paths are validated first; `--root` never escalates.
- Impossible operations are refused: enabling what is enabled, disabling what is not, conflicting operations on one service, and `sv` actions on a system service that nothing supervises.
- Combinations are collapsed, because `runsvdir` only reacts on its next scan: enable + start is enable (the service starts by itself), disable + stop is disable.
- Link and `down` file steps come before `sv` steps. Kill is `sv down` followed by `sv kill`, since a bare kill makes `runsv` restart the service.
- Steps the user can do are run directly; all others go into one script (terminal UI) or one helper request (GUI).
- Protected services need their name typed and cannot be part of a bulk operation.
- A plan older than 30 seconds is planned again before it runs.

[SECURITY.md](SECURITY.md) has the privilege rules and the script.

## Refresh and settling

After an operation the engine polls every 250 ms for up to 15 seconds, until the touched services reach the expected state. `runsvdir` scans about every 5 seconds, so enable and disable take that long to show.

## Problem heuristics

runit keeps no exit codes and no restart counter, so problems are inferred from the files and from a few successive status samples (`status.rs`).

| Problem | Condition |
|---|---|
| Crash loop | repeatedly wanted up with a state age below 2 s, or the pid keeps changing |
| Finish stuck | `finish` still running after 10 s of observation |
| TERM ignored | still running 10 s after TERM |
| Run missing | `run` is missing or not executable |
| Log down | the log service crash loops or is not supervised |
| No supervisor | enabled, but unsupervised for 15 s |
| Orphaned | supervised, but in no active service directory |
| Dangling link | a link whose target is missing |
| Invalid name | name outside `A-Za-z0-9._@+-`; never operated on |
| Untrusted | files root would run are not owned by root or are writable by others |

## GUI themes

Themes are compiled in (`runkit-gui/src/theme.rs`). See [the theme guide](../runkit-gui/themes/template.md).
