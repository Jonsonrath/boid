#!/bin/bash
# Guest side of test/nix-test.sh, run as root on an installed S-01 Full system.
#   nix.sh use|rollback|after-rollback|update
# Output: "CHECK|name|PASS or FAIL|detail"; "INFO|" lines and what the tools printed.
set -uo pipefail
U=${DESKTOP_USER:?}; U2=second; KEEP=/var/lib/nix-test   # on @, made before the snapshot, so it survives the rollback
res() { echo "CHECK|$1|$2|$(tr '\n' ' ' <<<"${3:-}" | cut -c1-250)"; }
as() { local u=$1; shift; runuser -l "$u" -c "$*" 2>&1; }   # a login shell, as after a login: /etc/profile sets up nix
size() { du -sxm /nix/store | cut -f1; }
# one unrooted package; prints its store path
loose() { as "$U" "nix build --no-link --print-out-paths nixpkgs#$1" | grep '^/nix/store/' | tail -n 1; }
daemon() { for _ in $(seq 30); do as "$U" 'nix store info' >/dev/null && return 0; sleep 2; done; return 1; }

case $1 in
use)
  daemon && res daemon PASS || res daemon FAIL "$(sv status nix-daemon 2>&1)"
  id "$U2" >/dev/null 2>&1 || useradd -m -s /bin/bash "$U2"
  mkdir -p "$KEEP"; n=$(snapper --no-dbus -c root create --print-number -d nix-test -u important=yes); echo "$n" > "$KEEP/snapshot"

  o=$(as "$U2" 'nix profile install nixpkgs#hello && command -v hello && hello'); echo "$o" | tail -n 4
  findmnt -no TARGET,OPTIONS -T /var/nix/db 2>&1; ls -d /var/nix/db /nix/var/nix/db 2>&1
  o=$(as "$U2" 'command -v hello && hello'); [[ $o == *Hello,\ world!* ]] && res second-user PASS "$o" || res second-user FAIL "$o"

  # two dev shells of the first user: one loaded by direnv (as the README of the dev shells says), one entered by hand
  for p in proj:hello proj-hand:cowsay; do
    d=/home/$U/${p%:*}; mkdir -p "$d"
    cat > "$d/flake.nix" <<FLAKE
{ inputs.nixpkgs.url = "flake:nixpkgs";
  outputs = { self, nixpkgs }: let pkgs = nixpkgs.legacyPackages.x86_64-linux; in {
    devShells.x86_64-linux.default = pkgs.mkShell { packages = [ pkgs.${p#*:} ]; }; }; }
FLAKE
    echo 'use flake' > "$d/.envrc"; chown -R "$U:" "$d"
  done
  o=$(as "$U" 'cd proj && direnv allow . && direnv exec . sh -c "command -v hello"'); echo "$o" | tail -n 4
  grep '^/nix/store/' <<<"$o" | tail -n 1 > "$KEEP/direnv"
  [ -s "$KEEP/direnv" ] && res dev-shell-direnv PASS "$(cat "$KEEP/direnv")" || res dev-shell-direnv FAIL "$o"
  o=$(as "$U" 'cd proj-hand && nix develop -c sh -c "command -v cowsay"'); hand=$(grep '^/nix/store/' <<<"$o" | tail -n 1)
  [ -n "$hand" ] && res dev-shell-by-hand PASS "$hand" || res dev-shell-by-hand FAIL "$o"

  fig=$(loose figlet); before=$(size)
  o=$(void-space clean 2>&1); echo "$o"; after=$(size)
  [ -n "$fig" ] && [ ! -e "$fig" ] && [ "$after" -lt "$before" ] && res clean-frees PASS "store ${before} -> ${after} MiB" || res clean-frees FAIL "store ${before} -> ${after} MiB, unused package: ${fig:-none}"
  [ -e "$(cat "$KEEP/direnv")" ] && res clean-keeps-direnv-shell PASS || res clean-keeps-direnv-shell FAIL "$(cat "$KEEP/direnv") is gone"
  o=$(as "$U" 'cd proj && direnv exec . hello'); [[ $o == *Hello,\ world!* ]] && res direnv-after-clean PASS || res direnv-after-clean FAIL "$o"
  o=$(as "$U2" hello); [[ $o == *Hello,\ world!* ]] && res clean-keeps-profile PASS || res clean-keeps-profile FAIL "$o"
  [ -e "$hand" ] && echo "INFO|the shell entered by hand is still in the store" || echo "INFO|the shell entered by hand was removed by the clean-up: $hand"
  o=$(as "$U" 'cd proj-hand && nix develop -c sh -c "cowsay back"'); [[ $o == *back* ]] && res by-hand-again PASS || res by-hand-again FAIL "$o"

  fig=$(loose figlet); before=$(size)
  o=$(as "$U" nix-collect-garbage); echo "$o" | tail -n 3; after=$(size)
  [ -n "$fig" ] && [ ! -e "$fig" ] && [ "$after" -lt "$before" ] && res user-gc-frees PASS "store ${before} -> ${after} MiB: $(tail -n 1 <<<"$o")" || res user-gc-frees FAIL "store ${before} -> ${after} MiB: $o";;
rollback)
  out=$(void-rollback "$(cat "$KEEP/snapshot")" --yes 2>&1); rc=$?; echo "$out"
  [ $rc = 0 ] && res rollback PASS || res rollback FAIL "$out";;
after-rollback)
  daemon && res daemon-after-rollback PASS || res daemon-after-rollback FAIL "$(sv status nix-daemon 2>&1)"
  o=$(findmnt -no OPTIONS /nix; findmnt -no OPTIONS /var/nix); [[ $o == *subvol=/@nix* && $o == *subvol=/@var_nix* ]] && res nix-own-subvolumes PASS || res nix-own-subvolumes FAIL "$(findmnt -t btrfs -n)"
  # the file was written after the snapshot: it is gone when the rollback happened
  [ ! -e "$KEEP/direnv" ] && res rolled-back PASS || res rolled-back FAIL "a file made after the snapshot is still there"
  # the store is not rolled back: the database that lists what is in it must not be either, or Nix forgets those packages
  p=$(as "$U2" 'readlink -f "$(command -v hello)"' | grep '^/nix/store/' | tail -n 1); p=${p%/bin/hello}
  o=$(nix-store --check-validity "$p" 2>&1) && [ -n "$p" ] && res database-knows-store PASS "$p" || res database-knows-store FAIL "$o"
  o=$(as "$U" nix-collect-garbage); echo "$o" | tail -n 3
  o=$(as "$U2" hello); [[ $o == *Hello,\ world!* ]] && res profile-after-rollback-and-gc PASS || res profile-after-rollback-and-gc FAIL "$o"
  o=$(as "$U2" hello); [[ $o == *Hello,\ world!* ]] && res profile-after-rollback PASS || res profile-after-rollback FAIL "$o"
  o=$(as "$U" 'cd proj && direnv exec . hello'); [[ $o == *Hello,\ world!* ]] && res direnv-after-rollback PASS || res direnv-after-rollback FAIL "$o";;
update)
  cp /etc/nix/nix.conf /tmp/nix.conf.before
  o=$(xbps-install -Sy -f nix 2>&1); rc=$?; echo "$o" | tail -n 8; xbps-query -p pkgver nix
  [ $rc = 0 ] && res nix-reinstalled PASS "$(xbps-query -p pkgver nix)" || res nix-reinstalled FAIL "$o"
  cmp -s /etc/nix/nix.conf /tmp/nix.conf.before && res update-keeps-config PASS "$(ls /etc/nix/)" || res update-keeps-config FAIL "$(diff /tmp/nix.conf.before /etc/nix/nix.conf)"
  sv restart nix-daemon; daemon && res daemon-after-update PASS || res daemon-after-update FAIL "$(sv status nix-daemon 2>&1)"
  o=$(as "$U2" 'nix build --no-link --print-out-paths --impure --expr "with import (builtins.getFlake \"nixpkgs\") {}; runCommand \"built\" {} \"echo ok > \$out\""')
  p=$(grep '^/nix/store/.*-built$' <<<"$o" | tail -n 1); [ -n "$p" ] && [ "$(cat "$p")" = ok ] && res build-after-update PASS "a sandboxed build of the second user" || res build-after-update FAIL "$o";;
esac
