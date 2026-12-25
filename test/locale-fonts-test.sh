#!/bin/bash
# ci: yes
# VM-free test: the package set holds a CJK font for Japanese, Korean and Chinese installations, and only for those.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
. installer/lib/profiles.sh
INSTALLER_ROOT=$PWD PROFILE=minimal MANIFEST_FILES='' CONFIG=S-10 fail=0
rule_field() { :; }
for l in ja_JP:1 ko_KR:1 zh_CN:1 zh_TW:1 en_US:0 de_DE:0 ar_EG:0 tr_TR:0; do
  LOCALE=${l%:*}.UTF-8; n=$(profile_packages | grep -cx noto-fonts-cjk-sans)
  if [ "$n" = "${l#*:}" ]; then echo "PASS $LOCALE: $n CJK font"; else echo "FAIL $LOCALE: $n CJK font, expected ${l#*:}"; fail=1; fi
done
exit $fail
