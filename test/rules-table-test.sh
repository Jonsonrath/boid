#!/bin/bash
# Unit test of the rule table (installer/lib/rules.sh): a typing mistake in it would only show in the middle of an installation.
#   overlay folders  exist in config/storage/
#   services         come from config/ (etc/sv of the row's overlays or of config/system) or are named like a package of the row
#   packages         are listed in manifests/*.txt or built from pkgs/srcpkgs/. That they resolve in the Void repository is
#                    checked by manifests/check.sh in the builder.
# No root, no network, under 1 s.
# ci: yes
set -u; R=$(dirname "$(readlink -f "$0")")/..; fail=0
. "$R/installer/lib/rules.sh"

known_packages() {
  cat "$R"/manifests/*.txt | sed 's/[[:space:]]*#.*//; s/[[:space:]]*$//' | grep .
  find "$R/pkgs/srcpkgs" -mindepth 1 -maxdepth 1 -printf '%f\n'
}
KNOWN=$(known_packages)
BASE=$(sed 's/[[:space:]]*#.*//; s/[[:space:]]*$//' "$R/manifests/minimal.txt" | grep .)   # installed with every row

# table_problems: one line per name of RULE_TABLE that leads nowhere
table_problems() {
  local id o s p pkgs found
  for id in $(rule_ids); do
    for o in $(rule_overlays "$id"); do [ -d "$R/config/storage/$o" ] || echo "$id: overlay '$o' is not in config/storage/"; done
    pkgs=$(rule_field "$id" 5)
    for p in $pkgs; do grep -qxF -- "$p" <<<"$KNOWN" || echo "$id: package '$p' is in no manifest and no template"; done
    for s in $(rule_field "$id" 6); do
      found=0; [ -f "$R/config/system/etc/sv/$s/run" ] && found=1
      for o in $(rule_overlays "$id"); do [ -f "$R/config/storage/$o/etc/sv/$s/run" ] && found=1; done
      { tr ' ' '\n' <<<"$pkgs"; echo "$BASE"; } | grep -qxF -- "$s" && found=1
      [ $found = 1 ] || echo "$id: service '$s' comes with no package and is not in config/"
    done
  done
}

[ -n "$(rule_ids)" ] || { echo "FAIL the rule table is empty"; fail=1; }
o=$(table_problems)
if [ -z "$o" ]; then echo "PASS every overlay, service and package of the table exists ($(rule_ids | xargs))"; else echo "FAIL $o"; fail=1; fi

# the check itself: a wrong name in any of the three columns is found
good=("${RULE_TABLE[@]}")
# caught TEXT ROW
caught() {
  RULE_TABLE=("$2"); local o; o=$(table_problems); RULE_TABLE=("${good[@]}")
  if [ "$(grep -c . <<<"$o")" = 1 ] && [[ $o == *"$1"* ]]; then echo "PASS a wrong name is found: $1"; else echo "FAIL not found: $1 ($o)"; fail=1; fi
}
caught "overlay 'commn'"       "X|ext4|none|grub|cronie|cronie|commn"
caught "package 'croni'"       "X|ext4|none|grub|croni|space-guard|common"
caught "service 'cronei'"      "X|ext4|none|grub|cronie|cronei|common"
caught "service 'space-guard'" "X|ext4|none|grub|cronie|space-guard|fs-btrfs"   # its folder is in an overlay the row does not have
exit $fail
