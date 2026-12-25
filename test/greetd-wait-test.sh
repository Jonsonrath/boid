#!/bin/bash
# The login screen must wait for elogind, but never for ever (config/system/etc/sv/greetd/run). Stand-ins for dbus-send, sleep and greetd.
#   test/greetd-wait-test.sh
# ci: yes
set -uo pipefail
RUN=$(dirname "$(readlink -f "$0")")/../config/system/etc/sv/greetd/run; T=$(mktemp -d); export T; trap 'rm -r "$T"' EXIT; mkdir "$T/bin"; bad=0
# $T/after: elogind answers after so many questions
cat > "$T/bin/dbus-send" <<'X'
#!/bin/sh
n=$(($(cat "$T/asked") + 1)); echo $n > "$T/asked"
if [ $n -gt "$(cat "$T/after")" ]; then echo '   boolean true'; else echo '   boolean false'; fi
X
printf '#!/bin/sh\nexit 0\n' > "$T/bin/sleep"; printf '#!/bin/sh\necho "greetd after $(cat "$T/asked")"\n' > "$T/bin/greetd"; chmod +x "$T"/bin/*
check() { # <answers after> <expected output> <name>
  echo 0 > "$T/asked"; echo "$1" > "$T/after"; local o; o=$(PATH=$T/bin:$PATH sh "$RUN")
  if [ "$o" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3: '$o' instead of '$2'"; bad=1; fi; }
check 0 "greetd after 1" "elogind is there: no waiting"
check 5 "greetd after 6" "elogind comes later: the login screen waits for it"
check 999 "greetd after 150" "elogind never comes: the login screen starts all the same"
exit $bad
