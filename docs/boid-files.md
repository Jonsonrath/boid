# boid: your machine, written down in one folder

`boid` writes down what your Boid system has: programs, background services, time zone and keyboard, your groups and your
config files. It puts this into a folder of small text files (`.boid` files). Later it shows you what has changed.

**Only [`boid apply`](#boid-apply-make-the-machine-match-the-folder) changes your system.** The other commands read and
compare. Outside the folder they write only boid's own "record": a note of what the machine looked like, so that it can
tell whether you changed the machine or the folder.

## Install

The package is not on the ISO yet. Copy the files of your Boid package folder (`out/binpkgs/` of the void-iso project: the
`boid-*.xbps` file, its `.sig2` file and `x86_64-repodata`) onto the machine, for example on a USB stick, then:

```sh
sudo xbps-install -R /path/to/that/folder boid
```

It comes with `git`, `diffutils` and `sudo`, which Boid has already, and with colours for `.boid` files in Neovim.

## Start

```sh
boid init
```

This makes the folder `~/boid`. It asks which config folders it should take, and asks for your password once, to write the
record of the system (to `/var/lib/boid`, which only the administrator may write). `boid init --yes` takes every offered
config folder without asking; changed system files under `/etc` are then only listed.

Files that look like they hold a password or key are not copied, and boid says which. Only you can decide that one of
them is no secret, not an AI and not a script: boid prints the steps, and the last one asks you at a terminal.

## Every day

| You want to | Type |
|---|---|
| see what is different | `boid diff` (with the changed lines: `boid diff --details`) |
| keep a change you made on the machine | `boid keep ITEM --common` (all your machines) or `--machine-only` (this one). Write `ITEM` as `boid diff` shows it |
| check the files after editing them | `boid check` |
| tidy the layout of the files | `boid fmt` |
| look up what you may write | `boid options`, `boid options packages` |
| note that a program should stay at its version | `boid lock NAME --common` or `--machine-only` |

`boid diff` says for every line whether the machine was changed by hand, or the folder asks for something the machine does
not have yet ("planned"). `boid apply` makes the planned changes.

**About `boid lock`:** it writes the version into your files. It does **not** yet stop updates from replacing that version;
boid tells you the command for that (`sudo xbps-pkgdb -m hold NAME`) and how to undo it. Holding versions by itself comes
with stage 3.

**A change you made yourself to follow the folder** (you installed or copied what was "planned") is noted only by
`boid apply`. If you edit the folder again before that, `boid diff` can show it as "Changed by hand" or as a conflict. Do
not keep it then: that would undo your edit of the folder. Make the machine match the folder instead.

The folder is an ordinary Git folder. Commit it now and then and keep it private. Before the first commit, tell Git who
you are:

```sh
git config --global user.name "Your Name"
git config --global user.email "you@example.com"
cd ~/boid && git add -A && git commit -m "my machine"
```

boid never writes over a file of the folder that could not be got back without asking. `--yes` answers that question and
others like it with yes: what it throws away is gone, so only you decide to add it, not an AI.

## boid apply: make the machine match the folder

**Not available yet:** `boid apply` is not in ISO r19 or in the `boid` package.

`boid apply` compares the folder with the machine, asks you about what you changed by hand, shows a plan, and after your
`yes` installs, removes and writes what the plan says. It does not upgrade your programs.

Run it in a terminal, as yourself (no `sudo` in front), on an installed Boid. It changes only the machine it runs on. It
first checks the folder, and stops at any mistake.

A shortened example. The folder asks for another time zone and a changed `~/.inputrc`; by hand, a line was added to
`~/.bashrc` and you were put into the group `kvm`.

```
$ boid apply
boid looks at this machine as root too, so sudo asks for your password now.
Password:

file:~/.bashrc: changed by hand on this machine
  (+ is what this machine has, - is what your folder says)
      ...
      +alias la="ls -a"
[k] keep for all machines  [t] keep for this machine  [d] drop: make it as your folder says  [l] later: k
wrote files/bashrc

group:kvm: changed by hand on this machine
  your folder:  not there
  this machine: member
[k] keep for all machines  [t] keep for this machine  [d] drop: make it as your folder says  [l] later: d

In your home folder (written by you, not root)
  |   ~ file     ~/.inputrc                   changed

System
  ~ system   timezone: Europe/Oslo -> Europe/Berlin
      writes /etc/localtime and its line of /etc/rc.conf
Groups
  - group    kvm                          take sam out
No snapshot is taken: this system has none.
The text above is 9 lines long.
Only yes makes these changes, anything else stops. Type yes, or d to see all of it: yes
Done.
```

### The questions

For each thing you changed by hand:

| Type | What happens |
|---|---|
| `k` | keep it: it is written into the folder, for all your machines |
| `t` | keep it for this machine only |
| `d` | drop it: the machine is made as the folder says |
| `l` | later: the machine is not changed for this, and you are asked again next time |

A **conflict** means the folder and this machine differ and boid cannot tell which one is right: both changed, or boid
has no note of how it was before (for example a file the system came with, which you now put into your folder). Then the letters are `f` (your folder
wins: the machine is changed), `m` (this machine wins: boid asks whether for all machines or this one, and writes it into
the folder; Enter there goes back to the question) and `l`.

In the changed lines, `+` is what this machine has and `-` is what your folder says.

What you keep is written into the folder at once. It stays there, also if you stop later.

For a file only root may read, boid does not show what is in it and cannot keep it: you only get `d` (or `f`) and `l`.
`keep` can also refuse, for example when a file looks like it holds a password. boid says why and asks again.

### The plan and your yes

The plan lists your home folder first, then the system. It says if a snapshot is taken. Nothing on the machine is changed until you
type `yes`, the whole word. Any other answer stops.

The first `apply` also notes programs that came with your profile as "installed by you", so that a cleanup of unused
programs does not remove them. The plan counts them; `boid diff` does not list them.

Long files are cut short. Type `d` at the question to read every line of every file, page by page (Enter for more, `q`
to go back). Then you get the same question again.

If the plan takes away something the machine may not start or be repaired without (for example the kernel, the
bootloader, NetworkManager, or your group `wheel`), boid first asks you to type its name.

### The password

`apply` always asks for your password, also if you used `sudo` a minute ago. It is about to change the whole system, and
it must read some files that only root may read.

### If it stops

- **Ctrl-C** at the password or at a question before your `yes`: nothing on the machine was changed.
- **Ctrl-C while it works:** the step that is running is finished, then boid stops.
- **An error:** boid stops, shows the message, and lists what is "Done" and what is "Not done". What was done stays done.
  Your home folder is written only after the system part went well. If one home file fails, the others are still written.

In all cases: repair what the message names and run `boid apply` again. It looks again and does what is left.

After a power cut during an installation, the next `boid apply` can stop once with "the RSA signature is not valid": a
download was only half written, and it is deleted. Run `boid apply` once more.

### "Left for later"

These things were not changed on this machine: you answered `l`, or boid could not check them (the reason stands behind
the name), or you kept it and it still differs. Look with `boid diff`; the next `boid apply` takes them up again.

Exit codes: `0` done, `1` error or stopped, `2` something was left for later or not done (Ctrl-C at a question about a change
gives `130`; at the password, the typed name or the plan question it gives `1`).

### Saved copies

Before boid deletes a file, or replaces one that is not as boid last noted it, it saves a copy. System files go to
`/var/lib/boid/dropped`, files of your home folder to `~/.local/state/boid/dropped`. There is one folder per run, named
by date and time (UTC). In it, `0` is a copy and `0.json` says which file it was (and its mode and owner); then `1`, and
so on.

To get a file back, find it and copy it. For a file of your home folder:

```sh
grep -r --include='*.json' '"path"' ~/.local/state/boid/dropped
cp -P ~/.local/state/boid/dropped/FOLDER/0 ~/.inputrc
```

For a system file:

```sh
sudo grep -r --include='*.json' '"path"' /var/lib/boid/dropped
sudo cp -P /var/lib/boid/dropped/FOLDER/0 /etc/motd
```

A copy is readable only by its owner. If the file was gone before you copied, set its mode again, for example
`sudo chmod 644 /etc/motd`. After that, `boid diff` shows the file as changed by hand.

boid removes folders older than the last 10, but only after a run that went well. After failed runs they pile up.

### Going back with a snapshot

Only on the encrypted setup (Btrfs). Before it changes the system, `apply` takes a snapshot and tells you its number. To
go back:

```sh
sudo void-rollback NUMBER     # list: sudo snapper --no-dbus -c root list
```

Then restart. This puts back the **whole system** as it was, also changes made after the `apply`. It does not put back
`/home` (so not your boid folder and not the files `apply` wrote there). Undo the change in your folder too, or the next
`apply` plans it again.

**A new keyboard layout for the disk password goes back with the rollback.** After `apply` you type the disk password
with the new layout from the next start, also in older entries of the boot menu. After `void-rollback` you type it with
the old layout again, from the start after the rollback. The plan says so before you type `yes`: read it.

On the unencrypted setup there are no snapshots. To undo, set the folder back (with Git) and run `boid apply` again. An
older version of a program may not be available any more.

### The Git offer

After a run that ended without an error, if the folder has changes that are not committed, boid lists them and asks
`Commit them now? [y/N]`, then perhaps `Push to ...? [y/N]`. Enter means no. Your own Git hooks and filters run.

It does **not offer a commit** if the folder is on no branch, a merge or rebase is under way, something is already staged
or unmerged, there is a submodule, a file looks like it holds a secret, or boid cannot look into a file. It does **not
offer a push** if your branch does not follow one branch elsewhere, a push would go somewhere else than you fetch from,
or older commits are not pushed yet. It says which. Then use Git yourself:

```sh
cd ~/boid
git status          # look at what changed
git add -A
git commit -m "my machine"
git log @{u}..      # what a push would send
git push
```

If the reason was a secret, do not commit: take the password or key out of the file first.

### Private files

A file that only you (or only root) may read should stay like that. Git does not remember this, so the folder has to say
it: `mode = "0600"` in the `files` entry. `keep` writes that for you. For a file inside a listed folder it cannot, and
tells you the entry to write. Check the mode of a new private file that you add to the folder by hand: without `mode`,
it can be created readable by others.

## Good to know

- **Root-only files:** if your folder holds the same content as a file that only root may read, boid's record keeps a
  checksum of it, and every account on the computer can read that record. Another account could use it to try out
  guesses, for example at a weak password.
- **The download summary** of the package program (xbps) during `apply` can name packages that are not installed. The
  plan is what counts.
- **A harmful program running under your name** shares your terminal. It could imitate or overwrite what boid shows. boid
  cannot prevent that.
- **Folders only root may open:** boid cannot see files that you added there by hand.
- **Encrypted folders** (git-crypt): boid reads the files unencrypted, so if they hold secrets it offers no commit. Commit
  with Git yourself.

## The language on one page

A file is a list of `name = value`. No commas, no semicolons. `#` starts a comment.

```
# common.boid: what all your machines share
profile  = "full"                     # what Boid ships: "minimal" or "full"
packages = [ "gimp" "htop" ]          # programs in addition
remove   = [ "vlc" ]                  # shipped, but not wanted
services = { sshd = true  libvirtd = false }
locked   = { gimp = "3.0.4_1" }       # exact version
system   = { timezone = "Europe/Berlin"  locale = "en_US.UTF-8"  keymap = "de" }
user     = { name = "sam"  groups = [ "wheel" "video" ] }
files    = { "~/.config/kitty" = "files/kitty" }          # where it belongs = copy in the folder
ignore   = [ "~/.config/kitty/current-theme.conf" ]       # written by a program itself
```

```
# machines/<name of the machine>.boid: only what differs there; it wins over common.boid
disk = { setup = "S-01" }
```

For a program on all your machines except one: list it under `packages` in `common.boid` and under `remove` in that
machine's file. A `locked` line in `common.boid` does not count on that machine.

A `files` entry in a machine file always says where the copy is (`from`), even to change only the mode:
`files = { "~/.zshrc" = { from = "files/.zshrc" mode = "0600" } }`.

**A second machine** that uses the same folder: write `machines/<its name>.boid` yourself (it may be empty).
`boid init` writes no record for it (it is only for a new folder), so `/etc` is not checked there until the first
`boid apply`, which writes one. What the folder asks for
and that machine lacks reads "Planned", every other difference "Changed by hand". Do not run `boid init --dir`
somewhere else just to get a record: that machine's own programs and
config files would then show up as removals and changes.

Values are "text", whole numbers, `true` or `false`, lists `[ ... ]` and groups `{ ... }`. A mistake gives the file, the
line and how to fix it.

The folder also has `AGENTS.md`: instructions for an AI assistant, so that you can ask one to change the files. It may
edit and check them, and then asks you to run `boid apply`; it never runs it. A folder made by an earlier boid keeps its
old `AGENTS.md`, which says that boid cannot apply anything: tell your assistant to ask you to run `boid apply` instead.

## What is not covered

- Your personal files, browser profiles and logins.
- Passwords and keys (comes in stage 4).
- Flatpak apps, editor extensions, containers, Nix profiles, programs installed with cargo, npm, pipx or JetBrains Toolbox.
  `boid init` lists what it finds of these.
- Settings changed by hand in `/etc` that are not in your folder: boid tells you that they changed. It keeps one only
  when you ask: `boid keep file:/etc/NAME --common` (or `--machine-only`).
- Systems that are not Boid.

## What comes next

| Stage | What it adds |
|---|---|
| 2 | [`boid apply`](#boid-apply-make-the-machine-match-the-folder): written, not in the package yet |
| 3 | versions that really stay, and `boid update` |
| 4 | secrets, and getting the whole machine back from the Boid USB stick |
