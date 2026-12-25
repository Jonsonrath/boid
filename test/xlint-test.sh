#!/bin/bash
# Unit test of test/xlint.sh: which templates it checks, in a made-up repository with a stand-in xlint.
# No network, no VM, no root.
# ci: yes
set -uo pipefail; S=$(dirname "$(readlink -f "$0")")/xlint.sh; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
mkdir -p "$T/bin" "$T/repo/pkgs/srcpkgs/a" "$T/repo/pkgs/srcpkgs/b" "$T/repo/pkgs/srcpkgs/gone"
printf '#!/bin/sh\necho "$@"\n! grep -q bad "$@"\n' >"$T/bin/xlint"; chmod +x "$T/bin/xlint"
cd "$T/repo" || exit 1
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
commit() { git add -A && git -c user.name=t -c user.email=t@invalid commit -qm c; }
git init -q; for p in a b gone; do echo good >pkgs/srcpkgs/$p/template; done; commit
base=$(git rev-parse HEAD)
run() { out=$(PATH="$T/bin:$PATH" bash "$S" "$@"); rc=$?; out=${out//$'\n'/; }; }

run "$base"; ok "$rc $out" "0 xlint: no changed templates" "nothing changed: nothing to check"
echo better >pkgs/srcpkgs/b/template; rm pkgs/srcpkgs/gone/template; commit
run "$base"; ok "$rc $out" "0 xlint: 1 templates; pkgs/srcpkgs/b/template" "only the changed template, not a removed one"
both="xlint: 2 templates; pkgs/srcpkgs/a/template pkgs/srcpkgs/b/template"
run; ok "$rc $out" "0 $both" "no base commit: all templates"
run 0000000000000000000000000000000000000000; ok "$rc $out" "0 $both" "an unknown base commit: all templates"
echo bad >pkgs/srcpkgs/b/template; commit
run "$base"; ok "$rc" 1 "a finding of xlint fails the run"
exit $fail
