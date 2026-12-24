#!/bin/bash
# followup.sh: re-runs the sections of run-checks.sh that failed for test-script reasons (python3/zsh not on the VM host,
# chown outside chroot, tty-less zsh), plus the remaining dev-shell flake evaluations. Same helpers as run-checks.sh.
set -u
R=/tmp/s3root; U=s3test
hr() { echo; echo "=================== $*"; }
c() { sudo chroot $R "$@"; }
cu() { sudo chroot --userspec=$U:$U $R /usr/bin/env -i HOME=/home/$U USER=$U LOGNAME=$U TERM=xterm-256color LANG=C.UTF-8 PATH=/usr/local/bin:/usr/bin:/usr/sbin:/bin SHELL=/usr/bin/zsh "$@"; }
hr "home ownership (inside chroot)"; c chown -R $U:$U /home/$U; c stat -c '%U:%G %n' /home/$U /home/$U/.zshrc
hr "greetd config.toml + greeter.toml (tomllib)"
c python3 -c '
import tomllib
for f in ("/etc/greetd/config.toml","/var/lib/noctalia-greeter/greeter.toml"):
    print(f, "OK", list(tomllib.load(open(f,"rb")).keys()))'
c grep -n "^command\|^user\|^vt" /etc/greetd/config.toml
hr "zsh syntax of every shipped zsh file"
for f in .zshrc .zshenv .zprofile .p10k.zsh .config/zsh/autopush.zsh zshrc-conf/*.zsh; do cu sh -c "cd ~ && zsh -n $f" && echo "zsh -n OK $f"; done 2>&1
hr "zsh interactive start WITH a pty (script -qec), twice"
for i in 1 2; do sudo chroot --userspec=$U:$U $R /usr/bin/env -i HOME=/home/$U USER=$U TERM=xterm-256color LANG=C.UTF-8 PATH=/usr/local/bin:/usr/bin:/usr/sbin:/bin SHELL=/usr/bin/zsh \
  script -qec "zsh -i -c exit" /dev/null 2>&1 | cat -v | tail -5; echo "pty start $i rc=${PIPESTATUS[0]}"; done
hr "zle option error source"
cu zsh -i -c 'echo ok' 2>&1 | head -3
cu zsh -f -c 'setopt zle; echo rc=$?' 2>&1 | head -3
hr "nix dev-shell flakes: go java node python cpp (rust passed in checks.log)"
for l in go java node python cpp; do sudo rm -rf $R/tmp/ds-$l; sudo cp -r $R/home/$U/dev-shells/$l $R/tmp/ds-$l
  timeout 900 sudo chroot $R env HOME=/root NIX_REMOTE= NIX_CONF_DIR=/etc/nix nix flake check --no-build /tmp/ds-$l 2>&1 | tail -3; echo "flake check $l rc=${PIPESTATUS[0]}"; done
