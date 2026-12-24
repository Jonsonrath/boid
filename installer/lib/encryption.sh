# shellcheck shell=bash
# encryption.sh - encryption axis: enc_<ENC>_{format,open,close}. Each sets ROOT_DEV (the block device that holds the filesystem).

enc_none_format() { ROOT_DEV=$ROOT_PART; }
enc_none_open()   { ROOT_DEV=$ROOT_PART; }

enc_luks2_format() {
  secret_has LUKS_PASSPHRASE || die "no LUKS passphrase supplied"
  { set +x; } 2>/dev/null
  [ ! -e "/dev/mapper/$LUKS_NAME" ] || die "/dev/mapper/$LUKS_NAME is still open from something else; reboot the installer medium"   # never format under an old mapping
  # stdin = exact passphrase bytes (no trailing newline): the same bytes the user types at the boot prompt
  secret_put LUKS_PASSPHRASE | run cryptsetup luksFormat --type luks2 --pbkdf argon2id --cipher aes-xts-plain64 --key-size 512 \
      --hash sha256 --label voidcrypt --batch-mode --key-file=- "$ROOT_PART"
  LUKS_UUID=$(cryptsetup luksUUID "$ROOT_PART"); log "LUKS2 uuid $LUKS_UUID"
  enc_luks2_open
}
enc_luks2_open() {
  [ -e "/dev/mapper/$LUKS_NAME" ] || {
    LUKS_OPENED=1; : >"$ACTIVE"   # from here on clean-up (or, after kill -9, the next run) has a mapping to close
    secret_put LUKS_PASSPHRASE | run cryptsetup open --type luks2 --key-file=- "$ROOT_PART" "$LUKS_NAME"; }
  ROOT_DEV=/dev/mapper/$LUKS_NAME
}
enc_luks2_header_check() { # post-install proof: argon2id keyslot and the passphrase really unlocks the header
  local d; d=$(cryptsetup luksDump "$ROOT_PART"); grep -q 'argon2id' <<<"$d" || return 1
  secret_put LUKS_PASSPHRASE | cryptsetup open --test-passphrase --key-file=- "$ROOT_PART"
}
