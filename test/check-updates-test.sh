#!/bin/bash
# Unit test of builder/check-updates.sh: version comparison and table, against made-up templates and a stand-in git.
# No network, no VM, no root.
# ci: yes
set -uo pipefail; S=$(dirname "$(readlink -f "$0")")/../builder/check-updates.sh; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }

mkdir -p "$T/bin" "$T/tags"
cat >"$T/bin/git" <<'STUB'
#!/bin/bash
repo=${*: -1}; f=$TAGDIR/${repo##*/}
[ -f "$f" ] || exit 128
while read -r t; do printf '0\trefs/tags/%s\n' "$t"; done <"$f"
STUB
printf '#!/bin/sh\nexit 22\n' >"$T/bin/curl"
chmod +x "$T/bin/git" "$T/bin/curl"

# pkg <name> <version> <distfiles>: a template; $3 stays unexpanded, as in a real one
pkg() { mkdir -p "$T/src/$1"; printf 'pkgname=%s\nversion=%s\ndistfiles="%s"\n' "$1" "$2" "$3" >"$T/src/$1/template"; }
tags() { local n=$1; shift; printf '%s\n' "$@" >"$T/tags/$n"; }
run() { rm -rf "$T/src"; mkdir "$T/src"; "$@"; out=$(PATH="$T/bin:$PATH" TAGDIR=$T/tags SRCPKGS=$T/src "$S"); rc=$?; }
newest() { awk -F' *\\| *' -v p="$1" '$1 == p { print $3 }' <<<"$out"; }

gh='https://github.com/o'
# 1.10 is newer than 1.9; release candidates, betas, other platforms and another prefix are not versions of ours
tags a v1.9.0 v1.10.0 v1.11.0-rc1 v2.0.0-beta android/9.9 9.9.9
tags b 2.0 2.1-preview 2.1.0.rc2
current() { pkg b 2.0 "$gh/b/releases/download/\${version}/b.deb>b.deb"; }
newer() { current; pkg a 1.9.0 "$gh/a/archive/refs/tags/v\${version}.tar.gz"; }

run current; ok "$rc $(newest b)" "0 2.0" "only pre-releases above ours: exit 0"
run newer; ok "$rc $(newest a)" "1 1.10.0" "a newer version: exit 1, numeric order, same prefix"

hand() { current; pkg meta 1 ""; pkg c 1 "$gh/c/archive/0123456789abcdef0123456789abcdef01234567.tar.gz"; }
run hand; ok "$rc $(newest meta), $(newest c)" "0 check by hand, check by hand" "no usable source is listed, not skipped"

two() { pkg z 1 "$gh/a/archive/v1.10.0.tar.gz $gh/b/archive/refs/tags/1.0.tar.gz"; }
run two; ok "$rc $(newest z/a) $(newest z/b)" "1 1.10.0 2.0" "one row per source of a package"

gone() { pkg d 1.0 "$gh/missing/archive/refs/tags/1.0.tar.gz"; }
run gone; ok "$rc $(newest d)" "2 lookup failed" "a failed lookup is not reported as up to date"
exit $fail
