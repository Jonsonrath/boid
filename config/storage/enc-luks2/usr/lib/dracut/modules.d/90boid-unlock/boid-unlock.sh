#!/bin/sh
# boid-unlock draw <luks-uuid> <device> | done
# Draws the unlock screen and leaves the cursor where cryptsetup will print its prompt; "done" tidies up once the volume
# is open. Everything is inside main(), so a syntax error anywhere means nothing at all happens. No loops that wait.
# Never print the word cryptsetup's prompt asks for: test/run-iso.sh finds the prompt by it.

shown=/run/boid-unlock.printk   # exists while the screen is up; holds the console log level to restore

center() { printf '\033[%d;%dH%s' "$1" $(((cols - ${#2}) / 2 + 1)) "$2"; }

draw() {
    [ ! -e "$shown" ] && [ ! -e /run/boid-unlock.done ] || return 0
    # /dev/console is the LAST active console. Draw only when that is the screen, never onto a serial line.
    read -r consoles < /sys/class/tty/console/active || return 0
    case " $consoles" in *" tty0") ;; *) return 0 ;; esac
    # only for the volume on the kernel command line, and only if dracut really is going to ask
    case " $(cat /proc/cmdline)" in *[=-]"$1"*) ;; *) return 0 ;; esac
    [ -e "${hookdir:-/var/lib/dracut/hooks}/initqueue/settled/cryptroot-ask-${2##*/}.sh" ] || return 0

    # biggest Terminus font that leaves 100x30, as in installer/lib/console.sh; no framebuffer or no font: keep the current one
    if IFS=, read -r w h < /sys/class/graphics/fb0/virtual_size; then
        font=ter-v16n
        [ $((w / 12)) -ge 100 ] && [ $((h / 24)) -ge 30 ] && font=ter-v24b
        [ $((w / 16)) -ge 100 ] && [ $((h / 32)) -ge 30 ] && font=ter-v32b
        setfont -C /dev/tty0 "$font"
    fi

    size=$(stty size < /dev/console) || return 0
    rows=${size% *} cols=${size#* }
    [ "$rows" -ge 16 ] && [ "$cols" -ge 60 ] || return 0

    KEYMAP=
    # shellcheck source=/dev/null
    [ -r /etc/vconsole.conf ] && . /etc/vconsole.conf
    # name the layout only if it loads; dracut's console_init leaves the kernel's us map otherwise
    [ -n "$KEYMAP" ] && loadkeys --parse "$KEYMAP" > /dev/null || KEYMAP=us

    logo='' lines=0 width=0
    [ "$rows" -ge 25 ] && logo=small lines=9 width=24
    [ "$rows" -ge 37 ] && logo=full lines=19 width=44
    [ -r "/usr/share/boid-unlock/$logo" ] || logo='' lines=0
    # centred, but with 10 rows left below the prompt for cryptsetup's retries (it asks 5 times, 2 rows each)
    top=$(((rows - lines - 6) / 2))
    [ "$top" -gt $((rows - lines - 15)) ] && top=$((rows - lines - 15))
    [ "$top" -ge 1 ] || top=1

    # not "read": dash reads byte by byte and /proc/sys gives only the first one
    level=$(cat /proc/sys/kernel/printk) || return 0
    echo "${level%%[!0-9]*}" > "$shown"
    echo 3 > /proc/sys/kernel/printk

    # the installer's dark palette (installer/lib/console.sh)
    i=0
    for c in 1a1b26 f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff c0caf5 565f89 f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff ffffff; do
        printf '\033]P%X%s' "$i" "$c"
        i=$((i + 1))
    done
    printf '\033[0m\033[H\033[2J'
    row=$top
    if [ -n "$logo" ]; then
        while IFS= read -r line; do
            printf '\033[%d;%dH%s' "$row" $(((cols - width) / 2 + 1)) "$line"
            row=$((row + 1))
        done < "/usr/share/boid-unlock/$logo"
        printf '\033[0m'
        row=$((row + 1))
    fi
    printf '\033[1;35m'
    center "$row" "BOID"
    printf '\033[0m'
    center $((row + 1)) "This disk is encrypted."
    center $((row + 2)) "Keyboard: $KEYMAP"
    # cryptsetup prints "Enter ... for <device>: " (23 characters around the name) from here
    printf '\033[%d;%dH' $((row + 4)) $(((cols - ${#2} - 23) / 2 + 1))
}

finish() {
    [ -e "$shown" ] || return 0
    cat "$shown" > /proc/sys/kernel/printk
    mv "$shown" /run/boid-unlock.done
    size=$(stty size < /dev/console) || return 0
    rows=${size% *} cols=${size#* }
    printf '\033]R\033[0m\033[H\033[2J'
    center $((rows / 2)) "Unlocked. Starting Boid..."
    printf '\n'
}

main() {
    case $1 in
        draw) draw "$2" "$3" > /dev/console ;;
        done) finish > /dev/console ;;
    esac
}

main "$@" 2> /dev/null
