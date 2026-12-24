# Secret management for the Nix environment (GitHub issue #1)

Status: optional, personal use. From ISO r16 the **Full** profile has `sops`, `age` and the scripts of `secrets/bin` in `/usr/local/bin` (D-SEC-1).
The ISO contains **no key and no secret**, and nothing runs until you call `secrets-drop setup`. The scripts live in `secrets/`
of this repository; the encrypted files live in **your own private configuration repository**.
Everything here was tested with fake data only (section 10). The real Firefox export is handled by you alone (section 8).

## 0. The short way: a drop folder

```
secrets-drop setup              # once; creates your key and ~/private-config (another folder: secrets-drop setup DIR)
```
From then on, put a CSV into `~/private-config/drop`. A few seconds later a notification says `logins.csv is now logins.enc.json`, and the CSV is gone.

- **Save the export straight into the drop folder** (in Firefox's save dialog: *Secrets drop* in the sidebar). A CSV that was in `~/Downloads` first has already been on the disk.
- **With the mouse:** click *Secrets drop* in the sidebar of Luciole, drag the file into the open folder and choose *Move Here*. (Dropped *onto* the closed `drop` folder, Luciole puts the file next to it, in `~/private-config`; it is encrypted there as well, but was on the disk for a few seconds. Git ignores it.)
- `drop` is a link into memory (`$XDG_RUNTIME_DIR/secrets-drop`): its contents never reach the disk or a snapshot and are gone when you log out. Git ignores it.
- The CSV is removed only after the encrypted file was decrypted again and matched. If something is wrong, the notification says what, and the CSV stays until you log out.
- A new CSV with the same name replaces the encrypted file only if git already has the old one; otherwise the new file gets the date in its name.
- A password export (columns `url`, `username`, `password`; Firefox and Chrome) becomes a list of logins. Any other CSV is stored whole; get it back with `sops decrypt --extract '["csv"]' FILE`.
- File names stay readable in git, only the contents are encrypted. Nothing is committed or pushed for you.
- **Back up the key (section 4) before you rely on it.** Without the key nobody can read the files.

It runs as your own service (`runkit new`, see `config-migration.md`); its log, with file names but no values, is in `~/.config/service/secrets-drop/log/main`.
To stop using it: `sv down ~/.config/service/secrets-drop` and delete that folder. Test with made-up data: `test/secrets-drop-test.sh` (container, about a minute); by hand on an installed desktop: [Firefox save dialog](evidence/secrets/drop/save-dialog.png), [moved into the folder](evidence/secrets/drop/moved-into-folder.png).

## 1. Recommendation

**Plain `sops` + `age` as command-line tools** (Void packages `sops` 3.13.3_1 and `age` 1.4.0_1, both binary-verified in the main repo:
`research/void-index.tsv`), driven by five small scripts in `secrets/bin/`. Nix is optional glue only: a flake dev shell
(`secrets/flake.nix`) can provide the same tools, and project dev shells consume secrets at run time with `sops exec-env`.
No Home Manager, no NixOS module, no systemd.

Why not the Nix-integrated tools (compatibility evidence, read from upstream source on 2026-12-21, not run here):

| | sops + age CLI (recommended) | sops-nix | agenix |
|---|---|---|---|
| Works on Void/runit, non-NixOS | yes (tested, section 10) | system module is NixOS-only. The Home Manager module starts a **`systemd.user.services.sops-nix`** unit (`modules/home-manager/sops.nix:409`; README: "requires systemd/user ... rather than an activation script"). No systemd user manager on Void | system module NixOS-only. Home Manager module `age-home.nix:264`: **`systemd.user.services.agenix`** (launchd on macOS). Same blocker |
| Needs Home Manager | no | yes (standalone HM, not packaged on Void: absent from `research/void-index.tsv`) | yes |
| Runtime decrypt dir | `$XDG_RUNTIME_DIR/secrets` (our `secrets-unlock`) | `$XDG_RUNTIME_DIR/secrets.d` | `$XDG_RUNTIME_DIR/agenix` |
| Secrets in /nix/store | never (Nix never sees them) | only ciphertext, if the encrypted file is a flake input | only ciphertext (`.age` files are copied into the store by design) |
| File format | sops JSON/YAML/dotenv: keys readable, values encrypted, per-value MAC, partial diffs | sops | whole-file age blobs, rules in `secrets.nix` (needs Nix evaluation) |
| Decrypt at login without systemd | `secrets-unlock` on demand | would need a hand-written runit user service re-implementing `sops-install-secrets` | same |
| Extra moving parts | none | home-manager, flake, module options | home-manager, `secrets.nix`, agenix CLI from Nix |

Using sops-nix or agenix on Void would mean re-implementing their systemd user unit under runit and carrying Home Manager for
a feature (declarative placement of secrets into Nix-managed paths) that this setup does not need: nothing here is a NixOS module option.
If Home Manager is ever adopted for other reasons, the sops files below stay valid (sops-nix reads the same format), so this choice is reversible.
`rage` (Void 0.13.0_1) is a drop-in age implementation if the Go `age` is ever unwanted.

## 2. Layout

```
this repo   secrets/bin/secrets-init  secrets-import-firefox  secrets-unlock  secrets-lock  secrets-audit
            secrets/flake.nix            dev shell with sops, age, python3 (optional)
            secrets/example/             project dev shell + .envrc consuming a secret via sops exec-env
your private repo (not this one)
            .sops.yaml                   creation rule: public age recipients only
            *.enc.json                   sops-encrypted files (the only secret-bearing files in git)
each machine ~/.config/sops/age/keys.txt   the age identity (0600, dir 0700): created on the machine, never copied into a repo/ISO
runtime     $XDG_RUNTIME_DIR/secrets/    decrypted copies, tmpfs, 0700/0600, gone at last logout or reboot
```

Format: JSON only, `*.enc.json` (python3 is in the Full profile; the audit and the importer rely on it). Example, for the Firefox import:
`{"logins": [{"url": "ENC[...]", "username": "ENC[...]", ...}, ...]}`. sops encrypts **values, not keys**: never use a URL, user
name or any other secret as a JSON *key*. The importer stores a list of objects, so only the column names are visible.

## 3. Install and bootstrap (per machine)

```
sudo xbps-install sops age                  # already there in the Full profile from r16; or: nix develop ./secrets   (same tools from nixpkgs)
export PATH="$PWD/secrets/bin:$PATH"        # or copy secrets/bin somewhere on PATH
secrets-init ~/private-config               # creates the age identity once, writes .sops.yaml with the PUBLIC key
```
`secrets-init` never overwrites an existing identity or `.sops.yaml` and prints only the public key. The S-01 root is LUKS2, so the
identity is encrypted at rest as long as the machine is powered off. On S-10 (no encryption) it is plain on disk (section 7).

## 4. Backup and recovery

Losing the identity means losing every secret encrypted only to it. Do one of:
1. **Recovery recipient (recommended).** On another, offline machine run `age-keygen -o recovery.key`; keep that file offline (printed/safe/USB).
   Pass only its public key: `secrets-init ~/private-config age1...` (or add it to `.sops.yaml` and run `sops updatekeys -y FILE`).
   Every file is then decryptable by the machine key *and* the recovery key.
2. **Passphrase-protected copy of the identity.** `age -p -o keys.txt.age ~/.config/sops/age/keys.txt`, store the `.age` file on offline media
   (restore: `age -d keys.txt.age > ~/.config/sops/age/keys.txt && chmod 600 ~/.config/sops/age/keys.txt`). Not run in the automated test (needs a tty).

Never put either file, or a photo of it, into git, the ISO, a chat or a ticket.

## 5. Rotation, machine and user separation

- **Key lookup**: sops looks at `SOPS_AGE_KEY_FILE` *and* the default `~/.config/sops/age/keys.txt` (observed: pointing `SOPS_AGE_KEY_FILE` at a wrong key did not stop the default key from decrypting). A "wrong key" check must also hide the default file.
- **Add/remove a recipient**: edit the `age:` list in `.sops.yaml`, then `sops updatekeys -y FILE` for each file.
- **Rotate the data key** (needed after removing a recipient, because that key could have kept a copy of the old data key):
  `sops rotate -i FILE`. Tested: after removing key 1 and rotating, key 1 fails and key 2 decrypts (section 10).
  Secrets the old key could read must also be changed at their source: rotation does not un-leak history in git.
- **Machine and user separation**: one age key per machine and user (the identity is per `$HOME`); give each class of file its own
  `creation_rules` entry, e.g. `path_regex: machines/laptop/.*\.enc\.json$` -> only the laptop's key, `path_regex: shared/.*` -> all keys + recovery.
  Root-owned system secrets would use a separate root identity (`/root/.config/sops/age/keys.txt`) and files; nothing here ships those.

## 6. Consuming a secret

- **One command (preferred)**: `sops exec-env dev.enc.json 'curl -H "Authorization: $API_TOKEN" ...'`. Top-level keys of the JSON become environment
  variables of that one child; no file is written; the parent shell never has them.
- **Dev shell**: `secrets/example/` (flake dev shell + `.envrc` with `use flake`). The flake only references the *path* of the encrypted file;
  `with-secrets 'cmd'` inside the shell runs `sops exec-env`. Do not `export` the values in `.envrc`/`shellHook` (every child process and
  any tool that dumps the environment would get them). nix-direnv caches the evaluated shell in `.direnv/`; secrets are never part of it.
- **A program that needs a file**: `secrets-unlock FILE.enc.json` decrypts to `$XDG_RUNTIME_DIR/secrets/FILE.json` (checks the dir is tmpfs, creates it
  0700, file 0600, writes through a temp file and only renames on success; a failed decryption leaves nothing) and prints the path.
  `secrets-lock` removes them; elogind removes `/run/user/<uid>` at the last logout in any case.
- **Never**: a plaintext file inside a flake directory or git work tree (a path flake is copied *entirely* into the world-readable `/nix/store`;
  a git flake copies every tracked file), `builtins.readFile` / `fetchurl`-style access to a decrypted file at evaluation time,
  values on a command line (visible in `ps` and shell history), secrets in `nix-shell --run` strings.
- **User service**: Void has no systemd user units. A runit user service (`runsvdir` under your account) should start through a wrapper
  `sops exec-env ENCFILE 'exec daemon'`. `mango-session` starts such services at login (`runkit new NAME COMMAND`); with `sops exec-env` not tested.

## 7. Threat model and limits

Protected: plaintext in git, in the ISO/installer, in `/nix/store` (including eval cache and build logs), in logs, in the work tree, in shell
history; theft of the powered-off S-01 machine (LUKS2 + the age identity inside it); a stolen copy of the private repo (ciphertext only, the
data keys are wrapped to the age recipients).

Not protected:
- **A compromised user account or any process running as you** reads `keys.txt` and every decrypted file, and can run `sops decrypt`.
  The identity is not passphrase-protected on the machine (that would defeat unattended use); this design only keeps secrets at rest out of repos and stores.
- **An unlocked/running machine**: the decrypted files in `$XDG_RUNTIME_DIR` are readable by you and root while they exist. Lock with `secrets-lock` when done.
- **root** can read everything, including process environments (`/proc/<pid>/environ` of an `exec-env` child) and the tmpfs.
- **tmpfs can be swapped out.** On S-01 the swapfile is inside LUKS (hibernation writes RAM there too), so it is encrypted at rest.
  On S-10 (no encryption, zram + disk swap config as installed) decrypted data may reach an unencrypted swap area; prefer `exec-env` there and avoid long-lived unlocked files.
- **`shred` is best effort**: it cannot overwrite in place on Btrfs (copy-on-write) or reliably on SSDs/flash. That is why the real export must be saved
  to tmpfs (section 8) and not to `~/Downloads`; LUKS is the actual at-rest protection on S-01. Firefox's download history and its session store can mention the file name
  (not the passwords); clear the entry.
- Backups, snapshots: Btrfs snapshots (`@snapshots`, `@home` is not snapshotted by default) and any home backup contain `keys.txt` and the encrypted files; protect the backups like the key.
- sops metadata shows recipients, key names, the file layout and modification times.
- `age-keygen` 1.4.0 creates post-quantum keys (`age1pq1...`). An older key (`age1...`, 62 characters) is not post-quantum: a concern only for ciphertext stolen now and kept for many years.

## 8. Doing the real Firefox dataset (you, by hand)

**The assistant/agent never handles the real export.** It must never be copied into this repository, the ISO, a chat, a ticket or a VM image, and it is not part of any test.

1. Install and bootstrap as in section 3; set up a recovery recipient (section 4) before importing anything.
2. In Firefox open `about:logins`, menu (three dots) -> **Export Passwords...**, and save the CSV to **tmpfs**: type
   `/run/user/<your uid>/logins.csv` in the file dialog (`id -u` shows the uid). Not `~/Downloads`, not the repo.
3. Import and remove the plaintext in one step (tmpfs `shred -u` is exact; the tool decrypts the new file and compares it with the input first, and keeps the CSV if anything fails):
   ```
   secrets-import-firefox "$XDG_RUNTIME_DIR/logins.csv" -o ~/private-config/firefox-logins.enc.json --shred
   ```
4. Check: `ls "$XDG_RUNTIME_DIR"` (no csv), remove the entry from Firefox's download list, then `secrets-audit ~/private-config`, then commit only `*.enc.json` and `.sops.yaml`.
5. Read it back only when needed: `secrets-unlock ~/private-config/firefox-logins.enc.json` and `secrets-lock` afterwards.
6. Only after the encrypted copy, the key backup and a test decrypt exist: decide separately what to do about the passwords stored in Firefox.

## 9. Audit procedure

`secrets/bin/secrets-audit [repo]` (names only, never contents), exit 1 on any finding:
every `*.enc.json` in the work tree **and in every commit** has a `sops` block and only `ENC[...]` leaf values (sops leaves empty strings unencrypted; they are accepted); no `AGE-SECRET-KEY-` anywhere in the tree or in history;
no tracked or historically committed `keys.txt`, `*.csv`, `*.pem`, `.env`. Additional manual check: `git log -p --all | grep -c 'AGE-SECRET-KEY-'` must be 0.
Put it in a pre-commit hook and in CI of your private repo. A finding in history means: rotate the secret at its source first, then rewrite history.
`.gitignore` of this repo ignores `keys.txt`, `*.csv`, `vm/`, `test/logs/` (generated test data).

## 10. Test results

`test/secrets-test.sh vm --install-run <S-01 Full install run>`: boots an overlay of an installed **S-01 Full** disk (ISO r10 install, LUKS2 + Btrfs; the original disk is never modified), serial login as the test user, installs `sops` + `age` with `xbps-install`, runs the checks, powers off, boots the overlay again.
The fake 50-row Firefox-export CSV (commas, doubled quotes, newlines, CRLF, unicode, empty and non-empty `httpRealm`) is generated per run into gitignored `vm/secrets/secrets-test/`, shipped on the seed cdrom and never printed; the guest prints only `CHK|name|PASS|FAIL|detail` lines.

Final run: `docs/evidence/secrets/run4/` (`checks.txt`, `result.env`): **52 PASS, 0 FAIL**, plus one SKIP (below). sops 3.13.3, age 1.4.0 from `https://repo-default.voidlinux.org/current`, nix 2.35.2.

| Requirement | Checks |
|---|---|
| Encrypt/decrypt round trip, quoting | `import-shred`, `roundtrip-equals-csv` (all 50 rows/9 fields equal to an independent `csv` parse, incl. comma/quote/newline/unicode rows), `ciphertext-has-no-values` |
| No plaintext in store, git, logs | in the guest: `no-values-in-git-tree`, `no-values-in-git-history`, `no-values-in-shell-history`, a root scan of `/nix/store /nix/var /home /root /tmp /var /etc /opt /usr/local` for every generated value (`no-values-in-*`, with a planted positive control `scanner-finds-planted-control`); on the host: `host_grep_serial_and_evidence` (all run files incl. serial logs) and `host_grep_git_tree` (work tree and HEAD of this repo) |
| Modes | `key-mode-0600` (file 0600, dir 0700), `enc-file-mode-0600`, `unlock-modes` (runtime dir 0700, file 0600, tmpfs) |
| Wrong/missing key | `fails-cleanly-wrong-key`, `-missing-key-file`, `-no-default-key`: rc 128, nothing left in the runtime dir, empty stdout, error text without values; `refuses-without-runtime-dir`, `refuses-non-tmpfs-runtime-dir` |
| Runtime-dir only, gone after logout and reboot | `decrypted-present-before-logout`, then `runtime-secrets-gone` after logout (elogind removed `/run/user/1000`) and `runtime-secrets-gone-after-reboot` |
| Importer | refuses a non-Firefox CSV, refuses to overwrite, keeps the input on refusal, removes the input after `--shred` only after a verified round trip |
| Rotation, recipients | `add-recipient-updatekeys`, `second-key-decrypts`, `remove-recipient-updatekeys`, `rotate-data-key`, `removed-key-cannot-decrypt`, `remaining-key-decrypts` |
| Consumption | `exec-env-child-sees-secret` (hash of the value equal in the child), `parent-env-has-no-secret` |
| Audit | `audit-clean-repo`; `audit-catches-plaintext-json-in-history`; `audit-catches-identity-and-csv` |
| Nix | `store-copy-is-ciphertext-only`: a path flake directory is copied whole into `/nix/store` and only the ciphertext of `dev.enc.json` is there |

Not verified:
- `nix-flake-eval-example` is **SKIP**: evaluating `secrets/example/flake.nix` needs the nixpkgs tarball from GitHub and the download stalled for 600 s in the VM (the same step ran earlier in the matrix's `nix-flake-eval-python-devshell` check). So `nix develop` with `with-secrets` and `secrets/flake.nix` are **untested**; `sops exec-env` itself is tested without Nix.
- `/nix/store` held almost nothing at scan time, so that scan is weak evidence; the offline store-copy check is the real one.
- The passphrase-protected key backup (`age -p`, needs a tty), a runit user service and the S-10 case are untested. Only S-01 Full was used.
- Earlier runs (`run2`, `run3`) failed and led to fixes: a read-only export could not be shredded (importer now `chmod`s first), the test's header-name needles matched plaintext JSON keys, a wrong key test passed because sops also tries the default key file, sops leaves empty strings unencrypted (audit accepts them), and the guest nix download stalled.
