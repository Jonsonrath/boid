#!/bin/bash
# shellcheck disable=SC2154,SC2016 # moddir/initdir come from dracut; the $1/$2 markers are literal
# boid-unlock: the screen around dracut's LUKS passphrase prompt. Decoration only: nothing here reads the passphrase or
# touches cryptsetup, and nothing of it is sourced by the initramfs (a broken script is just a child process that failed).

check() { return 0; }   # hostonly="no" images include it by itself; never name it in add_dracutmodules (a missing module fails the build)
depends() { echo crypt; }

install() {
    local f
    inst_multiple -o loadkeys setfont stty
    for f in ter-v16n ter-v24b ter-v32b; do inst_multiple -o "/usr/share/kbd/consolefonts/$f.psf.gz"; done
    inst_dir /usr/share/boid-unlock
    # fastfetch-style $1/$2 markers -> console colours 2 (bird) and 3 (beak), done here so the initramfs needs no sed
    for f in small full; do
        sed 's/\$1/\x1b[32m/g; s/\$2/\x1b[33m/g' "$moddir/logo-$f.txt" > "$initdir/usr/share/boid-unlock/$f"
    done
    inst_simple "$moddir/boid-unlock.sh" /sbin/boid-unlock
    inst_simple "$moddir/71-boid-unlock.rules" /etc/udev/rules.d/71-boid-unlock.rules
    return 0
}
