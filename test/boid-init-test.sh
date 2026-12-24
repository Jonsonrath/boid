#!/bin/bash
# The `boid` package on a really installed Boid (throwaway overlay, the install disk is only read): install from a seed
# cdrom, `boid init --yes` with the sudo password typed at its prompt, check, diff; add a group by hand, diff, remove it; reboot, log in at the greeter, diff again.
#   test/boid-init-test.sh <install-run-dir> <secrets-env> <outdir> [--lock test-vm|test-vm2] [--ssh-port P]
# The disk must be a fresh install (never logged in to). Needs the built package in out/binpkgs.
set -euo pipefail
D=$(cd "$(dirname "$0")" && pwd); . "$D/../builder/lib.sh"
RUNSRC=$(realpath "$1"); SF=$(realpath "$2"); O=$(realpath -m "$3"); shift 3; LOCK=test-vm; PORT=2223
while [ $# -gt 0 ]; do case $1 in --lock) LOCK=$2;; --ssh-port) PORT=$2;; *) die "unknown arg $1";; esac; shift 2; done
mkdir -p "$O" "$VM_DIR/tmp"; SD="python3 $REPO/builder/serial_drive.py"; QMP="python3 $D/qmp.py"
NAME=boid-$(basename "$RUNSRC" | sed 's/.*-install-//')

# seed: the package and the signed index of the local repo
d=$(mktemp -d "$VM_DIR/tmp/boid-seed.XXXX")
# the version of the template: out/binpkgs keeps older revisions too
T=$REPO/pkgs/srcpkgs/runkit/template; VER=$(sed -n 's/^version=//p' "$T")_$(sed -n 's/^revision=//p' "$T")
cp "$REPO/out/binpkgs/boid-$VER".x86_64.xbps* "$REPO/out/binpkgs/x86_64-repodata" "$d/"
cat > "$d/lib.sh" <<'EOT'
ok() { if eval "$2"; then echo "CHECK $1 PASS"; else echo "CHECK $1 FAIL"; fi; }
show() { echo "@@BEGIN $1"; cat; echo "@@END $1"; }
# boid as the user: diff and check, their exit codes and their text
look() {
  local rc
  boid check 2>&1 | show "check$1.txt"; rc=${PIPESTATUS[0]}; ok "check$1_exit0($rc)" "[ $rc = 0 ]"
  boid diff 2>&1 | show "diff$1.txt"
  boid diff --json >/tmp/diff.json 2>&1; rc=$?; show "diff$1.json" </tmp/diff.json
  ok "diff$1_exit0($rc)" "[ $rc = 0 ]"
  ok "diff$1_no_changes" "grep -q '\"changes\": \[\]' /tmp/diff.json && grep -q '\"record\": true' /tmp/diff.json"
}
EOT
cat > "$d/install.sh" <<'EOT'
. /mnt/seed/lib.sh
sudo xbps-install -Sy -R /mnt/seed boid 2>&1 | tail -n 8; ok installed "xbps-query boid >/dev/null"
xbps-query -p pkgver boid
ok version "[ \"\$(xbps-query -p pkgver boid)\" = boid-@VER@ ]"
ok package_files "xbps-query -f boid | grep -q '^/usr/bin/boid' && [ -s /usr/share/boid/profiles/full.packages ] && [ -f /usr/share/nvim/runtime/syntax/boid.vim ]"
ok fresh_disk "[ ! -e /var/lib/boid ] && [ ! -e \$HOME/boid ]"
EOT
cat > "$d/init.sh" <<'EOT'
. /mnt/seed/lib.sh
sudo -k; ok sudo_wants_password "! sudo -n true 2>/dev/null"
boid init --yes 2>&1 | tee /tmp/init.out; rc=${PIPESTATUS[0]}; show init.txt </tmp/init.out; ok "init_exit0($rc)" "[ $rc = 0 ]"
ok record_owner "[ \"\$(stat -c '%U:%G %a' /var/lib/boid /var/lib/boid/record.json | tr '\n' ' ')\" = 'root:root 755 root:root 644 ' ]"
show common.boid < ~/boid/common.boid
show machine.boid < ~/boid/machines/$(cat /etc/hostname).boid
look 1
sudo -k
EOT
sed -i "s/@VER@/$VER/" "$d/install.sh"
# a group added by hand is reported, and only it
cat > "$d/group.sh" <<'EOT'
. /mnt/seed/lib.sh
g=$(for n in tape kmem floppy cdrom scanner; do grep -q "^$n:" /etc/group && ! id -nG "$USER" | tr ' ' '\n' | grep -qx "$n" && echo "$n"; done | head -n 1)
ok group_free "[ -n '$g' ]"
sudo gpasswd -a "$USER" "$g"; ok group_added "id -nG $USER | tr ' ' '\n' | grep -qx '$g'"
boid diff 2>&1 | show diff-group.txt
boid diff --json >/tmp/diff.json 2>&1; rc=$?; show diff-group.json </tmp/diff.json
ok "group_diff_exit2($rc)" "[ $rc = 2 ]"
ok group_only_change "[ \$(grep -c '\"item\":' /tmp/diff.json) = 1 ] && grep -q '\"item\": \"group:$g\"' /tmp/diff.json && grep -q '\"kind\": \"hand-made\"' /tmp/diff.json"
sudo gpasswd -d "$USER" "$g"
boid diff --json >/tmp/diff.json 2>&1; rc=$?
ok "group_removed_exit0($rc)" "[ $rc = 0 ]"
ok group_removed_empty "grep -q '\"changes\": \[\]' /tmp/diff.json"
sudo -k
EOT
cat > "$d/again.sh" <<'EOT'
. /mnt/seed/lib.sh
ok desktop_session "pgrep -u \$USER -x mango >/dev/null && pgrep -u \$USER -f noctalia >/dev/null"
look 2
# Neovim, after the diffs: with an empty config, then with the one Boid ships (it fetches its plugins on first start)
if command -v nvim >/dev/null; then
  printf 'vim.cmd("echo 1")\nio.write("ft=" .. vim.bo.filetype .. " syntax=" .. vim.b.current_syntax .. " cs=" .. vim.bo.commentstring .. "\\n")\n' >/tmp/ft.lua
  XDG_CONFIG_HOME=$(mktemp -d) timeout 60 nvim --headless ~/boid/common.boid -c 'luafile /tmp/ft.lua' -c 'qa!' 2>&1 | tee /tmp/nv1
  ok nvim_plain "grep -q 'ft=boid syntax=boid cs=# %s' /tmp/nv1"
  timeout 600 nvim --headless ~/boid/common.boid -c 'luafile /tmp/ft.lua' -c 'qa!' >/tmp/nv2 2>&1; grep -a 'ft=' /tmp/nv2
  ok nvim_shipped_config "[ -f ~/.config/nvim/init.lua ] && grep -aq 'ft=boid syntax=boid cs=# %s' /tmp/nv2"
else echo "CHECK nvim SKIP (no nvim in this profile)"; fi
EOT
SEED=$VM_DIR/tmp/$NAME-$LOCK.iso; mkisofs -quiet -r -J -V VOIDSEED -o "$SEED" "$d" 2>/dev/null; rm -rf "$d"

LK=(); grep -q '^LUKS_PASSPHRASE=' "$SF" && case $RUNSRC in *s01*) LK=(--luks-secret "$SF" --layout de);; esac
"$D/run-iso.sh" --disk "$RUNSRC/disk.qcow2" --vars "$RUNSRC/OVMF_VARS.qcow2" "${LK[@]}" --name "$NAME" --seed "$SEED" --ram 6G --cpus 4 \
   --lock "$LOCK" --ssh-port "$PORT" --timeout 600 --expect 'login:' --hold 3000 > "$O/run.out" 2>&1 &
W=$!; RUN=; for _ in $(seq 60); do RUN=$(sed -n 's/^run dir: //p' "$O/run.out"); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; kill -0 $W 2>/dev/null || die "VM did not start: $(tail -1 "$O/run.out")"; sleep 1; done
rm -f "$O/run.out"; trap 'touch "$RUN/stop"' EXIT
logins() { grep -ac 'login:' "$RUN/serial.log" || true; }
wait_login() { for _ in $(seq 200); do [ "$(logins)" -gt "$1" ] && return 0; kill -0 $W 2>/dev/null || return 1; sleep 3; done; return 1; }
screen() { $QMP "$RUN/qmp.sock" screendump "$RUN/ocr.png" >/dev/null 2>&1; convert "$RUN/ocr.png" -negate -resize 200% png:- 2>/dev/null | tesseract - - 2>/dev/null; }
wait_screen() { for _ in $(seq 60); do screen | grep -Eqi "$1" && return 0; sleep 3; done; return 1; }
secret() { sed -n "s/^$1=//p" "$SF" | $QMP "$RUN/qmp.sock" type de --enter >/dev/null; }
M='mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'
drive() { # <name> <timeout> <SD_SUDO 0|1> <command>; serial logs stay in the run dir (gitignored)
  env SD_USER=tester SD_PASS_FILE="$SF" SD_SUDO="$3" SD_ASK="$([ "$3" = 0 ] && echo 1)" $SD "$RUN/serial.sock" "$RUN/$1.raw" "$2" "SENT_2" -- "$4; echo SENT_\$((1+1))" > "$RUN/$1.drive" 2>&1 \
    || echo "CHECK $1_finished FAIL" >> "$RUN/$1.drive"; }
wait_login 0 || die "no login prompt"
drive install 600 1 "sudo sh -c '$M'; bash /mnt/seed/install.sh"
drive init 600 0 "bash /mnt/seed/init.sh"
drive group 300 0 "sudo sh -c '$M'; bash /mnt/seed/group.sh"
n=$(logins); drive reboot 60 0 "sudo sh -c '(sleep 2; reboot) >/dev/null 2>&1 &'"
[ ${#LK[@]} = 0 ] || { wait_screen 'passphrase|encrypted' && secret LUKS_PASSPHRASE; }
wait_login "$n" || die "no login after the reboot"
wait_screen 'Monday|Tuesday|Wednesday|Thursday|Friday|Saturday|Sunday' || die "no greeter"
secret USER_PASSWORD; sleep 120   # one desktop login, and time for programs to write their config
$QMP "$RUN/qmp.sock" screendump "$O/session.png" >/dev/null 2>&1
drive again 900 1 "sudo sh -c '$M'; sudo -k; bash /mnt/seed/again.sh"
drive off 60 0 "sudo sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'"
sleep 20; touch "$RUN/stop"; wait $W || true; rm -f "$SEED"

# results: CHECK lines, and the files printed between markers; IP addresses masked
clean() { sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' "$@" | tr -d '\r' | sed -E 's/([0-9]{1,3}\.){3}[0-9]{1,3}/x.x.x.x/g'; }
{ echo "disk: $(basename "$RUNSRC")"; echo "run: $(basename "$RUN")"
  for s in install init group again; do clean "$RUN/$s.raw" | grep -a -e '^CHECK ' -e '^boid-' -e '^ft='
    # only init's sudo prompt counts as "asked for the password"
    p='^CHECK '; [ $s != init ] || p='^CHECK \|^sudo asked'; grep -a "$p" "$RUN/$s.drive" || true; done; } > "$O/result.txt"
grep -q '^sudo asked' "$RUN/init.drive" && echo "CHECK sudo_prompt_answered PASS" >> "$O/result.txt" || echo "CHECK sudo_prompt_answered FAIL" >> "$O/result.txt"
for s in init group again; do clean "$RUN/$s.raw" | awk -v o="$O" '/^@@BEGIN /{f=o"/"$2; printf "" > f; next} /^@@END /{close(f); f=""; next} f!=""{print > f}'; done
cat "$O/result.txt"
for c in installed version package_files fresh_disk sudo_wants_password init_exit0 record_owner check1_exit0 diff1_no_changes group_free group_added group_diff_exit2 group_only_change group_removed_exit0 group_removed_empty desktop_session check2_exit0 diff2_no_changes sudo_prompt_answered; do
  grep -q "^CHECK $c.* PASS$" "$O/result.txt" || { echo "not passed: $c"; BAD=1; }; done
! grep -q '^CHECK .* FAIL$' "$O/result.txt" && [ -z "${BAD:-}" ]
