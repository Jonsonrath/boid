#!/bin/bash
# run-checks.sh : runs INSIDE the builder after mkroot.sh. Applies config/ to /tmp/s3root, creates a test user and
# validates configs + the migrated zsh. Writes a transcript to stdout (redirect to ~/s3logs/checks.log).
set -u
R=/tmp/s3root; CFG=$HOME/iso-cfg; U=s3test
hr() { echo; echo "=================== $*"; }
c() { sudo chroot $R "$@"; }
cu() { # run as the test user, clean env
  sudo chroot --userspec=$U:$U $R /usr/bin/env -i HOME=/home/$U USER=$U LOGNAME=$U TERM=xterm-256color LANG=C.UTF-8 PATH=/usr/local/bin:/usr/bin:/usr/sbin:/bin SHELL=/usr/bin/zsh "$@"; }
hr "apply config (profile full)"
sudo bash $CFG/config/system/apply.sh $R full
hr "create user $U (useradd -m copies /etc/skel) + user-setup.sh"
c useradd -m -s /usr/bin/zsh $U
sudo bash $CFG/config/system/user-setup.sh $R $U
c id $U; c grep "^$U:" /etc/subuid /etc/subgid
c chown -R $U:$U /home/$U; ls -la $R/home/$U | head -30
hr "enabled runit services"
ls -l $R/etc/runit/runsvdir/default | awk '{print $9,$10,$11}'
hr "nftables ruleset syntax (nft -c -f)"
c nft -c -f /etc/nftables.conf && echo "nft -c: OK (rc=0)"
hr "nix.conf (nix show-config with NIX_CONF_DIR)"
c env NIX_CONF_DIR=/etc/nix nix show-config 2>&1 | grep -E "^(sandbox|experimental-features|build-users-group|auto-optimise-store|substituters) "
hr "nix example flakes: evaluate go + rust shells (root, direct store, network for nixpkgs)"
for l in go rust; do sudo rm -rf $R/tmp/ds-$l; sudo cp -r $R/home/$U/dev-shells/$l $R/tmp/ds-$l
  timeout 600 sudo chroot $R env HOME=/root NIX_REMOTE= NIX_CONF_DIR=/etc/nix nix flake check --no-build /tmp/ds-$l 2>&1 | tail -6; echo "flake check $l rc=${PIPESTATUS[0]}"; done
hr "greetd config.toml + greeter.toml (tomllib)"
c python3 - <<PY
import tomllib
for f in ("/etc/greetd/config.toml","/var/lib/noctalia-greeter/greeter.toml"):
    print(f, "OK", list(tomllib.load(open(f,"rb")).keys()))
PY
c getent passwd _greeter greetd
hr "mango -p (config check)"
cu mango -p -c /home/$U/.config/mango/config.conf; echo "mango -p rc=$?"
hr "noctalia config validate"
cu noctalia config validate; echo "noctalia rc=$?"
hr "firefox policies.json + defaults/profile/user.js present"
c python3 -m json.tool /usr/lib/firefox/distribution/policies.json >/dev/null && echo "policies.json valid JSON"; ls -la $R/usr/lib/firefox/distribution $R/usr/lib/firefox/defaults/profile
hr "directory modes after apply.sh (must not be rewritten to 755)"
stat -c '%a %U:%G %n' $R/etc/sudoers.d $R/var/lib/noctalia-greeter $R/etc/sudoers.d/10-wheel $R/var/lib/noctalia-greeter/greeter.toml $R/usr/local/bin/mango-session
hr "PAM: is an elogind session opened for greetd? (mango-session needs XDG_RUNTIME_DIR)"
grep -rn "pam_elogind" $R/etc/pam.d/ | head -5; echo "--- greetd pam:"; cat $R/etc/pam.d/greetd | head -12
hr "nftables / acpid service scripts"
cat $R/etc/sv/nftables/finish 2>&1; echo "--- acpid handler lid cases:"; grep -n -i "lid\|zzz\|suspend" $R/etc/acpi/handler.sh 2>&1 | head
hr "sudoers drop-in syntax"
c visudo -c -f /etc/sudoers.d/10-wheel
hr "session files"
c cat /usr/local/share/wayland-sessions/mango-void.desktop; c sh -n /usr/local/bin/mango-session && echo "mango-session sh -n OK"
hr "rando dependencies exist"
for b in sudo ip macchanger nmcli openssl hostname awk; do printf '%s: ' $b; c sh -c "command -v $b || echo MISSING"; done
hr "zsh first start (zinit clones plugins; network needed)  zsh -i -c exit"
cu zsh -i -c exit 2>&1 | tee /tmp/zsh-first.log; echo "rc=${PIPESTATUS[0]}"
hr "zsh second start (plugins cached)"
cu zsh -i -c exit 2>&1 | tee /tmp/zsh-second.log; echo "rc=${PIPESTATUS[0]}"
hr "function/alias definitions"
cu zsh -i -c 'for f in rando randnet myip; do whence -w $f; done; type rando | head -3; alias ls cd cat v ll' 2>&1
hr "safe function runs"
cu zsh -i -c 'myip; echo "myip rc=$?"; mkdir -p /tmp/ap && autopush -n /tmp/ap; echo "autopush -n rc=$?"; rando --bogus; echo "rando --bogus rc=$? (usage expected)"; rando -n "bad name!" -i lo; echo "rando bad hostname rc=$?"; echo "WALLPAPER_DIR=$WALLPAPER_DIR NPM_CONFIG_PREFIX=$NPM_CONFIG_PREFIX"; echo $PATH | tr ":" "\n" | head -3; command -v mise direnv fzf zoxide eza bat nvim git' 2>&1
hr "zsh syntax of every shipped zsh file"
for f in .zshrc .zshenv .zprofile .p10k.zsh .config/zsh/autopush.zsh zshrc-conf/*.zsh; do (cu sh -c "cd ~ && zsh -n $f" && echo "zsh -n OK $f"); done 2>&1
hr "secret scan of the user's home (patterns)"
sudo grep -rIEn "(gh[pousr]_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY|api[_-]?key *= *['\"][A-Za-z0-9]{16,}|xox[bap]-)" $R/home/$U --exclude-dir=.local --exclude-dir=.cache | head; echo "secret scan done"
