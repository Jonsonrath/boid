#!/bin/bash
# Unit test of the unattended install's input: installer/lib/plan.sh answers_load and installer/lib/common.sh secret_load with broken
# and hostile files. Nothing from a file may run. No root, no disk, about 1 s.
# shellcheck disable=SC2016  # the hostile values must reach the files unexpanded
# ci: yes
set -u; D=$(dirname "$(readlink -f "$0")")/../installer; fail=0; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
INSTALLER_STATE=$T; for m in common ui rules plan validation; do . "$D/lib/$m.sh"; done; LOG=$T/log; : >"$LOG"; UI_TTY=0
efi_mode() { :; }
ui_error() { echo "$*"; }
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
# load LINES KEY...: the values of the keys after loading, or the refusal
load() { printf '%b' "$1" >"$T/a"; shift; ( plan_defaults; answers_load "$T/a"; for k; do printf '[%s]' "${!k}"; done ) 2>&1; }
# refused LINES TEXT NAME
refused() { local o; if o=$(load "$1"); then echo "FAIL accepted: $3"; fail=1; else case $o in *"$2"*) echo "PASS refused: $3";; *) echo "FAIL $3: '$o' does not say '$2'"; fail=1;; esac; fi; }

refused 'DISKS=/dev/x\n' "unknown key 'DISKS'" "unknown key"
refused 'disk=/dev/x\n' "unknown key 'disk'" "key in small letters"
refused 'PROFILE CONFIG=x\n' "unknown key 'PROFILE CONFIG'" "two key names with a space between"
refused '=x\n' "unknown key ''" "empty key"
refused 'DISK /dev/x\n' "expected DISK=value" "known key without '='"
o=$(load 'hunter2secret\n'); case $o in *hunter2*) echo "FAIL a line without '=' is repeated: $o"; fail=1;; *"expected KEY=value"*) echo "PASS a line without '=' is not repeated";; *) echo "FAIL line without '=': $o"; fail=1;; esac
for k in USER_PASSWORD ROOT_PASSWORD LUKS_PASSPHRASE; do
  o=$(load "$k=hunter2secret\n"); r=$?
  case "$r $o" in *hunter2*) echo "FAIL $k: the secret is repeated"; fail=1;; "1 "*"unknown key '$k'"*--secrets*) echo "PASS secret $k is refused";; *) echo "FAIL $k: $r $o"; fail=1;; esac
done
refused 'CONFIG=S-99\n' "CONFIG='S-99'" "configuration that is not offered"

ok "$(load 'DISK=/dev/a\nDISK=/dev/b\n' DISK)" "[/dev/b]" "key given twice: the last one wins"
ok "$(load 'DISK=/dev/a\r\nUSERNAME=anna\r\n\r\n# note\r\nFULLNAME="A B"\r\n' DISK USERNAME FULLNAME)" "[/dev/a][anna][A B]" "Windows line endings"
ok "$(load 'USERNAME=anna' USERNAME)" "[anna]" "last line without a newline"
ok "$(load 'FULLNAME=Anna  Maria Smith   \n' FULLNAME)" "[Anna  Maria Smith]" "spaces inside a value stay, at the end they go"
ok "$(load "FULLNAME=\"  Anna  \"\n" FULLNAME)" "[  Anna  ]" "double quotes keep the spaces"
ok "$(load "FULLNAME='Anna # O'\n" FULLNAME)" "[Anna # O]" "single quotes keep a '#'"
ok "$(load 'FULLNAME="Anna # B"   # the name\n' FULLNAME)" "[Anna # B]" "comment behind a quoted value"
ok "$(load 'FULLNAME=Anna "AJ" O'\''Brien\n' FULLNAME)" "[Anna \"AJ\" O'Brien]" "quotes inside a value"
ok "$(load 'FULLNAME=a#b=c\n' FULLNAME)" "[a#b=c]" "'#' without a space and a second '=' belong to the value"
ok "$(load 'PROFILE=minimal   # minimal | full\nSERIAL_GETTY=      # e.g. ttyS0\n' PROFILE SERIAL_GETTY)" "[minimal][]" "comment behind a value"
ok "$( ( plan_defaults; answers_load "$D/answers.example"; echo "$PROFILE $CONFIG $DISK $CONFIRM_WIPE $ESP_SIZE_GIB $SWAP_SIZE_GIB [$EXTRA_CMDLINE]" ) 2>&1)" \
  "full S-01 /dev/vdb /dev/vdb 4 auto []" "installer/answers.example loads as written"

# nothing is executed
x=$T/pwned
for v in '$(touch X)' '`touch X`' '"$(touch X)"' '; touch X' 'a[$(touch X)]'; do
  v=${v//X/$x}
  ok "$(load "FULLNAME=$v\n" FULLNAME)" "[$(v=${v#\"}; echo "${v%\"}")]" "kept as text: ${v//$x/X}"
done
for k in ESP_SIZE_GIB ROOT_SIZE_GIB HOME_SIZE_GIB POOL_SIZE_GIB SWAP_SIZE_GIB; do
  for v in abc "a[\$(touch $x)]" 08 -1 ''; do refused "$k=$v\n" "$k must be" "$k='${v//$x/X}'"; done
done
ok "$(load 'ESP_SIZE_GIB=2\nSWAP_SIZE_GIB=0\n' ESP_SIZE_GIB SWAP_SIZE_GIB)" "[2][0]" "whole numbers are accepted"
o=$( plan_defaults; PROFILE="a[\$(touch $x)]"; validate_plan; printf '%s\n' "${VAL_ERRORS[@]}" )
case $o in *"profile must be"*) echo "PASS hostile PROFILE is reported";; *) echo "FAIL PROFILE: $o"; fail=1;; esac
[ ! -e "$x" ] && echo "PASS nothing from a file was executed" || { echo "FAIL a value was executed"; fail=1; }

# a missing required key is named
o=$( printf 'PROFILE=minimal\n' >"$T/a"; plan_defaults; UNATTENDED=1; answers_load "$T/a"; validate_plan; printf '%s\n' "${VAL_ERRORS[@]}" )
o+=$'\n'$( printf 'DISK=/dev/x\n' >"$T/a"; plan_defaults; UNATTENDED=1; answers_load "$T/a"; validate_plan; printf '%s\n' "${VAL_ERRORS[@]}" )
for k in DISK USERNAME CONFIRM_WIPE; do grep -qw "$k" <<<"$o" && echo "PASS missing $k is named" || { echo "FAIL missing $k not named: $o"; fail=1; }; done

# the secrets file
sec() { printf '%b' "$1" >"$T/s"; ( SECRET=(); secret_load "$T/s"; for k in $SECRET_KEYS; do printf '[%s]' "${SECRET[$k]:-}"; done ) 2>&1; }
ok "$(sec 'LUKS_PASSPHRASE=long pass #1\r\nUSER_PASSWORD=$(touch X) `id` "q"\r\n\r\n')" '[long pass #1][$(touch X) `id` "q"][]' "secrets are taken as written, without the Windows CR"
o=$(sec 'PASSWORD=hunter2secret\n'); case $o in *hunter2*) echo "FAIL secret repeated: $o"; fail=1;; *"unknown key 'PASSWORD'"*) echo "PASS unknown secret key is named";; *) echo "FAIL secrets key: $o"; fail=1;; esac
o=$(sec 'hunter2secret\n'); case $o in *hunter2*) echo "FAIL a bare password is repeated: $o"; fail=1;; *"unknown key"*) echo "PASS a bare password is not repeated";; *) echo "FAIL bare password: $o"; fail=1;; esac
exit $fail
