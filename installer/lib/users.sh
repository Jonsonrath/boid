# shellcheck shell=bash
# users.sh - login user, passwords (via stdin only), root account.
users_create() {
  run_try chroot "$MNT" useradd -d "/home/$USERNAME" -s /usr/bin/zsh ${FULLNAME:+-c "$FULLNAME"} "$USERNAME"
  chroot "$MNT" id "$USERNAME" >/dev/null 2>&1 || die "useradd failed for $USERNAME"
  [ -d "$MNT/home/$USERNAME" ] || install -d "$MNT/home/$USERNAME"
  { set +x; } 2>/dev/null
  secret_has USER_PASSWORD || die "no user password supplied"
  { printf '%s:' "$USERNAME"; secret_put USER_PASSWORD; printf '\n'; } | chroot "$MNT" chpasswd || die "setting the user password failed"
  if [ "$ROOT_LOGIN" = password ]; then
    secret_has ROOT_PASSWORD || die "root login requested but no root password supplied"
    { printf 'root:'; secret_put ROOT_PASSWORD; printf '\n'; } | chroot "$MNT" chpasswd || die "setting the root password failed"
  else crun passwd -l root; fi
  log "user $USERNAME created, root login=$ROOT_LOGIN"
}
users_finish() { # after the config overlay populated /home/$USERNAME: ownership + groups (user-setup.sh)
  local uid gid; uid=$(chroot "$MNT" id -u "$USERNAME"); gid=$(chroot "$MNT" id -g "$USERNAME")
  run chown -R "$uid:$gid" "$MNT/home/$USERNAME"; run chmod 700 "$MNT/home/$USERNAME"
  # not one of the optional groups user-setup.sh may skip: without it the user cannot read the system log
  chroot "$MNT" getent group socklog >/dev/null 2>&1 || die "group 'socklog' is missing in the installed system (package socklog-void)"
  run bash "$INSTALLER_ROOT/config/system/user-setup.sh" "$MNT" "$USERNAME"
}
