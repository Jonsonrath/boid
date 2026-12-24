#!/bin/bash
# Test of the sops + age secret handling (secrets/, docs/secrets.md) on an INSTALLED S-01 Full system in a VM.
# FAKE data only: the Firefox-export CSV (50 rows) is generated here at test time into gitignored vm/secrets/secrets-test/.
#   test/secrets-test.sh vm --install-run test/logs/<stamp>-install-m-s01-full [--lock test-vm2] [--ssh-port 2225] [--out docs/evidence/secrets/<tag>]
#   test/secrets-test.sh gen CSV            (write a fake export)
#   test/secrets-test.sh guest setup|main|scan|after <user>   (runs INSIDE the VM from the seed cdrom; prints only CHK|name|PASS|FAIL|detail lines)
# The VM boots an overlay of the install disk (the original is never modified). The guest never prints a value: the host checks
# serial.log and the evidence for every generated value afterwards. Needs the finished install run + vm/secrets/m-s01-full.env.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")"); MODE=${1:-}; shift || true

gen() { python3 - "$1" <<'PY'
import csv, random, secrets, sys, time, uuid
H = ["url","username","password","httpRealm","formActionOrigin","guid","timeCreated","timeLastUsed","timePasswordChanged"]
t = lambda: secrets.token_urlsafe(18)
now = int(time.time() * 1000)
def row(i, user=None, pw=None, realm=""):
    h = f"https://site{i}-{secrets.token_hex(4)}.example.test"
    return [h + f"/login?id={secrets.token_hex(4)}", user or f"user{i}-{secrets.token_hex(5)}@example.test", pw or "FPW-" + t(),
            realm, "" if realm else h, "{" + str(uuid.uuid4()) + "}", now - random.randrange(10**10), now - random.randrange(10**8), now - random.randrange(10**9)]
rows = [row(1, user=f"comma,{secrets.token_hex(4)},user", pw=f'FPW-{t()}"quoted",and,commas'),
        row(2, pw=f"FPW-{t()}\nsecond line {t()}\r\nthird"),
        row(3, user=f'"{secrets.token_hex(6)}"', pw=f"  FPW-{t()}  "),
        row(4, user=f"ünï-{secrets.token_hex(4)}-日本", pw=f"FPW-pässwörd-ñ-{t()}"),
        row(5, pw=f"FPW-{t()}", realm="Basic Auth, Realm \"x\"")]
rows += [row(i) for i in range(6, 51)]
with open(sys.argv[1], "w", newline="", encoding="utf-8") as f:
    w = csv.writer(f, quoting=csv.QUOTE_ALL, lineterminator="\n"); w.writerow(H); w.writerows(rows)
PY
}
needles() { python3 - "$1" <<'PY'   # every single-line field value of 12+ chars (what must never appear anywhere else)
import csv, sys
v = {x for r in list(csv.reader(open(sys.argv[1], newline="", encoding="utf-8")))[1:] for x in r if len(x) >= 12 and "\n" not in x and "\r" not in x}
print("\n".join(sorted(v)))
PY
}

# ====================================================================== guest side
guest() {
PH=${1:?phase}; U=${2:-tester}; N=0; NF=0
CHK() { N=$((N+1)); [ "$2" = FAIL ] && NF=$((NF+1)); printf 'CHK|%s|%s|%s\n' "$1" "$2" "$(printf '%s' "$3" | tr '\n\r|' '   ' | cut -c1-200)"; }
t() { local n=$1; shift; local e; e=$("$@" 2>&1 >/dev/null); local rc=$?; [ $rc = 0 ] && CHK "$n" PASS "" || CHK "$n" FAIL "rc=$rc $e"; }
tf() { local n=$1; shift; "$@" >/dev/null 2>&1 && CHK "$n" FAIL "unexpectedly succeeded" || CHK "$n" PASS "failed as required"; }   # must fail
W=$HOME/st; RT=${XDG_RUNTIME_DIR:-}; SEED=/mnt/seed; NEED=$RT/needles.txt
export PATH=$W/tools/bin:$PATH
case $PH in
setup)   # as root (sudo): mount the seed, install the tools from the official Void repo
  mkdir -p $SEED; mountpoint -q $SEED || mount -o ro /dev/disk/by-label/VOIDSEED $SEED
  xbps-install -Sy sops age >/tmp/secrets-xbps.log 2>&1; rc=$?
  [ $rc = 0 ] && CHK xbps-install-sops-age PASS "$(xbps-query -p pkgver sops) $(xbps-query -p pkgver age) from $(xbps-query -p repository sops)" || CHK xbps-install-sops-age FAIL "rc=$rc $(tail -n 2 /tmp/secrets-xbps.log)"
  echo "CHK_SUMMARY|setup|$N|$NF";;
main)    # as the test user, in a real login session
  mountpoint -q $SEED || { CHK seed-mounted FAIL "no seed"; exit 1; }
  rm -rf $W; mkdir -p $W/priv; cp -r $SEED/secrets $W/tools; chmod +x $W/tools/bin/*
  t runtime-dir-is-tmpfs sh -c "[ -n '$RT' ] && [ \"\$(stat -f -c %T '$RT')\" = tmpfs ] && [ \"\$(stat -c %a '$RT')\" = 700 ]"
  [ -n "$RT" ] || { CHK abort FAIL "XDG_RUNTIME_DIR not set in this session"; exit 1; }
  python3 -c "
import csv,sys; print(*sorted({x for r in list(csv.reader(open('$SEED/fake-firefox.csv',newline='',encoding='utf-8')))[1:] for x in r if len(x)>=12 and '\n' not in x and '\r' not in x}),sep='\n')" > "$NEED"; chmod 600 "$NEED"
  CHK needles-prepared PASS "$(wc -l < "$NEED") values (not shown)"
  t tools-present sh -c "sops --version >/dev/null && age --version && age-keygen --version"
  CHK_INFO_V="$(sops --version 2>&1 | head -1 | tr -d '\n') | $(age --version)"; echo "CHK_INFO|versions|$CHK_INFO_V"
  # ---- key + config
  cd $W/priv && git init -q && git config user.email t@example.invalid && git config user.name t
  KEY=$HOME/.config/sops/age/keys.txt; unset SOPS_AGE_KEY_FILE
  t secrets-init secrets-init .
  t key-mode-0600 sh -c "[ \"\$(stat -c %a $KEY)\" = 600 ] && [ \"\$(stat -c %a $(dirname $KEY))\" = 700 ]"
  t sops-yaml-public-only sh -c "grep -q age1 .sops.yaml && ! grep -q AGE-SECRET-KEY .sops.yaml"
  H1=$(sha256sum < $KEY); secrets-init . >/dev/null 2>&1; [ "$H1" = "$(sha256sum < $KEY)" ] && CHK secrets-init-idempotent PASS "identity untouched on 2nd run" || CHK secrets-init-idempotent FAIL changed
  # ---- import (quoting, commas, newlines); the export lives on tmpfs, as docs/secrets.md tells the user
  cp $SEED/fake-firefox.csv $RT/ff-export.csv
  tf import-refuses-non-firefox-csv secrets-import-firefox $W/tools/example/.envrc -o $W/priv/bad.enc.json
  t import-shred secrets-import-firefox $RT/ff-export.csv -o $W/priv/firefox.enc.json --shred
  t import-input-removed sh -c "[ ! -e $RT/ff-export.csv ]"
  cp $SEED/fake-firefox.csv $RT/ff-export.csv
  tf import-refuses-overwrite secrets-import-firefox $RT/ff-export.csv -o $W/priv/firefox.enc.json
  t import-keeps-input-on-refusal sh -c "[ -e $RT/ff-export.csv ]"; rm -f $RT/ff-export.csv
  t enc-file-mode-0600 sh -c "[ \"\$(stat -c %a $W/priv/firefox.enc.json)\" = 600 ] && [ ! -e $W/priv/bad.enc.json ] && [ ! -e $W/priv/firefox.enc.json.tmp ]"
  t ciphertext-has-no-values sh -c "! grep -aqF -f '$NEED' $W/priv/firefox.enc.json && grep -q 'ENC\[AES256_GCM' $W/priv/firefox.enc.json"
  # ---- decrypt at use time into the runtime dir
  P=$(secrets-unlock $W/priv/firefox.enc.json 2>/dev/null); [ "$P" = "$RT/secrets/firefox.json" ] && CHK unlock-path-in-runtime-dir PASS "under XDG_RUNTIME_DIR/secrets" || CHK unlock-path-in-runtime-dir FAIL "path=$P"
  t unlock-modes sh -c "[ \"\$(stat -c %a $RT/secrets)\" = 700 ] && [ \"\$(stat -c %a $RT/secrets/firefox.json)\" = 600 ] && [ \"\$(stat -f -c %T $RT/secrets/firefox.json)\" = tmpfs ]"
  python3 - "$SEED/fake-firefox.csv" "$RT/secrets/firefox.json" <<'PY' && CHK roundtrip-equals-csv PASS "all rows and fields equal" || CHK roundtrip-equals-csv FAIL mismatch
import csv, json, sys
rows = list(csv.DictReader(open(sys.argv[1], newline="", encoding="utf-8")))
got = json.load(open(sys.argv[2]))["logins"]
assert got == rows and len(rows) == 50
assert any("," in r["username"] for r in rows) and any("\n" in r["password"] for r in rows) and any('"' in r["password"] for r in rows)
assert any(r["httpRealm"] for r in rows) and any(not r["httpRealm"] for r in rows) and any(not r["password"].isascii() for r in rows)
PY
  # ---- wrong / missing key, bad runtime dir: clean failure, no output left, no values in the error text
  LS0=$(ls -A $RT/secrets | tr '\n' ' '); age-keygen -o $W/other.key >/dev/null 2>&1
  # SOPS_AGE_KEY_FILE does not hide ~/.config/sops/age/keys.txt (observed), so each case also points HOME at an empty dir
  for c in "wrong-key:SOPS_AGE_KEY_FILE=$W/other.key" "missing-key-file:SOPS_AGE_KEY_FILE=$W/nonexistent" "no-default-key:SOPS_AGE_KEY_FILE="; do
    n=${c%%:*}; e=${c#*:}; mkdir -p $W/emptyhome
    env -u XDG_CONFIG_HOME HOME=$W/emptyhome "$e" secrets-unlock $W/priv/firefox.enc.json >$W/o.txt 2>$W/e.txt; rc=$?
    { [ $rc != 0 ] && [ "$(ls -A $RT/secrets | tr '\n' ' ')" = "$LS0" ] && [ ! -s $W/o.txt ] && ! grep -aqF -f "$NEED" $W/e.txt; } && CHK "fails-cleanly-$n" PASS "rc=$rc, nothing left in runtime dir, error text: $(head -c 80 $W/e.txt | tr '\n' ' ')" || CHK "fails-cleanly-$n" FAIL "rc=$rc"
  done
  tf refuses-without-runtime-dir env -u XDG_RUNTIME_DIR secrets-unlock $W/priv/firefox.enc.json
  tf refuses-non-tmpfs-runtime-dir env XDG_RUNTIME_DIR=$W secrets-unlock $W/priv/firefox.enc.json
  # ---- recipients, rotation, machine/user separation by key (on a copy)
  cp $W/priv/firefox.enc.json $W/priv/rot.enc.json; age-keygen -o $W/second.key >/dev/null 2>&1; P1=$(age-keygen -y $KEY | head -1); P2=$(age-keygen -y $W/second.key | head -1)
  printf "creation_rules:\n  - path_regex: '\\\\.enc\\\\.json\$'\n    age: \"%s,%s\"\n" $P1 $P2 > $W/priv/.sops.yaml
  t add-recipient-updatekeys sops updatekeys -y $W/priv/rot.enc.json
  t second-key-decrypts env SOPS_AGE_KEY_FILE=$W/second.key sops decrypt $W/priv/rot.enc.json
  printf "creation_rules:\n  - path_regex: '\\\\.enc\\\\.json\$'\n    age: \"%s\"\n" $P2 > $W/priv/.sops.yaml
  t remove-recipient-updatekeys sops updatekeys -y $W/priv/rot.enc.json
  t rotate-data-key env SOPS_AGE_KEY_FILE=$W/second.key sops rotate -i $W/priv/rot.enc.json
  tf removed-key-cannot-decrypt sops decrypt $W/priv/rot.enc.json
  t remaining-key-decrypts env SOPS_AGE_KEY_FILE=$W/second.key sops decrypt $W/priv/rot.enc.json
  printf "creation_rules:\n  - path_regex: '\\\\.enc\\\\.json\$'\n    age: \"%s\"\n" $P1 > $W/priv/.sops.yaml; rm -f $W/priv/rot.enc.json
  # ---- consumption in a dev shell: env of one child only, no file
  mkdir -p $W/proj; cp -r $W/tools/example/. $W/proj/; TOK=FAKE-TOKEN-$(head -c 18 /dev/urandom | base64 | tr '/+' '_-'); echo "$TOK" >> "$NEED"
  printf '{"API_TOKEN":"%s"}' "$TOK" | sops --config $W/priv/.sops.yaml encrypt --input-type json --output-type json --filename-override $W/proj/dev.enc.json /dev/stdin > $W/proj/dev.enc.json
  WANT=$(printf %s "$TOK" | sha256sum)
  [ "$(cd $W/proj && sops exec-env dev.enc.json 'printf %s "$API_TOKEN" | sha256sum')" = "$WANT" ] && CHK exec-env-child-sees-secret PASS "hash equal" || CHK exec-env-child-sees-secret FAIL "hash differs"
  t parent-env-has-no-secret sh -c "! env | grep -q API_TOKEN"
  # nix: a path flake directory is copied WHOLE into the world-readable store; only ciphertext may be there (offline check, no network)
  SRC=$(nix eval --raw --impure --expr "builtins.toString (builtins.path { path = $W/proj; name = \"proj-src\"; })" 2>/dev/null)
  [ -s "$SRC/dev.enc.json" ] && grep -q 'ENC\[AES256_GCM' "$SRC/dev.enc.json" && ! grep -qF "$TOK" "$SRC/dev.enc.json" && CHK store-copy-is-ciphertext-only PASS "flake dir copied into /nix/store with the encrypted file only" || CHK store-copy-is-ciphertext-only FAIL "src=${SRC:-none}"
  # evaluating the real flake needs the nixpkgs tarball from github; the VM's download may stall (then SKIP, not PASS)
  ( cd $W/proj && timeout 600 nix eval --raw "path:$W/proj#devShells.x86_64-linux.default.drvPath" > $W/nix.out 2>$W/nix.err ); rc=$?
  if [ $rc = 0 ]; then CHK nix-flake-eval-example PASS "nix $(nix --version | tr -d '\n')"; elif [ $rc = 124 ]; then CHK nix-flake-eval-example SKIP "timeout after 600s (nixpkgs download in the VM stalled); not verified"; else CHK nix-flake-eval-example FAIL "rc=$rc $(tail -n 2 $W/nix.err | tr '\n' ' ')"; fi
  # ---- audit: clean repo passes, planted plaintext / identity / csv fail (also in history)
  cd $W/priv && cp $W/proj/dev.enc.json . && git add -A && git commit -qm enc; o=$(secrets-audit . 2>&1); [ $? = 0 ] && CHK audit-clean-repo PASS "$o" || CHK audit-clean-repo FAIL "$o"
  rm -rf $W/priv2; cp -r $W/priv $W/priv2; cd $W/priv2; echo '{"a":"plain"}' > bad.enc.json; git add bad.enc.json; git commit -qm bad; rm bad.enc.json; git add -A; git commit -qm rm
  tf audit-catches-plaintext-json-in-history secrets-audit $W/priv2
  rm -rf $W/priv2; cp -r $W/priv $W/priv2; cd $W/priv2; echo "AGE-SECRET-KEY-""1FAKEFAKEFAKE" > n.txt; : > export.csv; git add -A; git commit -qm k
  tf audit-catches-identity-and-csv secrets-audit $W/priv2; rm -rf $W/priv2
  cd $W/priv; [ "$(git ls-files | tr '\n' ' ')" = ".sops.yaml dev.enc.json firefox.enc.json " ] && CHK repo-has-only-ciphertext-and-config PASS "$(git ls-files | tr '\n' ' ')" || CHK repo-has-only-ciphertext-and-config FAIL "$(git ls-files | tr '\n' ' ')"
  t no-values-in-git-tree sh -c "! git grep -aF -f '$NEED' \$(git rev-list --all)"
  t no-values-in-git-history sh -c "! git log -p --all | grep -aqF -f '$NEED'"
  t no-values-in-shell-history sh -c "! grep -aqF -f '$NEED' \$HOME/.bash_history \$HOME/.zsh_history 2>/dev/null"
  # leave the decrypted file in place on purpose: the logout / reboot check proves it disappears
  secrets-unlock $W/priv/firefox.enc.json >/dev/null && t decrypted-present-before-logout sh -c "[ -s $RT/secrets/firefox.json ]"
  echo "CHK_SUMMARY|main|$N|$NF";;
scan)    # as root: look for any value anywhere on the disk (except tmpfs)
  NEED=/dev/shm/needles.$$; mountpoint -q $SEED || mount -o ro /dev/disk/by-label/VOIDSEED $SEED
  python3 -c "
import csv; print(*sorted({x for r in list(csv.reader(open('$SEED/fake-firefox.csv',newline='',encoding='utf-8')))[1:] for x in r if len(x)>=12 and '\\n' not in x and '\\r' not in x}),sep='\\n')" > "$NEED"; [ -s "$NEED" ] || { CHK abort FAIL "no needles"; exit 1; }
  echo "planted-control-$(head -1 "$NEED")" > /tmp/scan-control.txt; head -1 "$NEED" >> /tmp/scan-control.txt
  c=$(grep -rlaF -D skip -f "$NEED" /tmp 2>/dev/null | grep -c scan-control); [ "$c" = 1 ] && CHK scanner-finds-planted-control PASS "positive control found" || CHK scanner-finds-planted-control FAIL "count=$c"; rm -f /tmp/scan-control.txt
  for d in /nix/store /nix/var /home /root /tmp /var /etc /opt /usr/local; do
    [ -d $d ] || continue; s=$(date +%s)
    h=$(grep -rlaF -D skip -f "$NEED" --exclude-dir=proc --exclude-dir=sys $d 2>/dev/null | head -5 | tr '\n' ' ')
    [ -z "$h" ] && CHK "no-values-in-${d//\//_}" PASS "scanned in $(( $(date +%s) - s ))s" || CHK "no-values-in-${d//\//_}" FAIL "files: $h"
  done
  rm -f "$NEED"; echo "CHK_SUMMARY|scan|$N|$NF";;
after)   # as the test user in a NEW login: the previous session's decrypted files must be gone
  [ -n "$RT" ] || { CHK abort FAIL "XDG_RUNTIME_DIR not set"; exit 1; }
  [ ! -e "$RT/secrets" ] && [ ! -e "$RT/needles.txt" ] && CHK runtime-secrets-gone PASS "no secrets/ and no needles in $RT: $(ls -A $RT | wc -l) entries" || CHK runtime-secrets-gone FAIL "still there: $(ls -A $RT | tr '\n' ' ')"
  echo "CHK_SUMMARY|after|$N|$NF";;
esac
}

# ====================================================================== host side
vm() {
  . "$D/../builder/lib.sh"
  INST=; LOCK=; PORT=2225; OUT=$REPO/docs/evidence/secrets/$(date +%Y%m%d-%H%M); REBOOT=1
  while [ $# -gt 0 ]; do case $1 in --install-run) INST=$(realpath "$2"); shift 2;; --lock) LOCK=$2; shift 2;; --ssh-port) PORT=$2; shift 2;; --out) OUT=$(realpath -m "$2"); shift 2;; --no-reboot) REBOOT=0; shift;; *) die "unknown arg $1";; esac; done
  [ -f "$INST/disk.qcow2" ] || die "need --install-run <finished S-01 Full install run dir>"
  SF=$VM_DIR/secrets/m-s01-full.env; [ -f "$SF" ] || die "no $SF"
  if [ -z "$LOCK" ]; then for n in test-vm2 test-vm; do lock_alive $n || { LOCK=$n; break; }; done; fi; [ -n "$LOCK" ] || die "no free VM slot"
  require_no_vm; mkdir -p "$OUT" "$VM_DIR/secrets/secrets-test" "$VM_DIR/tmp"
  SD="python3 $REPO/builder/serial_drive.py"; S=$VM_DIR/secrets/secrets-test; CSV=$S/fake-firefox.csv; gen "$CSV"; needles "$CSV" > $S/needles.txt
  echo "fake export: $(($(wc -l < "$CSV"))) lines, $(wc -l < $S/needles.txt) needles (gitignored vm/secrets/secrets-test/)"
  SEEDDIR=$(mktemp -d "$VM_DIR/tmp/sseed.XXXX"); mkdir "$SEEDDIR/secrets"; cp -r "$REPO/secrets/." "$SEEDDIR/secrets/"; cp "$CSV" "$D/secrets-test.sh" "$SEEDDIR/"
  SEEDISO=$VM_DIR/tmp/secrets-seed.iso; mkisofs -quiet -r -J -V VOIDSEED -o "$SEEDISO" "$SEEDDIR" 2>/dev/null; rm -rf "$SEEDDIR"
  : > "$OUT/result.env"; rec() { echo "$1=$2" >> "$OUT/result.env"; echo "[$(date +%T)] $1=$2"; }; ansi() { sed 's/\x1b\[[0-9;?]*[a-zA-Z]//g' | tr -d '\r'; }
  RUNS=(); clean() { for f in "${RUNS[@]:-}"; do [ -n "$f" ] && [ -d "$f" ] && touch "$f/stop"; done; }; trap clean EXIT
  boot() { # <disk> <vars> <name>
    "$D/run-iso.sh" --disk "$1" --vars "$2" --luks-secret "$SF" --layout de --name "$3" --seed "$SEEDISO" --ram 6G --cpus 4 --lock "$LOCK" --ssh-port "$PORT" \
       --timeout 900 --expect 'login:' --hold 7000 > "$VM_DIR/secrets/run-$3.out" 2>&1 &
    for i in $(seq 90); do RUN=$(sed -n 's/^run dir: //p' "$VM_DIR/secrets/run-$3.out" 2>/dev/null); [ -n "$RUN" ] && [ -S "$RUN/serial.sock" ] && break; sleep 1; done
    RUNS+=("$RUN"); t=0; while [ $t -lt 900 ] && ! grep -aq 'login:' "$RUN/serial.log" 2>/dev/null; do sleep 5; t=$((t+5)); done
    grep -aq 'login:' "$RUN/serial.log" 2>/dev/null; }
  drive() { # <log> <timeout> <n> <user> <sudo 0|1> <command>
    env SD_USER=$4 SD_PASS_FILE=$SF SD_SUDO=$5 $SD "$RUN/serial.sock" "$RUN/$1" "$2" "SENT_$3" -- "$6; echo SENT_\$(($3-0))" >/dev/null 2>&1; }
  stopvm() { touch "$1/stop"; p=$(cat "$1/qemu.pid" 2>/dev/null); for i in $(seq 40); do kill -0 "$p" 2>/dev/null || return 0; sleep 2; done; }
  G="bash /mnt/seed/secrets-test.sh guest"
  boot "$INST/disk.qcow2" "$INST/OVMF_VARS.qcow2" secrets-1 && rec boot1 PASS || { rec boot1 FAIL; rec verdict FAIL-boot; exit 1; }
  RUN1=$RUN; rec run1 "$(basename "$RUN1")"
  logout() { env SD_USER=tester SD_PASS_FILE=$SF $SD "$RUN/serial.sock" "$RUN/logout.log" 90 "SENT_$1" -- "echo SENT_\$(($1-0)); exit" >/dev/null 2>&1; sleep 10; }   # last session closes: elogind removes /run/user/<uid>
  drive setup.log 900 11 tester 1 "sudo sh -c 'mkdir -p /mnt/seed; mountpoint -q /mnt/seed || mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'; sudo $G setup tester"; logout 21
  drive main.log 3600 12 tester 0 "$G main tester"; logout 22                # the decrypted file is still in the runtime dir when the session ends
  drive after.log 300 13 tester 0 "$G after tester"; logout 23
  drive scan.log 2400 14 tester 1 "sudo $G scan tester"; logout 24
  if [ $REBOOT = 1 ]; then                                                   # unlock again, power off with the session open, boot the same overlay, check again
    drive pre-reboot.log 300 15 tester 1 "PATH=\$HOME/st/tools/bin:\$PATH secrets-unlock \$HOME/st/priv/firefox.enc.json >/dev/null && test -s \$XDG_RUNTIME_DIR/secrets/firefox.json && echo unlocked_before_reboot; sudo sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'"; stopvm "$RUN1"
    boot "$RUN1/overlay.qcow2" "$RUN1/OVMF_VARS.qcow2" secrets-2 && rec boot2 PASS || rec boot2 FAIL
    RUN2=$RUN; drive after2.log 300 16 tester 1 "sudo sh -c 'mkdir -p /mnt/seed; mount -o ro /dev/disk/by-label/VOIDSEED /mnt/seed'; $G after tester"; logout 25
    drive poweroff2.log 180 17 tester 1 "sudo sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'"; stopvm "$RUN2"
  else drive poweroff.log 180 17 tester 1 "sudo sh -c '(sleep 2; poweroff) >/dev/null 2>&1 &'"; stopvm "$RUN1"; fi
  # evidence: only CHK lines are kept, then the host greps everything that was recorded for any generated value
  for f in setup main scan after pre-reboot after2; do [ -f "$RUN1/$f.log" ] && ansi < "$RUN1/$f.log" | grep -aE '^(CHK\||CHK_INFO|CHK_SUMMARY|unlocked_before_reboot)' >> "$OUT/checks.txt"; done
  [ -f "${RUN2:-/x}/after2.log" ] && ansi < "$RUN2/after2.log" | grep -aE '^(CHK\||CHK_SUMMARY)' | sed 's/^CHK|runtime-secrets-gone/CHK|runtime-secrets-gone-after-reboot/;/^CHK_SUMMARY/d' >> "$OUT/checks.txt"
  NP=$(grep -c '^CHK|[^|]*|PASS|' "$OUT/checks.txt"); NF=$(grep -c '^CHK|[^|]*|FAIL|' "$OUT/checks.txt"); rec checks_pass "$NP"; rec checks_fail "$NF"
  grep -E '^CHK\|[^|]*\|FAIL\|' "$OUT/checks.txt" > "$OUT/failures.txt"
  LEAK=$(grep -rlaF --exclude='*.qcow2' -f $S/needles.txt "$OUT" "$RUN1" ${RUN2:+"$RUN2"} 2>/dev/null | grep -v 'qcow2$\|/OVMF\|cmdline\|\.ppm$\|\.png$' | tr '\n' ' ')   # serial logs, screens excluded (binary), outputs
  [ -z "$LEAK" ] && rec host_grep_serial_and_evidence "PASS (no generated value in $(ls "$RUN1" | wc -l) run files + evidence)" || rec host_grep_serial_and_evidence "FAIL $LEAK"
  GL=$(cd "$REPO" && git grep -aIlF -f $S/needles.txt -- . 2>/dev/null; git grep -aIlF -f $S/needles.txt HEAD 2>/dev/null); [ -z "$GL" ] && rec host_grep_git_tree PASS || rec host_grep_git_tree "FAIL $GL"
  grep -q '^CHK_SUMMARY|main' "$OUT/checks.txt" && grep -q '^CHK_SUMMARY|scan' "$OUT/checks.txt" && grep -q '^CHK_SUMMARY|after' "$OUT/checks.txt" && rec complete yes || rec complete NO
  [ "$NF" = 0 ] && [ -z "$LEAK" ] && [ -z "$GL" ] && grep -q 'complete=yes' "$OUT/result.env" && rec verdict PASS || rec verdict FAIL
  cat "$OUT/result.env"; grep -q 'verdict=PASS' "$OUT/result.env"
}

case $MODE in gen) gen "$@";; guest) guest "$@";; vm) vm "$@";; *) sed -n 2,9p "$0"; exit 2;; esac
