#!/bin/bash
# Unit test of pin() in builder/guest-provision.sh: a new pin changes the checkout and leaves everything that was built. No VM, no network.
set -uo pipefail; REPO=$(dirname "$(readlink -f "$0")")/..; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
ok() { if [ "$1" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3 (got '$1' want '$2')"; fail=1; fi; }
eval "$(sed -n '/^pin() {/,/^}/p' "$REPO/builder/guest-provision.sh")"
export GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@localhost GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@localhost
U=$T/upstream; D=$T/checkout; git init -q "$U"; git -C "$U" config uploadpack.allowAnySHA1InWant true
commit() { git -C "$U" add -A; git -C "$U" commit -qm x; git -C "$U" rev-parse HEAD; }
mkdir -p "$U"/srcpkgs/{foo,gone}; echo 1 >"$U/srcpkgs/foo/template"; echo 1 >"$U/srcpkgs/gone/template"; echo hostdir >"$U/.gitignore"; A=$(commit)
rm -r "$U/srcpkgs/gone"; echo 2 >"$U/srcpkgs/foo/template"; mkdir "$U/srcpkgs/new"; echo 2 >"$U/srcpkgs/new/template"; B=$(commit)
at() { git -C "$D" rev-parse HEAD; }

(set -e; pin "$D" "file://$U" "$A") >/dev/null; ok "$? $(at)" "0 $A" "first run on an empty machine"
mkdir -p "$D/hostdir/binpkgs" "$D/masterdir" "$D/etc" "$D"/srcpkgs/{new,ours}
echo pkg >"$D/hostdir/binpkgs/a.xbps"; echo m >"$D/masterdir/x"; echo c >"$D/etc/conf"
echo ours | tee "$D/srcpkgs/foo/template" "$D/srcpkgs/new/template" "$D/srcpkgs/ours/template" >/dev/null   # as builder/sync-overlay.sh does
(set -e; pin "$D" "file://$U" 1234567890123456789012345678901234567890) >/dev/null 2>&1; ok "$([ $? != 0 ] && echo failed) $(at) $(cat "$D/srcpkgs/foo/template")" "failed $A ours" "a commit that cannot be fetched changes nothing"
(set -e; pin "$D" "file://$U" "$B") >/dev/null; ok "$? $(at)" "0 $B" "a new pin, although our templates are in the way"
ok "$(cat "$D/hostdir/binpkgs/a.xbps" "$D/masterdir/x" "$D/etc/conf" | xargs)" "pkg m c" "hostdir, masterdir and etc/conf stay"
ok "$(cd "$D/srcpkgs" && echo *) $(cat "$D/srcpkgs/foo/template" "$D/srcpkgs/new/template" | xargs)" "foo new 2 2" "the templates are those of the new commit"
ok "$(pin "$D" "file://$U" "$B")" "$D already at $B" "the same pin again does nothing"
exit $fail
