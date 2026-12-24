# Snapshots

The Snapshots screen of the terminal UI (key `9`) manages Btrfs snapshots of `/` through [snapper](http://snapper.io). It is optional: runkit offers it only when `/usr/bin/snapper` and `/etc/snapper/configs/root` exist. It uses the snapper config `root` and no other.

## Actions

| Key | Action | Changes the system |
|---|---|---|
| `r` | load the list | no |
| `c` | create a snapshot; `Tab` in the text box marks it important | yes |
| `Enter`, `p` | packages: what was added, removed or updated since the snapshot | no |
| `f` | files changed since the snapshot (first 5000) | no |
| `E` | change the description | yes |
| `!` | mark important or not (snapper keeps important ones longer) | yes |
| `x` | delete; an important one needs `delete N` typed | yes |
| `B` | roll back; needs `rollback N` typed, takes effect at the next boot | yes |

New snapshots use snapper's `number` cleanup, so snapper removes them by its own limits.

If you booted a snapshot from the boot menu, the screen says so: the system is read-only until you roll back to it.

## In the desktop GUI

The Snapshots page (key `0`) loads the list, creates, marks and deletes snapshots, and shows which packages changed since one. Descriptions, file comparison and rolling back are in the terminal UI only. An important snapshot has to be marked not important before it can be deleted.

Each action asks for the administrator password through `runkit-snapshot-helper` ([SECURITY.md §7.6](SECURITY.md#76-snapshots)); nothing is loaded before you press the button.

## Rolling back

snapper's own rollback depends on the subvolume layout, so runkit leaves this to a tool on your system: `/usr/local/sbin/void-rollback`, called as `void-rollback N --yes`. runkit does not ship it. Without it, `B` explains why nothing happens. With `/usr/local/sbin/void-boot-sync` installed, runkit also refreshes the snapshot entries of the boot menu after a change; if that fails, the change itself stands and runkit warns.

## How it runs

`/.snapshots` is readable by root only, so even the list needs root. Every action is one script, shown before it runs, sent through the escalator like service operations ([SECURITY.md §3](SECURITY.md#3-batched-privileged-script)) and recorded in the audit log as kind `snapshots`. Actions that change something end with the fresh list, so one prompt is enough.

- Only fixed text, snapshot numbers, dates of the form `YYYY-MM-DD HH:MM:SS` and checked descriptions are written into a script. A description may contain letters, digits, spaces and `. , : ; _ + - / ( ) # = @`, at most 100 characters; it is the only text runkit writes in quotes, and a quote is not in that set.
- snapper gives a new snapshot the number after the highest one, so the number of a deleted snapshot can come back. Every script that names a snapshot first checks that number and date still belong together, and stops with "nothing was changed" otherwise.
- The snapper binary, its config and the distribution tools must be owned by root and not writable by others.
