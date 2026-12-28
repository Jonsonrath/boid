#!/bin/bash
# VM-free test: with the shipped .zshrc a command typed in one terminal is known in the next one; one with a leading space is not saved.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
command -v zsh >/dev/null || { echo "FAIL zsh is not installed"; exit 1; }
H=$(mktemp -d) fail=0; trap 'rm -r "$H"' EXIT
cp config/user/.zshrc "$H/.zshrc"
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
# an interactive zsh on a terminal of its own; programs the file calls (zoxide, direnv) may be missing here
terminal() { printf '%s\n' "$@" exit | env -i HOME="$H" PATH="$PATH" TERM=dumb timeout 30 script -qec 'zsh -d -i' /dev/null; }

terminal ': kept-marker' ' : hidden-marker' >/dev/null 2>&1
f=$H/.local/state/zsh/history
check "the command is in the file" 'grep -q kept-marker "$f"'
check "a command with a leading space is not" '[ -s "$f" ] && ! grep -q hidden-marker "$f"'
check "only the user may read file and folder" '[ "$(stat -c %a "$f" "${f%/*}" 2>/dev/null | tr "\n" " ")" = "600 700 " ]'
terminal 'fc -l 1 > ~/second' >/dev/null 2>&1
check "the next terminal knows the command" 'grep -q kept-marker "$H/second"'
exit $fail
