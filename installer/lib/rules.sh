# shellcheck shell=bash
# rules.sh - compatibility rule table. Filesystem, encryption and bootloader are INDEPENDENT axes; only rows listed
# here are ever offered. Adding a combination = one row here + the axis handlers (fs_*, enc_*, bl_*) it needs.
#   id | fs | enc | bootloader | extra packages (beyond the manifest) | extra services | overlays (config/storage/<name>)
RULE_TABLE=(
  "S-01|btrfs|luks2|limine|snapper cronie libnotify sbctl cryptsetup btrfs-progs limine terminus-font|cronie space-guard|common fs-btrfs boot-limine enc-luks2"
  "S-10|ext4|none|grub|cronie libnotify grub grub-x86_64-efi|cronie space-guard|common"
)
rule_ids()   { local r; for r in "${RULE_TABLE[@]}"; do echo "${r%%|*}"; done; }
rule_row()   { local r; for r in "${RULE_TABLE[@]}"; do [ "${r%%|*}" = "$1" ] && { echo "$r"; return 0; }; done; return 1; }
rule_field() { local row; row=$(rule_row "$1") || return 1; echo "$row" | cut -d'|' -f"$2"; }   # 2=fs 3=enc 4=bl 5=pkgs 6=services
rule_offered() { # ids this boot mode can install: without UEFI only the GRUB rows (ALLOW_BIOS=1: tests in the BIOS builder)
  local id; for id in $(rule_ids); do
    if efi_mode || [ "${ALLOW_BIOS:-0}" = 1 ] || [ "$(rule_field "$id" 4)" = grub ]; then echo "$id"; fi
  done
}
rule_decode() { # id -> sets FS ENC BOOTLOADER
  rule_row "$1" >/dev/null || return 1
  FS=$(rule_field "$1" 2); ENC=$(rule_field "$1" 3); BOOTLOADER=$(rule_field "$1" 4)
}
rule_encode() { # fs enc bl -> id (empty + rc 1 if not an offered combination)
  local r; for r in "${RULE_TABLE[@]}"; do IFS='|' read -r id f e b _ _ _ <<<"$r"; [ "$f|$e|$b" = "$1|$2|$3" ] && { echo "$id"; return 0; }; done; return 1
}
rule_overlays() { rule_field "$1" 7; }
# what each axis may still be, given the other two (UI derives its menus from this, never hardcodes)
rule_options() { # axis(fs|enc|bl) -> values compatible with the already chosen others (FS ENC BOOTLOADER, empty = free)
  local axis=$1 r id f e b out=""
  for r in "${RULE_TABLE[@]}"; do IFS='|' read -r id f e b _ _ _ <<<"$r"
    [ -n "${FS:-}" ] && [ "$axis" != fs ] && [ "$f" != "$FS" ] && continue
    [ -n "${ENC:-}" ] && [ "$axis" != enc ] && [ "$e" != "$ENC" ] && continue
    [ -n "${BOOTLOADER:-}" ] && [ "$axis" != bl ] && [ "$b" != "$BOOTLOADER" ] && continue
    case $axis in fs) out="$out $f";; enc) out="$out $e";; bl) out="$out $b";; esac
  done; printf '%s\n' $out | sort -u
}
rule_describe() { case $1 in
  S-01) echo "S-01  Btrfs on LUKS2 + Limine   (encrypted, snapshots + rollback, hibernation-ready)";;
  S-10) echo "S-10  ext4 + GRUB                (no encryption, separate root and home partitions)";; esac; }
