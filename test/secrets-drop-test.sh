#!/bin/bash
# secrets-drop with made-up data in a throwaway Void container: test/secrets-drop-test.sh   (host side; needs podman)
# No value of the test files is printed; `runkit new` is replaced by a stand-in that writes the same kind of service.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")")
if [ "${1:-}" != guest ]; then
  img=boid-secrets-test; podman image exists $img || printf 'FROM ghcr.io/void-linux/void-glibc-full\nRUN xbps-install -Syu xbps && xbps-install -y bash python3 git sops age runit && useradd -m -u 1000 tester\n' | podman build -q -t $img - || exit 1
  exec podman run --rm --memory=1g --cpus=2 --tmpfs /run/user/1000:mode=1777 -v "$D/..:/src:ro,z" $img bash /src/test/secrets-drop-test.sh guest
fi
if [ "$(id -u)" = 0 ]; then
  mkdir -p /opt/s; cp /src/secrets/bin/* /src/test/secrets-test.sh /opt/s/; chown tester /run/user/1000
  printf '#!/bin/sh\n[ "$1" = new ] || exit 1; n=$2; shift 2; mkdir -p "$HOME/.config/service/$n"; { echo "#!/bin/sh"; echo "exec 2>&1"; echo "exec $*"; } > "$HOME/.config/service/$n/run"; chmod +x "$HOME/.config/service/$n/run"\n' > /usr/local/bin/runkit
  printf '#!/bin/sh\necho "$*" >> $HOME/notes\n' > /usr/local/bin/notify-send; chmod +x /usr/local/bin/*
  exec su tester -c 'PATH=/opt/s:$PATH XDG_RUNTIME_DIR=/run/user/1000 bash /src/test/secrets-drop-test.sh guest'
fi
R=~/private-config; F=$R/drop; T=$(mktemp -d); bad=0; export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.invalid GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.invalid
ok() { local n=$1; shift; if "$@" >/dev/null 2>&1; then echo "PASS $n"; else echo "FAIL $n"; bad=1; fi; }
gone() { for _ in $(seq 40); do [ -e "$1" ] || return 0; sleep 0.3; done; return 1; }          # imported
noted() { for _ in $(seq 40); do grep -q "$1" ~/notes 2>/dev/null && return 0; sleep 0.3; done; return 1; }
dec() { sops decrypt --input-type json --output-type json "$1"; }
bash /opt/s/secrets-test.sh gen "$T/a.csv"; bash /opt/s/secrets-test.sh gen "$T/b.csv"
same() { dec "$2" | python3 -c 'import csv,json,sys; w=list(csv.DictReader(open(sys.argv[1],newline="",encoding="utf-8"))); d=json.load(sys.stdin); sys.exit(d["logins"]!=w or len(w)!=50)' "$1"; }

age-keygen -o $T/recovery.key 2>/dev/null; cd /   # not in the repo: the service does not run there either
ok setup secrets-drop setup ~/private-config "$(age-keygen -y $T/recovery.key)"; ok setup-again secrets-drop setup
ok one-bookmark [ "$(cat ~/.config/gtk-3.0/bookmarks)" = "file:///run/user/1000/secrets-drop Secrets drop" ]; ok drop-is-in-memory [ "$(stat -f -c %T "$F/")" = tmpfs ]; ok drop-mode [ "$(stat -L -c %a "$F")" = 700 ]
ok ignored git -C $R check-ignore -q drop; cp $T/a.csv $R/old.csv
~/.config/service/secrets-drop/run > $T/log 2>&1 & W=$!; sleep 1
cp $T/a.csv $F/logins.csv; ok drop gone $F/logins.csv; ok drop-content same $T/a.csv $R/logins.enc.json; ok recovery-key-reads env HOME=$T XDG_CONFIG_HOME=$T SOPS_AGE_KEY_FILE=$T/recovery.key sops decrypt $R/logins.enc.json; ok notified noted 'Encrypted logins.csv is now logins.enc.json (imported 50 logins)'
cp $T/b.csv $F/logins.csv; ok second-drop gone $F/logins.csv; ok unsaved-old-is-kept same $T/a.csv $R/logins.enc.json; ok unsaved-new-has-date same $T/b.csv $R/logins-2*.enc.json
rm $R/logins-2*; git -C $R add -A; git -C $R commit -qm x
cp $T/b.csv $F/logins.csv; ok drop-after-commit gone $F/logins.csv; ok replaced-when-in-git same $T/b.csv $R/logins.enc.json; ok only-one [ "$(ls $R/logins*.enc.json | wc -l)" = 1 ]
printf 'TOPSECRET-first-row,hunter2\nx,y\r\n' > $T/n.csv; cp $T/n.csv "$F/my list.csv"; ok other-csv gone "$F/my list.csv"
ok other-csv-content sh -c "sops decrypt --extract '[\"csv\"]' $R/my-list.enc.json | cmp - $T/n.csv"; ok first-row-not-readable sh -c "! grep -q TOPSECRET $R/my-list.enc.json"
# a slow copy that pauses longer than two looks, in the middle of the file
( exec 3> "$F/slow.csv"; head -c 3000 $T/a.csv >&3; sleep 7; tail -c +3001 $T/a.csv >&3 ) & sleep 6; ok slow-not-taken-early [ ! -e $R/slow.enc.json ]
wait $!; ok slow gone $F/slow.csv; ok slow-content same $T/a.csv $R/slow.enc.json
cp $T/a.csv $F/one.csv; cp $T/b.csv $F/two.csv; ok two gone $F/two.csv; gone $F/one.csv; ok two-a same $T/a.csv $R/one.enc.json; ok two-b same $T/b.csv $R/two.enc.json
cp $T/a.csv $R/beside.csv; ok beside-the-folder gone $R/beside.csv; ok beside-content same $T/a.csv $R/beside.enc.json; ok old-csv-untouched cmp $T/a.csv $R/old.csv; rm $R/old.csv
echo hi > $F/photo.txt; ok not-csv noted 'photo.txt is not a CSV'; ok not-csv-kept [ -e $F/photo.txt ]
printf 'url,username,password\na,b,c,d\n' > $F/broken.csv; ok broken noted 'broken.csv: malformed CSV'; ok broken-kept [ -e $F/broken.csv ]; ok broken-nothing-written [ ! -e $R/broken.enc.json ]
mv $R/.sops.yaml $T/; cp $T/a.csv $F/norule.csv; ok no-rule noted 'norule.csv: '; ok no-rule-kept cmp $T/a.csv $F/norule.csv; mv $T/.sops.yaml $R/
sleep 5; ok no-retry-loop [ "$(grep -c norule.csv ~/notes)" = 1 ]
echo "INFO $(grep norule ~/notes)"
kill $W; wait $W 2>/dev/null; ok stops-clean sh -c '! pgrep -f "[s]ecrets-drop watch"'
git -C $R add -A; git -C $R commit -qm y; ok audit secrets-audit $R; ok drop-not-in-git sh -c "! git -C $R ls-files | grep -E 'drop|csv\$'"
python3 -c 'import csv,sys; print(*{x for p in sys.argv[1:] for r in list(csv.reader(open(p,newline="",encoding="utf-8")))[1:] for x in r if len(x)>=12 and "\n" not in x},sep="\n")' $T/a.csv $T/b.csv > $T/values
ok no-value-in-log-notes-repo sh -c "! grep -rqF -f $T/values $T/log ~/notes $R/*.json $R/.git ~/.config/service"
rm -rf $R/drop; mkdir $R/drop; ok real-folder-refused sh -c "! secrets-drop setup"
[ $bad = 0 ] && echo "ALL PASS" || { echo "--- messages"; cat ~/notes; }; exit $bad
