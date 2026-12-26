#!/bin/bash
# builder/up.sh twice in a row (docs/builder.md does that): the second run must leave the running builder alone.
# ssh and qemu are stubs; no VM, no network.
# ci: yes
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/bin" "$T/vm" "$T/state/locks"; cp -r builder "$T/"; : > "$T/vm/builder.qcow2"
# qemu: write the pid file and note the start
cat > "$T/bin/qemu-system-x86_64" <<'S'
#!/bin/sh
echo start >> "$STARTS"
while [ $# -gt 0 ]; do [ "$1" = -pidfile ] && echo "$PPID" > "$2"; shift; done
S
printf '#!/bin/sh\n[ -z "${SSH_FAILS:-}" ]\n' > "$T/bin/ssh"; chmod +x "$T/bin/"*
export STARTS=$T/starts PATH=$T/bin:$PATH
fail=0
ok() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
starts() { wc -l < "$STARTS"; }

: > "$STARTS"
bash "$T/builder/up.sh" >/dev/null 2>&1
ok "a stopped builder is started" '[ "$(starts)" = 1 ]'
printf '%s\n' $$ > "$T/state/locks/builder-vm.lock"   # a live pid, as after a start
out=$(bash "$T/builder/up.sh" 2>&1); rc=$?
ok "a second up.sh succeeds" '[ $rc = 0 ]'
ok "and starts no second QEMU" '[ "$(starts)" = 1 ]'
printf '%s\n' 999999999 > "$T/state/locks/builder-vm.lock"   # left over after a reboot
bash "$T/builder/up.sh" >/dev/null 2>&1
ok "a stale lock does not stop the start" '[ "$(starts)" = 2 ]'
exit $fail
