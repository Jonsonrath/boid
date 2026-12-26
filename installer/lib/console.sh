# shellcheck shell=bash
# console.sh - the Linux text console of the live medium: font, palette, keyboard layout. Sourced by the tty1 wrapper
# (iso/includedir/usr/local/bin/void-iso-live, no other libs loaded) and by main.sh. Everything here is best effort: a failure
# leaves the default console as it is.

# console_is_live : running on the live medium (the early keyboard/network steps are only asked there, never with --answers)
console_is_live() { [ -d /run/initramfs/live ] || [ -d /run/live/medium ]; }

# console_font_auto : biggest Terminus font that still leaves >= 100 columns and >= 30 rows on the framebuffer (2256x1504 -> ter-v32b, 141x47).
# amdgpu may switch the mode after boot, so wait (max 5 s) until the size has been stable for ~1 s.
console_font_auto() {
  [ "${TERM:-}" = linux ] || return 0
  local f=/sys/class/graphics/fb0/virtual_size w h pw ph= t sz cw f2
  for t in $(seq 10); do pw=$(cat "$f" 2>/dev/null); [ -n "$pw" ] && [ "$pw" = "$ph" ] && break; ph=$pw; sleep 0.5; done
  w=${pw%,*}; h=${pw#*,}; case $w$h in ''|*[!0-9]*) return 0;; esac
  for sz in 32 28 24 22 20 16; do
    cw=$((sz/2)); [ $((w/cw)) -ge 100 ] && [ $((h/sz)) -ge 30 ] || continue
    f2=ter-v${sz}n; [ "$sz" -ge 24 ] && f2=ter-v${sz}b
    setfont "$f2" 2>/dev/null && return 0
  done
  setfont ter-v16n 2>/dev/null || true   # small or unknown screens
}
# console_palette : dark theme, one accent (index 5), set with OSC P escapes; ui.sh uses ANSI indexes 5/8/1 on TERM=linux.
# Colour 8 carries the step bar and the key hints: 828bb8 is 5.2:1 on 1a1b26 (4.5:1 is needed), 565f89 was 2.8:1.
console_palette() {
  [ "${TERM:-}" = linux ] || return 0
  local i=0 c; for c in 1a1b26 f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff c0caf5 828bb8 f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff ffffff; do
    printf '\e]P%X%s' "$i" "$c"; i=$((i+1)); done
  printf '\e[0m\e[H\e[2J'
}
console_init() { console_palette; console_font_auto; }

# keymap_list : all console keymaps, shortest first, so that with fuzzy sorting off an exact name is the first match (a match is never
# shorter than what was typed). Among names of equal length the common ones come first.
KEYMAP_DIR=${KEYMAP_DIR:-/usr/share/kbd/keymaps}
keymap_list() {
  local all; all=$(find "$KEYMAP_DIR" -name '*.map*' 2>/dev/null | sed 's|.*/||; s|\.map.*||' | sort -u)
  { for k in us de de-latin1 uk fr es it pt-latin1 se-lat6 no-latin1 dk-latin1 'fi' nl pl2 cz-qwertz ru; do grep -qx "$k" <<<"$all" && echo "$k"; done; echo "$all"; } \
    | awk '!s[$0]++ {print length, NR, $0}' | sort -k1,1n -k2,2n | cut -d' ' -f3
}
# console_keymap_name NAME : the console keymap that goes with the desktop layout of that name. kbd's "de" has no key for the umlauts
# and ß, and its "fr" none for `: a password typed with them would be another one at the login screen than at the disk unlock.
console_keymap_name() { case $1 in de) echo de-latin1;; fr) echo fr-pc;; *) echo "$1";; esac; }
# console_load NAME : -u as the disk unlock and the installed console load it. Without it a latin2 map (cz, pl, hu, sk) gives other
# characters here (ì where the disk unlock gives ě), and a passphrase typed with them never opens the disk.
console_load() { loadkeys -u "$1" >/dev/null 2>&1; }
# console_keymap_step : first question of the live installer, so that every later password is typed on the right layout.
# The filter text itself is typed on the CURRENT layout (US at first): filter on "de" or "latin1", not on "-". Result: /run/void-iso/keymap
# (main.sh pre-fills the installed system's keyboard layout from it).
console_keymap_step() {
  local k; k=$(keymap_list | GUM_FILTER_FUZZY_SORT=false ui_filter "Keyboard layout (e.g. de, latin1, uk)" us)
  k=$(console_keymap_name "$k")
  console_load "$k" || { ui_warn "could not load keymap '$k'; using us"; k=us; console_load us || true; }
  install -d -m 755 /run/void-iso; printf '%s\n' "$k" > /run/void-iso/keymap
}
