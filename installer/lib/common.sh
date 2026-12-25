# shellcheck shell=bash
# common.sh - paths, logging, command runner, chroot helpers, secret store, cleanup. Sourced by main.sh.

INSTALLER_ROOT=${INSTALLER_ROOT:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}   # repo root or /opt/void-iso on the ISO
MNT=${INSTALLER_MNT:-/mnt}
STATE_DIR=${INSTALLER_STATE:-/run/void-installer}
LOG_DIR=${INSTALLER_LOGDIR:-/var/log/void-installer}
PLAN_FILE=$STATE_DIR/plan.env
TOTAL_STEPS=12; STEP_N=0
MNT_USED=0              # set when the installer mounts anything at $MNT (cleanup never unmounts a foreign /mnt)
LUKS_OPENED=0           # set before the installer opens its LUKS mapping (cleanup never closes a foreign one)
INSTALL_DONE=0           # set to 1 only after every check passed
LUKS_NAME=cryptroot
declare -A SECRET=()     # in-memory only; never exported, never written to the plan or the log

log() { [ -n "${LOG:-}" ] && printf '%s %s\n' "$(date +%H:%M:%S)" "$*" >>"$LOG"; return 0; }
log_init() {
  install -d -m 700 "$STATE_DIR"; install -d -m 755 "$LOG_DIR"
  LOG=$LOG_DIR/install-$(date +%Y%m%d-%H%M%S).log; : >"$LOG"; chmod 600 "$LOG"
  log "void-iso installer start, root=$INSTALLER_ROOT mnt=$MNT"
}
die() { ERR_MSG="$*"; log "FATAL: $*"; ui_error "$*"; exit 1; }
step() { STEP_N=$((STEP_N+1)); log "=== STEP $STEP_N/$TOTAL_STEPS: $*"; ui_step "$STEP_N" "$TOTAL_STEPS" "$*"; debug_fail "$STEP_N"; }
# debug_fail POINT : test aid for the clean-up (test/guest/cleanup-loop.sh), off by default. With INSTALLER_DEBUG=1 and
# INSTALLER_FAIL_AT=<step number | command given to run> the installer fails there, once per boot.
debug_fail() {
  [ "${INSTALLER_DEBUG:-0}" = 1 ] && [ "${INSTALLER_FAIL_AT:-}" = "$1" ] || return 0
  local mark=$STATE_DIR/debug-failed.${1//\//_}
  [ ! -e "$mark" ] || return 0
  : >"$mark"; die "simulated failure at '$1' (INSTALLER_FAIL_AT)"
}
# run CMD...: output goes to the log only; abort with a clear message on failure.
run() { log "+ $*"; debug_fail "$1"; local rc=0; "$@" >>"$LOG" 2>&1 || rc=$?; [ $rc -eq 0 ] || { log "rc=$rc: $*"; die "command failed (rc=$rc): $1 ${2:-} ... (log: $LOG)"; }; }
# run_quiet: same but returns the rc instead of aborting
run_try() { log "+ $*"; "$@" >>"$LOG" 2>&1; }
# crun CMD...: run inside the target root
crun() { run chroot "$MNT" "$@"; }
need_cmd() { command -v "$1" >/dev/null 2>&1 || die "required tool missing: $1"; }

# ---- the installer medium ------------------------------------------------------------------------------------
# The stick holds Boid's packages and, without the "(RAM)" entry, the live system itself. Once it is pulled out every program that is
# not in memory yet answers "Input/output error", so these use bash builtins only.
medium_dev() { local d m _; while read -r d m _; do [ "$m" != /run/initramfs/live ] || { printf '%s' "$d"; return 0; }; done < "${MOUNTS_FILE:-/proc/mounts}"; return 0; }
MEDIUM_DEV=$(medium_dev)   # empty outside the live system
medium_gone() { [ -n "$MEDIUM_DEV" ] && [ ! -b "$MEDIUM_DEV" ]; }
medium_message() { printf 'The Boid USB stick was pulled out (%s is gone).\nPlug it in again, restart the computer and start the installation again.' "$MEDIUM_DEV"; }
medium_check() { ! medium_gone || die "$(medium_message)"; }
# medium_reboot : restart after a finished installation. Without the stick the restart program itself may be unreadable: then say what
# to do instead of leaving a screen full of read errors.
medium_reboot() {
  reboot 2>/dev/null
  medium_gone || return 0
  local _; read -r -t 30 _ </dev/tty   # a restart that works ends the machine here
  { echo 1 > /proc/sys/kernel/printk; } 2>/dev/null
  printf '\e[H\e[2J%s\n%s\n' 'The installation is complete. The Boid USB stick is out, so this live system cannot restart the computer:' \
    'hold the power button until it turns off, then start it again.' >&2
  read -r _ </dev/tty
}

# ---- secrets: values live only in this shell's memory --------------------------------------------------------
# secret_load FILE|-fdN : lines KEY=value (KEY in the whitelist); a FILE is shredded right after reading.
SECRET_KEYS="LUKS_PASSPHRASE USER_PASSWORD ROOT_PASSWORD"
secret_load() {
  local src=$1 line k v
  { set +x; } 2>/dev/null
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}   # a file written on Windows: the CR would become part of the password
    [ -z "$line" ] && continue
    k=${line%%=*}; v=${line#*=}
    case " $SECRET_KEYS " in *" $k "*) SECRET[$k]=$v;; *)
      # name the key only if it looks like one: a line without '=' can be the password itself
      [ "$k" != "$line" ] && [[ $k =~ ^[A-Z_]+$ ]] || k=
      die "secrets: unknown key${k:+ '$k'} (only: $SECRET_KEYS)";; esac
  done < "$src"
  line=; v=
}
secret_file_shred() { [ -f "$1" ] && { shred -u -n 1 "$1" 2>/dev/null || rm -f "$1"; }; return 0; }
secret_has() { [ -n "${SECRET[$1]:-}" ]; }
secret_put() { printf '%s' "${SECRET[$1]:-}"; }          # builtin printf: not visible in any argv
secret_wipe() { local k; for k in "${!SECRET[@]}"; do SECRET[$k]=; done; SECRET=(); }
# after the run: make sure no secret value leaked into the log (reports, never prints the value)
secret_log_check() {
  local k; for k in "${!SECRET[@]}"; do
    [ -n "${SECRET[$k]}" ] && grep -qF -- "${SECRET[$k]}" "$LOG" 2>/dev/null && { ui_warn "secret $k appears in the log (short value?)"; log "WARNING: secret $k matches log text"; }
  done; return 0
}

# ---- chroot support ------------------------------------------------------------------------------------------
chroot_up() {
  mountpoint -q "$MNT/proc" || { install -d "$MNT"/{proc,sys,dev,run}
    run mount -t proc proc "$MNT/proc"; run mount --rbind /sys "$MNT/sys"; run mount --make-rslave "$MNT/sys"
    run mount --rbind /dev "$MNT/dev"; run mount --make-rslave "$MNT/dev"
    run mount -t tmpfs -o mode=0755 tmpfs "$MNT/run"; }
  [ -f /etc/resolv.conf ] && install -D -m 644 /etc/resolv.conf "$MNT/etc/resolv.conf" 2>/dev/null || true
}
chroot_down() {
  local m; for m in run dev sys proc; do mountpoint -q "$MNT/$m" && umount -R -l "$MNT/$m" 2>/dev/null; done; return 0
}

# ---- failure handling ---------------------------------------------------------------------------------------
# job_run_bg CMD... : start in its own process group (JOB = pid = group id), so that cleanup can stop ALL of it. Without this a job
# started with & ignores Ctrl-C and xbps kept writing to the target after the installer was gone.
JOB=
job_start() { set -m; "$@" >>"$LOG" 2>&1 </dev/null & JOB=$!; set +m; }
job_kill() {
  [ -n "$JOB" ] || return 0
  kill -TERM -- "-$JOB" 2>/dev/null; local n=0
  while kill -0 -- "-$JOB" 2>/dev/null; do n=$((n+1)); [ $n = 20 ] && kill -KILL -- "-$JOB" 2>/dev/null; [ $n -gt 40 ] && break; sleep 0.25; done
  wait "$JOB" 2>/dev/null; JOB=; return 0
}
# unwind : swap, mounts, LUKS in reverse order. 0 = really everything is released (cleanup and the next run rely on that answer).
unwind() {
  local t n
  chroot_down
  for t in $(findmnt -rno TARGET | grep "^$STATE_DIR/top\."); do umount "$t" 2>/dev/null; done
  swapoff "$MNT/swap/swapfile" 2>/dev/null
  for n in $(seq 10); do
    mountpoint -q "$MNT" && umount -R "$MNT" 2>/dev/null
    [ -e "/dev/mapper/$LUKS_NAME" ] && cryptsetup close "$LUKS_NAME" 2>/dev/null
    mountpoint -q "$MNT" || [ -e "/dev/mapper/$LUKS_NAME" ] || { rm -f "$ACTIVE"; return 0; }
    sleep 0.5
  done
  return 1
}
ACTIVE=$STATE_DIR/active   # exists while this boot's installer holds mounts or the LUKS mapping
# one installation at a time; the lock ends with the process that holds it
lock_take() { exec 9>"$STATE_DIR/lock"; flock -n 9; }
lock_drop() { exec 9>&-; }
# luks_release : the mapping alone, when nothing was mounted yet. 0 = closed.
luks_release() {
  local n
  for n in $(seq 10); do
    [ -e "/dev/mapper/$LUKS_NAME" ] && cryptsetup close "$LUKS_NAME" 2>/dev/null
    [ -e "/dev/mapper/$LUKS_NAME" ] || { rm -f "$ACTIVE"; return 0; }
    sleep 0.5
  done
  return 1
}
# preflight_leftovers : an earlier run of THIS boot was killed (kill -9) and could not clean up
preflight_leftovers() {
  [ -e "$ACTIVE" ] || return 0
  log "leftovers of an earlier run found; releasing them"
  unwind || die "an earlier installation attempt still holds the disk. Reboot the installer medium and start again"
}

# Never leaves a half-written bootloader marked as good: the "install-complete" marker is written last, and an unfinished install gets
# its ESP boot entries removed.
cleanup() {
  local rc=$? left=; set +e; trap - EXIT ERR; trap '' INT TERM HUP   # impatient Ctrl-C must not stop the clean-up
  job_kill
  if [ "$INSTALL_DONE" != 1 ] && medium_gone; then   # whatever failed, this is why
    ERR_MSG=$(medium_message)
    UI_GUM=0   # gum may not be readable any more
    { echo 1 > /proc/sys/kernel/printk; } 2>/dev/null   # the kernel's read errors would push the message off the screen
    [ "${UI_FULL:-0}" != 1 ] || printf '\e[H\e[2J' >&2
  fi
  if [ "$INSTALL_DONE" != 1 ]; then
    [ "$rc" != 0 ] || rc=1
    [ -n "${ERR_MSG:-}" ] || ERR_MSG="unexpected failure (rc=$rc)"
    log "INSTALL FAILED: $ERR_MSG"
    if [ "${BOOT_TOUCHED:-0}" = 1 ] && mountpoint -q "$MNT/boot/efi"; then
      log "removing partially written boot files from the ESP"
      rm -rf "$MNT/boot/efi/EFI/void" "$MNT/boot/efi/EFI/Void" "$MNT/boot/efi/EFI/Boid" "$MNT/boot/efi/void" "$MNT/boot/efi/limine.conf" 2>/dev/null
      [ "$MANUAL_ESP_FORMAT" = no ] || rm -rf "$MNT/boot/efi/EFI/BOOT"   # a reused ESP can hold another system's loader there
    fi
  fi
  secret_wipe
  if [ "$MNT_USED" = 1 ]; then ui_info "Cleaning up..."; unwind || left=1
  elif [ "$LUKS_OPENED" = 1 ]; then ui_info "Cleaning up..."; luks_release || left=1; fi
  ui_tty_restore
  if [ "$INSTALL_DONE" != 1 ]; then
    if [ "${DESTRUCTIVE_STARTED:-0}" = 1 ]; then
      ui_error_box "INSTALLATION FAILED" "$ERR_MSG" "The target disk was changed and is NOT bootable (no bootloader is claimed). $( [ -z "$left" ] && echo 'Everything was unmounted and the encrypted volume closed. Re-run the installer.' || echo 'Something still uses the target disk: REBOOT before you try again.')
Log: $LOG"
    else ui_error_box "INSTALLER STOPPED" "$ERR_MSG" "The installer did not change any disk.
Log: $LOG"; fi
    exit "$rc"
  fi
}
on_err() { local rc=$? line=$1; [ "$rc" != 130 ] || on_stop; [ -n "${ERR_MSG:-}" ] || ERR_MSG="command failed (rc=$rc) at ${BASH_SOURCE[1]##*/}:$line: $BASH_COMMAND"; log "ERR: $ERR_MSG"; exit "$rc"; }
on_stop() { ERR_MSG="stopped by you"; exit 130; }
