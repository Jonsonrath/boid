#!/bin/bash
# Unit test of the licence comparison (test/iso-licences.py) on made-up package data. No ISO, no container, no network.
# ci: yes
set -uo pipefail; D=$(dirname "$(readlink -f "$0")"); fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }

# make FOLDER LICENCE...   the live system gets packages p1, p2, ... with these licences ("-" = no licence), the repo one more
make() {
  python3 - "$@" <<'PY'
import os, plistlib, sys
root, licences = sys.argv[1], sys.argv[2:]
def put(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        plistlib.dump(data, f)
db = {"_XBPS_ALTERNATIVES_": {}}
for i, lic in enumerate(licences, 1):
    db[f"p{i}"] = {"pkgver": f"p{i}-1_1"} | ({} if lic == "-" else {"license": lic})
put(f"{root}/xbps/pkgdb-0.38.plist", db)
put(f"{root}/repo/fw/props.plist", {"pkgver": "fw-1_1", "license": "custom:vendor"})
put(f"{root}/repo/fw/files.plist", {"files": [{"file": "/usr/lib/firmware/a.bin"}], "links": [{"file": "/usr/lib/firmware/b.bin"}]})
os.makedirs(f"{root}/firmware")
for n in ("a.bin", "b.bin"):
    open(f"{root}/firmware/{n}", "w").close()
PY
}
printf '# comment\nMIT\nGPL-2.0-only\ncustom:vendor\n' >"$T/allowed"
run() { python3 "$D/iso-licences.py" "$T/$1" "$T/allowed" >"$T/out" 2>&1; echo $?; }
verdict() { awk -F'\t' -v p="$1" '$2 == p && NF == 4 { print $4 }' "$T/out"; }

make "$T/good" MIT 'MIT, GPL-2.0-only' 'Foo OR MIT' '(Foo OR MIT) AND GPL-2.0-only' 'GPL-2.0-only WITH x-exception'
ok "$(run good)" 0 "allowed licences, alone and combined, give exit 0"
ok "$(grep -c '^== Firmware packages: 1 ' "$T/out")" 1 "a package with firmware files is in the firmware group"

make "$T/bad" 'MIT, Foo' 'MIT AND Foo' '(Foo OR Bar) AND MIT' - 'MIT OR' MIT
ok "$(run bad)" 1 "something to look at gives exit 1"
for p in 1 2 3 5; do ok "$(verdict p$p-1_1)" NOT-IN-LIST "p$p is not allowed"; done
ok "$(verdict p4-1_1)" missing "a package without a licence is reported as missing"
ok "$(verdict p6-1_1)" ok "the allowed package next to them stays ok"

make "$T/loose" MIT; : >"$T/loose/firmware/nobody.bin"
ok "$(run loose) $(grep -c '^nobody.bin$' "$T/out")" "1 1" "a firmware file that belongs to no package is reported"
sed -i '/custom:vendor/d' "$T/allowed"
ok "$(run good) $(grep -c '^NOT-IN-LIST.firmware.repo.fw-1_1' "$T/out")" "1 1" "the repo's packages are checked too"
exit $fail
