#!/usr/bin/env bash
# What the completions of runkit offer, asked of the real shells: bash, zsh and fish must be there.
# Needs no built runkit. Usage: tests/completions.sh
# the *_offers functions are called by name, and $argv is fish's
# shellcheck disable=SC2329,SC2016
set -uo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
files=$here/completions
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/root" "$work/root/marker-dir"
cd "$work/root" || exit 1
: > marker-file
fail=0

ok() { echo "PASS $1"; }
no() { echo "FAIL $1: got '$2'"; fail=1; }

# check SHELL NAME "WORD WORD" "got": every word is offered, and none that starts with "!"
check() {
    local shell=$1 line=$2 want=$3 got=" $4 " w
    for w in $want; do
        if [[ $w == !* ]]; then
            [[ $got != *" ${w#!} "* && $got != *" ${w#!}/ "* ]] || { no "$shell '$line' offers ${w#!}" "$4"; return; }
        else
            [[ $got == *" $w "* || $got == *" $w/ "* ]] || { no "$shell '$line' lacks $w" "$4"; return; }
        fi
    done
    ok "$shell '$line'"
}

# the command line, then what must (not) be offered at its end
cases=(
    'runkit |list doctor boot new !--json'
    'runkit --|--root --config --escalate --void-packages --help --version !--json'
    'runkit li|list !doctor'
    'runkit --escalate |sudo doas pkexec !list'
    'runkit --root |marker-dir !list'
    'runkit --config |marker-file !list'
    'runkit --root /tmp |list new'
    'runkit list |!doctor !new'
    'runkit list --|--json --root'
    'runkit doctor --|--json'
    'runkit boot --|--root !--json'
    'runkit new |!list !marker-file !bash'
    'runkit new x --|--no-log !--json !--root'
    'runkit new x bas|bash'
    'runkit new x --no-log bas|bash'
    'runkit new x cat marker-f|marker-file !list'
)

# ---- bash
bash_offers() {
    bash --norc -c '
        source "$1/runkit.bash"
        read -ra COMP_WORDS <<<"$2"
        [[ $2 == *" " ]] && COMP_WORDS+=("")
        COMP_CWORD=$((${#COMP_WORDS[@]} - 1))
        _runkit
        printf "%s\n" "${COMPREPLY[@]}"' _ "$files" "$1" | tr '\n' ' '
}

# ---- zsh: a real interactive zsh in a pseudo terminal, with compadd writing down what it adds
cat > "$work/zshrc" <<'ZSH'
fpath=($FILES $fpath)
autoload -Uz compinit && compinit -u -D
compadd() {
    local -a m
    # calls that only fill an array for their caller add nothing to the command line
    if [[ -z ${@[(r)-(O|A|D)]} ]]; then
        builtin compadd -O m "$@"
        (( $#m )) && print -rl -- $m >> $LOG
    fi
    builtin compadd "$@"
}
zstyle ':completion:*' list-grouped false
LISTMAX=0
unsetopt beep
finish() { print -r -- done >> $LOG; }
# complete, then say so
both() { zle complete-word; finish; }
zle -N both
bindkey '^T' both
bindkey '^U' kill-whole-line
PS1='ready> '
ZSH
cp "$work/zshrc" "$work/.zshrc"
cat > "$work/drive.zsh" <<'ZSH'
zmodload zsh/zpty
export FILES=$1 LOG=$2 ZDOTDIR=$3
# -d: without the zshrc of the system, which can ask a question (Ubuntu does if a folder of zsh is writable for others)
zpty z 'zsh -d -i'
screen=
for i in {1..100}; do
    zpty -r -t z out && screen+=$out
    [[ $screen == *'ready> '* ]] && break
    sleep 0.1
done
[[ $screen == *'ready> '* ]] || exit 1
: > $LOG
zpty -n -w z "$4"$'\x14'
for i in {1..100}; do
    grep -qx 'done' $LOG && break
    zpty -r -t z out
    sleep 0.1
done
zpty -d z
ZSH
zsh_offers() {
    zsh -f "$work/drive.zsh" "$files" "$work/zsh.log" "$work" "$1" >/dev/null
    grep -qx 'done' "$work/zsh.log" || { echo "no answer from zsh"; return; }
    grep -vx 'done' "$work/zsh.log" | tr '\n' ' '
}

# ---- fish
fish_offers() {
    HOME=$work fish --no-config -c 'source $argv[1]/runkit.fish; complete -C $argv[2]' "$files" "$1" |
        cut -f1 | tr '\n' ' '
}

for shell in bash zsh fish; do
    command -v "$shell" >/dev/null || { echo "FAIL $shell is not installed"; fail=1; continue; }
    for c in "${cases[@]}"; do
        line=${c%|*} want=${c##*|}
        check "$shell" "$line" "$want" "$("${shell}_offers" "$line")"
    done
done
exit "$fail"
