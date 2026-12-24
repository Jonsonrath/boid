#!/bin/bash
# Unit test of builder/check-sources.sh with made-up templates and stand-in curl and git. No network, no VM, no root.
# ci: yes
set -uo pipefail; S=$(dirname "$(readlink -f "$0")")/../builder/check-sources.sh; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }

mkdir -p "$T/bin" "$T/src/a"
cat >"$T/bin/curl" <<'STUB'
#!/bin/bash
url=${*: -1}; code=200
case $url in *gone*) code=404 ;; *nohead*) code=206; [[ " $* " == *' -I '* ]] && code=405 ;; esac
printf %s "$code"
STUB
cat >"$T/bin/git" <<'STUB'
#!/bin/bash
[[ " $* " != *' fetch '* || ${*: -1} != dead* ]]
STUB
chmod +x "$T/bin/curl" "$T/bin/git"

# run <distfiles> <base iso> <commit>: the template keeps its variables unexpanded, as a real one does
run() {
	printf 'pkgname=a\nversion=1.0\n_x=2\ndistfiles="%s"\n' "$1" >"$T/src/a/template"
	printf 'BASE_ISO_URL=%s\nVOID_PACKAGES_URL=https://h/p\nVOID_PACKAGES_REF=%s\nVOID_MKLIVE_URL=https://h/m\nVOID_MKLIVE_REF=abc\n' "$2" "$3" >"$T/pins"
	out=$(PATH="$T/bin:$PATH" SRCPKGS=$T/src PINS=$T/pins "$S"); rc=$?
}
state() { awk -F' *\\| *' -v a="$1" '$3 == a { print $1 }' <<<"$out"; }
# shellcheck disable=SC2016 # the template expands these, not this test
two='https://h/v${version}.tar.gz>a.tar.gz
 https://h/nohead-${_x}'

run "$two" https://h/iso abc
ok "$rc $(state https://h/v1.0.tar.gz) $(state https://h/nohead-2) $(state https://h/iso)" "0 ok ok ok" \
	"variables are expanded, the >name is cut, a server refusing HEAD is asked again"
run https://h/gone https://h/iso abc; ok "$rc $(state https://h/gone)" "1 404" "a missing source: exit 1"
run https://h/a https://h/gone.iso abc; ok "$rc $(state https://h/gone.iso)" "1 404" "a missing base ISO: exit 1"
run https://h/a https://h/iso deadbeef; ok "$rc $(state 'https://h/p @ deadbeef')" "1 MISSING" "a missing pinned commit: exit 1"
exit $fail
