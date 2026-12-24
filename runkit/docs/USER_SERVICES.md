# Per-user services (Turnstile, `~/service`, `SVDIR`)

How per-user runit services work on Void and how runkit finds and drives them. System-service mechanics (status format, `sv`, `down`, logs) are identical and live in [RUNNING_SERVICES.md](RUNNING_SERVICES.md). Points marked UNVERIFIED have not been checked on a booted Void system ([TESTING.md](TESTING.md)).

## Sources
- Void handbook, per-user services: https://docs.voidlinux.org/config/services/user-services.html
- Turnstile: https://github.com/chimera-linux/turnstile (`backend/runit`, README, `turnstiled.conf.5.scd.in`)
- Void packaging: https://raw.githubusercontent.com/void-linux/void-packages/master/srcpkgs/turnstile/template, https://raw.githubusercontent.com/void-linux/void-packages/master/srcpkgs/turnstile/files/README.voidlinux
- sv(8): https://smarden.org/runit/sv.8.html

## 1. The two documented setups

| | Handbook option 1 | Turnstile (runit backend) |
|---|---|---|
| Supervisor | system service `/etc/sv/runsvdir-<user>` running `chpst -u user:groups runsvdir "$HOME/service"` | `runsvdir -P "$services_dir" 'log: ...'`, started per login by turnstiled |
| Service dir | `~/service` | `~/.config/service` (overridable `services_dir`) |
| Env | none | `TURNSTILE_ENV_DIR` = `~/.config/service-env`, updated by `turnstile-update-runit-env` |
| Lifetime | boot to shutdown, no graphical session or session bus | login to last logout, or always with linger |
| Infrastructure entry | none | `turnstile-ready` (created by turnstile; its `conf` holds `core_services`) |

- Void packages turnstile 0.1.11 with `default_backend=runit` and `manage_rundir=true`. Config is `/etc/turnstile/turnstiled.conf`. With elogind, `manage_rundir = no` is required.
- **Linger:** a file named after the user in `/var/lib/turnstiled/linger/` (with `linger = maybe`). It takes effect at the next logout.
- Backend options `ready_sv`, `services_dir` and `service_env_dir` live in `/etc/turnstile/backend/runit.conf` (shell syntax sourced by `/usr/libexec/turnstile/runit`, values like `"${HOME}/.config/service"` unexpanded; its header says it is low-level). `core_services` is **not** there but in `~/.config/service/turnstile-ready/conf` (package 0.1.11_1). runkit does not read `services_dir` from that file yet; `user_svdirs` in its own config is the override today.
- On stop, turnstile sends HUP to runsvdir, which TERMs every runsv and exits.

## 2. What differs from system services

- **Ownership:** runsvdir and every runsv run as the user, so `supervise/` is user-owned. Status, control, enable and disable all work **without privilege**. runkit never escalates for user scope.
- **`SVDIR` is not set by turnstile** (the backend script sets `TURNSTILE_ENV_DIR` instead; the login environment under a real PAM session is UNVERIFIED). The generated `turnstile-ready/run` uses a relative `SVDIR=".."` for its own `sv start`. runkit never relies on it being exported: every `sv` call gets the absolute service path, and runkit sets `SVDIR=<svdir>` in the child env as well.
- **Real directories are normal.** The documented session-bus recipe is `mkdir ~/.config/service/dbus` plus symlinks for `run` and `check` from `/usr/share/examples/turnstile/`. Such an entry is a `Link::Dir` in runkit's model. It cannot be "disabled" by unlinking; runkit offers admin-down (`down` file) plus `sv down` instead.
- **No "available" tree.** Nothing documents a user equivalent of `/etc/sv`. runkit's config key `user_available` defaults to `["~/.config/sv", "~/.local/share/sv"]` (UNVERIFIED convention). The key is parsed, saved and shown in Settings but not used yet: user "available" services are not listed and cannot be enabled from there yet.
- **`down` semantics** are runit's, so they apply as for system services (same runsv/sv binaries). `supervise/` is user-owned, 0700, status readable by the user.
- Stale `supervise/` dirs survive logout (after HUP to runsvdir all runsvs are gone, the dirs remain, `sv status` says `runsv not running`). Liveness always comes from the `ok` FIFO probe.

## 3. Finding the user's svdirs (runkit algorithm)

1. Candidates in order: `$SVDIR` (only if absolute), `~/.config/service`, `~/service`, then config `user_svdirs`.
2. Resolve each with runkit's own resolver (not the OS `canonicalize`, so fixture roots work). Drop missing dirs and duplicates.
3. **Reject any candidate that is or lies under a system location** (`/var/service`, `/run/runit`, `/etc/runit`, `/etc/sv`) or is not owned by the invoking uid. The handbook suggests exporting `SVDIR`, and users often set it to `/var/service`; without this rule runkit would drive system services as "user" services, bypassing the privileged flow.
4. Each surviving dir is its own `Scope::User { svdir }`. An svdir is **live** if any entry's `ok` probe succeeds.
5. Each svdir carries a **live** flag. There is no single primary svdir for enabling.
6. `turnstile-ready` is tagged infrastructure: hidden unless the filter is All, and protected (typed confirmation, never in bulk ops; see [SECURITY.md §4.4](SECURITY.md#44-protected-services)).

Under `--root`, `$HOME` is never re-rooted, so `~/.config/service` and `~/service` are only found when `HOME` points inside the root (e.g. `HOME=<root>/home/user runkit --root <root>`); `$SVDIR` and `user_svdirs` are re-rooted.

**`/proc` scanning for user runsvdirs is not used.** The `ok` FIFO is the authority. runkit does read `/proc/*/cmdline` for system `runsv` processes; that is a separate, system-only hint ([ARCHITECTURE.md](ARCHITECTURE.md#modules-of-runkit-core)).

## 4. Operations in user scope

All run directly as the user, no shell:
- sv ops: argv `["/usr/bin/sv", "-w", "7", cmd, "<svdir>/<NAME>"]`, `env_clear()`, `PATH=/usr/bin:/bin`, `SVDIR=<svdir>`.
- Enable: `symlink(<available dir>/<NAME>, <svdir>/<NAME>)`, refusing if the destination exists (`symlink_metadata`). Today Enable only succeeds for a listed row whose link is absent.
- Disable: `remove_file` only after `symlink_metadata().is_symlink()`. A `Link::Dir` is never removed.
- Admin-down: create or remove `<dir>/down` as a regular file, never following a symlink.

Same plan rules as system scope apply (enable+start collapse, disable+stop collapse); see [ARCHITECTURE.md](ARCHITECTURE.md#planning).

## 5. Not verified
- Process ancestry under turnstiled and the login environment (`SVDIR` unset in a real session): only the backend `run` action was run directly, as the user (`runsvdir -P /home/alice/.config/service log: ......`, no `SVDIR`).
- `manage_rundir`, linger and `rundir_path` behaviour under a real PAM login.
- Whether any community convention for user "available" dirs exists.
- `rundir_path` expansion (`/run/user/UID` assumed).
