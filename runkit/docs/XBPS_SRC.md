# xbps-src integration

runkit can drive a [void-packages](https://github.com/void-linux/void-packages) checkout: bootstrap the build chroot, write a new template, run `./xbps-src pkg <name>` and follow the output, with logs of every run. It is in the terminal UI (screen 8, "xbps-src") and in the desktop GUI (key 9, "xbps-src", group "Packaging").

It does not install or publish packages. Built `.xbps` files stay in the checkout's `hostdir/binpkgs`.

Everything runs as your own user. xbps-src refuses to run as root, runkit refuses to start a build as root, and nothing in this section goes through sudo, doas or pkexec. See [SECURITY.md §4.6](SECURITY.md#46-xbps-src-templates).

## 1. Requirements

- A void-packages checkout (clone one, see below).
- `git`, `xbps-install` and `xbps-uhelper` on `PATH`. The screen warns about any that are missing; bootstrap needs them.
- Disk space and network for the clone and the bootstrap (the bootstrap downloads about a gigabyte).

## 2. Configuring the checkout

Which checkout runkit uses:

| Frontend | Order (first that applies wins) |
|---|---|
| TUI | `--void-packages PATH` (must be absolute), then `RUNKIT_VOID_PACKAGES` (made absolute against the current directory), then `~/void-packages` |
| GUI | the path saved in `<config dir>/gui.toml` as `xbps_repo` (absolute only), then `RUNKIT_VOID_PACKAGES` (made absolute against the current directory), then `~/void-packages` |

- TUI: press `p` on the Overview tab and type the path (a leading `~/` is expanded, Enter applies, Esc cancels). The change lasts for this session only; it is not saved.
- GUI: type the path on the Repository tab and press "Save path and reload". An empty field goes back to the default. A path equal to the default removes the saved entry, so `gui.toml` only holds a custom path. The GUI does not expand `~`.

A checkout is usable when `xbps-src` is an executable file and `srcpkgs/` is a directory at its root. The Overview (TUI) and Repository (GUI) screens then show the git branch, whether the working tree is dirty, whether a masterdir exists, the number of templates and the binary package directories.

**Cloning.** When the path is not a checkout, the TUI (`c`, only if the path does not exist yet) and the GUI ("Clone void-packages here") run `git clone --depth 1 https://github.com/void-linux/void-packages` into it. The clone refuses a destination that is not empty and has a 30 minute timeout.

## 3. Bootstrap

`./xbps-src binary-bootstrap` creates the build chroot. Start it with `b` on the TUI Overview tab, or with the "Bootstrap xbps-src" button on the GUI Repository tab (shown while not bootstrapped). Both ask for confirmation first. The output appears in the Builds view.

How runkit detects the masterdir (a heuristic, not checked against a real bootstrap):

1. If `etc/conf` sets `XBPS_MASTERDIR` to a literal path, that path is the only candidate.
2. Otherwise the candidates are `masterdir-<arch>`, `masterdir-<arch>-musl` and `masterdir` inside the checkout, where `<arch>` is the architecture of the runkit binary.
3. A candidate counts as bootstrapped when it contains `usr/` or `.xbps_chroot_init`.

`etc/conf` is read for `XBPS_MASTERDIR` and `XBPS_HOSTDIR` only, and only literal values are used (see §8).

## 4. Template generator

The TUI has a Generator tab; the GUI has a "New template" tab. Both build a template from a form and write `srcpkgs/<pkgname>/template`.

**Fields.** Required in both frontends: `pkgname`, `version`, `short_desc`, `license`, `homepage`, `maintainer`, `build_style`, `distfiles`, `checksum`. Advanced (shown with `a` in the TUI, "Advanced" in the GUI): `hostmakedepends`, `makedepends`, `depends`, `checkdepends`, `configure_args`, `go_import_path` and `revision` (default 1).

**Validation.** Every problem is listed at once. The rules (`TemplateSpec::validate` in `runkit-core/src/xbps_src.rs`):

- `pkgname`: starts with a lowercase letter or digit, then `a-z 0-9 + . _ -`.
- `version`: not empty, no `-`, `_` or whitespace.
- `revision`: an integer of 1 or more.
- `short_desc`: not empty, under 72 characters, no trailing period.
- `homepage`: starts with `http://` or `https://`.
- `license`: not empty (write the SPDX identifier, for example `MIT` or `GPL-3.0-or-later`).
- `maintainer`: `Name <email>`, with a name, an `@` in the address and no spaces in the address.
- `distfiles`: at least one, each an `http://`, `https://` or `ftp://` URL with no spaces.
- `checksum`: exactly one 64 character hex sha256 per distfile, in the same order. Checksums cannot be skipped.
- `go_import_path`: required for the `go` build style.
- Dependency lists: each entry is non-empty and has no whitespace.

**Escaping.** A template is shell code that xbps-src sources. Generated values are therefore refused if they contain `"`, `\`, `` ` ``, `$` or a control character or newline. The one exception is `${version}` and `${pkgname}` inside `distfiles`, which xbps-src expands on purpose.

**Preview and edit before saving.**

- TUI: `s` renders and validates the form. If `$EDITOR` is set, the text is written to `<state dir>/xbps-src/new-<pkg>.template` (mode 0600), the editor opens on it, and the edited text is saved. Without `$EDITOR` the rendered text is saved directly.
- GUI: "Preview" renders the form into an editable text box (this replaces earlier edits). "Save" writes exactly the text in that box. Press Preview first; the save is refused otherwise.

Edited text is written without the checks above (see §8). Read it before you save it.

**Overwriting.** If `srcpkgs/<pkg>/template` already exists, saving asks for confirmation ("Replace"). The old file is lost unless git tracks it. runkit never writes through a symlink at `srcpkgs/<pkg>` (a subpackage alias) and never writes any other file.

**Checksums.** Compute them from the downloaded sources. `xgensum` (from the `xtools` package) does this for an existing template.

## 5. Build styles

The form's `build_style` maps to the template like this. `configure_args` applies to any style.

| Form choice | Template line | Notes |
|---|---|---|
| none | (no `build_style`) | Custom `do_*` functions or a meta package. TUI default |
| gnu-configure | `build_style="gnu-configure"` | GUI default |
| cmake | `build_style="cmake"` | |
| meson | `build_style="meson"` | |
| cargo | `build_style="cargo"` | |
| go | `build_style="go"` | Needs `go_import_path` |
| python3-pep517 | `build_style="python3-pep517"` | The older `python3-module` is not offered |
| qmake | `build_style="qmake"` | |
| gnu-makefile | `build_style="gnu-makefile"` | Plain `make` |

## 6. Building

Select a package on the Packages tab (TUI) or Packages view (GUI), then press `b` or Enter (TUI) or the Build button (GUI), and confirm. The build runs `./xbps-src pkg <name>` in the checkout, as you. Only one build runs at a time; a second request is refused.

The TUI refuses to build before the masterdir is bootstrapped and says to bootstrap first. The GUI starts the build anyway and the Builds view then shows the "not bootstrapped" error.

**States.** The build view shows one of these, from phrases in the xbps-src output:

| State | Entered on |
|---|---|
| Preparing | Start, and fetch, extract, patch and checksum lines |
| Resolving dependencies | "installing ... dependencies" lines |
| Building | configure, build, check and `pre-configure`, `pre-build` and `pre-install` lines (hooks are written with `-`, template functions with `_`); `pre-fetch`, `pre-extract` and `pre-patch` stay Preparing |
| Packaging | install, post-install and "registering " lines, and "creating " lines that name a `.xbps` file |
| Completed / Failed / Cancelled | Process exit (Failed shows the exit code, `signal-N`, or `wait-error`) |

The phrases were checked against a real build (see §8).

**Output.** The TUI keeps the last 10,000 lines and follows the end. Scrolling up pauses following; End resumes it. The GUI keeps the last 5,000 lines on screen. The log file has every line.

**Elapsed time.** The TUI updates the elapsed time on every loop turn. The GUI updates it only when output arrives; it reads "as of the last output".

**Cancel.** Press `x` on the TUI Builds tab, or use the "Cancel build" button in the GUI, and confirm. runkit sends SIGINT to the whole process group and SIGKILLs it after 5 seconds. A cancelled build can leave partial build directories. runkit does not run `./xbps-src clean`; run it yourself if you need to.

**Quitting.** Quitting the TUI cancels a running build and waits up to 6 seconds for it to end. Closing its terminal does the same. Closing the GUI window sends SIGINT and does not wait (see §8).

**History.** TUI: `h` toggles the build history, Enter opens the selected log. GUI: "Build history" (per package) opens the Builds view with the log list, and "View the log" shows a log's last 256 KiB.

After a successful build, the binary packages matching `<pkg>-<version>_<revision>.*.xbps` are listed under the package.

## 7. Artifacts and logs

- **Binary packages:** `<checkout>/hostdir/binpkgs/`, plus its subdirectories such as `nonfree/`. If `etc/conf` sets `XBPS_HOSTDIR` to a literal path, that path is used instead. runkit lists these files; it never installs or uploads them.
- **Logs:** `<state dir>/xbps-src/logs/`, where the state dir is `$XDG_STATE_HOME/runkit` (default `~/.local/state/runkit`). One file per run, named `<tag>-<unix seconds>.log` (the stamp is bumped when that name is taken), where the tag is the package name or `binary-bootstrap`. Mode 0600. The last line is `# result: completed`, `# result: cancelled` or `# result: failed <exit code | signal-N | wait-error> duration=<seconds>`. A run that died before writing that line shows no outcome in the history.

## 8. Known limitations

- The state names come from phrases in the output. They were checked in December 2026 against void-packages `88d3cec` in a Void container (chroot style `ethereal`): a successful build, a failing one, a wrong checksum and a cancelled one. State, exit code, output and binary package matched what xbps-src said.
- Masterdir and hostdir detection is heuristic (§3). `etc/conf` is read line by line: only literal values are honoured. Values with `$`, backticks or `~` are ignored, and the last assignment wins. The file is never sourced.
- Templates are read for display by a best-effort parser that never sources them. Values that use `$var` or functions show as literal text.
- Builds inherit the full environment of runkit (not the allowlist used for service commands), because xbps-src needs HOME, PATH, proxy settings and similar variables.
- The GUI does not check for a bootstrap before it starts a build (§6).
- Text edited in `$EDITOR` (TUI) or in the preview box (GUI) is saved without the checks in §4.
- The TUI's `--void-packages` must be absolute and `RUNKIT_VOID_PACKAGES` is made absolute; the GUI also makes `RUNKIT_VOID_PACKAGES` absolute.
- The TUI's checkout path (`p`) is not saved. The GUI's is saved in `gui.toml` (§2).
- The GUI's default build style is gnu-configure and the TUI's is none.
- Closing the GUI window sends SIGINT to a running build and does not wait for it to end. The SIGKILL fallback runs in a thread that dies with the window.
- Not checked against a real xbps-src install: the root refusal text, the bootstrap output, the masterdir layout of the default chroot style (`uunshare`) and the desktop GUI.
- If the terminal of the TUI is closed (not quit with `q`), the process stays and uses one CPU core: the terminal library loops on the dead terminal. A running build then goes on.
- Not in scope: installing built packages, uploading them, and running `xbps-src clean` or `zap` from runkit.

## 9. Security

- **Templates are code.** xbps-src sources the template and runs its functions as you, during the build. runkit does not check a template you wrote by hand. Build only templates you trust. The build confirmation says so.
- **Generated values are checked.** The generator refuses shell metacharacters and control characters in generated text (§4). Edited text is not checked.
- **No root, no escalation.** The build refuses to start as root, and the process is started directly, never through a privilege tool. A GUI build goes through the same code.
- **Process control.** The build runs in its own process group, so cancel reaches its children.
- **Untrusted output.** Build output and logs are displayed after the same escaping as other runkit text, and logs are read with a size limit.
