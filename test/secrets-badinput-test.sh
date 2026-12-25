#!/bin/bash
# the secrets tools with bad input, made-up data, in a Void container: test/secrets-badinput-test.sh   (host side; needs podman or docker)
# The rule of every case: the readable file never disappears without a good encrypted one, and nothing readable stays behind.
# Every made-up password starts with MKPW-, so a leftover can be found with grep; no value of a real file is ever involved.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")")
if [ "${1:-}" != guest ]; then
  c=$(command -v podman || command -v docker) || { echo "needs podman or docker" >&2; exit 1; }
  img=boid-secrets-test   # the same image as test/secrets-drop-test.sh
  "$c" image inspect $img >/dev/null 2>&1 || printf 'FROM ghcr.io/void-linux/void-glibc-full\nRUN xbps-install -Syu xbps && xbps-install -y bash python3 git sops age runit && useradd -m -u 1000 tester\n' | "$c" build -q -t $img - || exit 1
  # /mnt/full is the small disk that runs full
  exec "$c" run --rm --network none --memory=1500m --cpus=2 --tmpfs /run/user/1000:mode=1777 --tmpfs /mnt/full:size=256k,mode=1777 -v "$D/..:/src:ro" $img bash /src/test/secrets-badinput-test.sh guest
fi
if [ "$(id -u)" = 0 ]; then
  mkdir -p /opt/s; cp /src/secrets/bin/* /opt/s/; chown tester /run/user/1000
  printf '#!/bin/sh\nexit 0\n' > /usr/local/bin/runkit
  printf '#!/bin/sh\necho "$*" >> $HOME/notes\n' > /usr/local/bin/notify-send; chmod +x /usr/local/bin/runkit /usr/local/bin/notify-send
  exec su tester -c 'PATH=/opt/s:$PATH XDG_RUNTIME_DIR=/run/user/1000 bash /src/test/secrets-badinput-test.sh guest'
fi
R=~/private-config; F=$R/drop; T=$(mktemp -d); FULL=/mnt/full; bad=0; W=
ok() { local n=$1; shift; if "$@" >/dev/null 2>&1; then echo "PASS $n"; else echo "FAIL $n"; bad=1; fi; }
no() { ! "$@"; }
h() { echo 'url,username,password'; }
row() { h; echo "https://a.test,u,MKPW-$1"; }
imp() { secrets-import-firefox "$@" --shred; }
# is this password in one of the encrypted files?
saved() { local f; for f in "$R"/*.enc.json "$FULL"/*.enc.json; do [ -e "$f" ] && grep -qF "\"MKPW-$1\"" <<<"$(sops decrypt "$f" 2>/dev/null)" && return 0; done; return 1; }
kept_or_saved() { grep -qsF "MKPW-$2" "$1" || saved "$2"; }   # CSV, password
# readable passwords anywhere else than in a .csv that was not imported
no_leftover() { [ -z "$(grep -rlF MKPW- ~ /tmp "$XDG_RUNTIME_DIR" "$FULL" 2>/dev/null | grep -viE '\.csv$')" ]; }
watch_start() { secrets-drop watch "$1" > "$T/watch.log" 2>&1 & W=$!; sleep 1; }
watch_stop() { kill $W; wait $W 2>/dev/null; }
until_gone() { for _ in $(seq 60); do [ -e "$1" ] || return 0; sleep 0.5; done; return 1; }
noted() { for _ in $(seq 40); do grep -qF "$1" ~/notes 2>/dev/null && return 0; sleep 0.3; done; return 1; }

cd "$T" || exit 1
ok setup secrets-drop setup ~/private-config

# --- empty and cut-off files
: > empty.csv;  ok empty-refused no imp empty.csv -o $R/empty.enc.json; ok empty-kept [ -e empty.csv ]
h > header.csv; ok header-only-refused no imp header.csv -o $R/header.enc.json; ok header-only-kept [ -e header.csv ]
{ h; echo '"https://a.test",u,"MKPW-cut'; } > quote.csv; ok cut-in-quotes-refused no imp quote.csv -o $R/quote.enc.json; ok cut-in-quotes-kept kept_or_saved quote.csv cut

# --- a file that is still being written, imported by hand: the rest must not be lost
( exec 3> slow.csv; row slow-first >&3; sleep 4; echo 'https://b.test,u,MKPW-slow-second' >&3 ) & sleep 1
imp slow.csv -o $R/slow.enc.json >/dev/null 2>&1; wait $!
ok still-written-nothing-lost kept_or_saved slow.csv slow-second

# --- line breaks, commas and quotes in a password; 10,000 lines
python3 - <<'PY'
import csv
with open("breaks.csv", "w", newline="") as f:
    csv.writer(f).writerows([["url", "username", "password"], ["https://a.test", "u", 'MKPW-a\nb\r\nc,"d"']])
with open("big.csv", "w", newline="") as f:
    w = csv.writer(f); w.writerow(["url", "username", "password"])
    w.writerows([f"https://s{i}.test", f"u{i}", f"MKPW-big-{i:05d}"] for i in range(10000))
PY
cp big.csv big.keep.csv
ok breaks imp breaks.csv -o $R/breaks.enc.json
ok breaks-exact sh -c "sops decrypt $R/breaks.enc.json | python3 -c 'import json,sys; sys.exit(json.load(sys.stdin)[\"logins\"][0][\"password\"] != \"MKPW-a\\nb\\r\\nc,\\\"d\\\"\")'"
ok big imp big.csv -o $R/big.enc.json; ok big-csv-gone [ ! -e big.csv ]
ok big-all-rows sh -c "[ \$(sops decrypt $R/big.enc.json | grep -c '\"MKPW-big-') = 10000 ]"

# --- a link instead of a file
row linked > target.csv; ln -s "$T/target.csv" link.csv
imp link.csv -o $R/link.enc.json >/dev/null 2>&1
ok link-nothing-lost kept_or_saved target.csv linked
ok link-no-readable-target sh -c "[ -e link.csv ] || ! grep -qF MKPW-linked target.csv"
row outlink > outlink.csv; echo keep > victim; ln -s "$T/victim" $R/outlink.enc.json
ok out-is-link-refused no imp outlink.csv -o $R/outlink.enc.json; ok out-is-link-target-untouched [ "$(cat victim)" = keep ]; rm $R/outlink.enc.json

# --- Ctrl-C (and a closed terminal) in the middle of an import and of an unlock
for sig in INT HUP TERM; do for d in 0.1 0.7 1.5 3; do
  cp big.keep.csv $sig-$d.csv; timeout -s $sig $d secrets-import-firefox $sig-$d.csv -o $T/$sig-$d.enc.json --shred >/dev/null 2>&1
  if [ -e $sig-$d.csv ]; then ok "stop-$sig-$d-csv-whole" cmp $sig-$d.csv big.keep.csv
  else ok "stop-$sig-$d-encrypted" sh -c "[ \$(sops decrypt $T/$sig-$d.enc.json | grep -c '\"MKPW-big-') = 10000 ]"; fi
done; done
for d in 0.1 0.5 1; do
  timeout -s INT $d secrets-unlock $R/big.enc.json >/dev/null 2>&1; rc=$?
  [ $rc = 0 ] || ok "stop-unlock-$d-nothing-readable" no grep -rqF MKPW- "$XDG_RUNTIME_DIR/secrets"
  secrets-lock >/dev/null 2>&1
done

# --- a missing key and a wrong key
ok unlock secrets-unlock $R/breaks.enc.json; ok lock secrets-lock; ok lock-removes no grep -rqF MKPW- "$XDG_RUNTIME_DIR/secrets"
key=~/.config/sops/age/keys.txt; mv $key "$T/key.saved"
for k in missing wrong; do
  [ $k = wrong ] && age-keygen -o $key 2>/dev/null
  ok $k-key-unlock-fails no secrets-unlock $R/breaks.enc.json; ok $k-key-unlock-leaves-nothing no grep -rqF MKPW- "$XDG_RUNTIME_DIR"
  row $k-key > $k.csv; ok $k-key-import-fails no imp $k.csv -o $R/$k.enc.json; ok $k-key-csv-kept grep -qF MKPW-$k-key $k.csv
  ok $k-key-nothing-written [ ! -e $R/$k.enc.json ]
done
mv "$T/key.saved" $key

# --- a full disk: /mnt/full is far smaller than the 10,000 lines, encrypted or not
ok full-import-fails no imp big.keep.csv -o $FULL/big.enc.json; ok full-import-csv-kept [ -s big.keep.csv ]
ok full-import-no-half-file [ ! -e $FULL/big.enc.json ]
ok full-unlock-fails no env XDG_RUNTIME_DIR=$FULL secrets-unlock $R/big.enc.json; ok full-unlock-leaves-nothing no grep -rqF MKPW- $FULL
ok full-setup secrets-drop setup $FULL/repo
watch_start $FULL/repo; cp big.keep.csv $F/full.csv
ok full-drop-told noted 'full.csv'; ok full-drop-csv-kept cmp big.keep.csv $F/full.csv
ok full-drop-no-half-file [ ! -e $FULL/repo/full.enc.json ]
watch_stop; mv $F/full.csv "$T/full.csv"

# --- files at the same moment, through the drop folder
secrets-drop setup ~/private-config >/dev/null 2>&1; : > ~/notes
watch_start $R
mkdir batch; names=('a b' 'a(b' 'a)b' 'a-b')   # all four become a-b.enc.json
for n in "${names[@]}"; do row "[$n]" > "batch/$n.csv"; done
mv batch/*.csv $F/
for n in "${names[@]}"; do until_gone "$F/$n.csv"; done
sleep 1
for n in "${names[@]}"; do ok "same-moment-kept-[$n]" kept_or_saved "$F/$n.csv" "[$n]"; done
# an empty file, a link and a pipe in the drop folder neither stop the service nor cost a file
: > $F/nothing.csv; row in-drop > in-drop.csv; ln -s "$T/in-drop.csv" $F/drop-link.csv; mkfifo $F/pipe.csv
row after > $F/after.csv; ok odd-files-service-goes-on until_gone $F/after.csv; ok odd-files-after-saved saved after
ok odd-files-link-target-kept kept_or_saved in-drop.csv in-drop
watch_stop

# --- two imports by hand at the same moment into the same file: both say "not there yet"
lost=0
for i in $(seq 200); do
  row x$i > x.csv; row y$i > y.csv
  imp x.csv -o $R/race$i.enc.json >/dev/null 2>&1 & p=$!
  sleep 0.0$((i % 10))   # the gap between the two that loses a file is narrow
  imp y.csv -o $R/race$i.enc.json >/dev/null 2>&1; wait $p
  kept_or_saved x.csv x$i && kept_or_saved y.csv y$i || { lost=$i; break; }
done
ok two-imports-same-output-nothing-lost [ $lost = 0 ]

ok nothing-readable-left no_leftover
[ $bad = 0 ] && echo "ALL PASS"; exit $bad
