# shellcheck shell=bash
# ui.sh - presentation layer. gum 2.x when stdin/stdout are a terminal and gum exists, plain prompts otherwise.
# Every prompt function writes its answer to stdout and its chrome to stderr/tty, so callers use $(ui_input ...).

UNATTENDED=${UNATTENDED:-0}
ui_init() {
  UI_GUM=0
  if [ "$UNATTENDED" != 1 ] && [ -t 0 ] && [ -t 1 ] && command -v gum >/dev/null 2>&1 && [ "${INSTALLER_PLAIN:-0}" != 1 ]; then UI_GUM=1; fi
  UI_TTY=0; [ -t 1 ] && UI_TTY=1
  UI_FULL=0; [ "$UI_TTY" = 1 ] && [ -t 0 ] && [ "$UNATTENDED" != 1 ] && UI_FULL=1   # interactive screen: header per step, live log tail
  if [ "$UI_TTY" = 1 ]; then C_B=$'\e[1m'; C_R=$'\e[31m'; C_G=$'\e[32m'; C_Y=$'\e[33m'; C_C=$'\e[36m'; C_0=$'\e[0m'; else C_B= C_R= C_G= C_Y= C_C= C_0=; fi
  # colours: the Linux console only has 16 (console_palette sets them); terminals get the 256-colour accent. Fonts there may lack arcs/braille.
  if [ "${TERM:-}" = linux ]; then UI_ACCENT=5 UI_DIM=8 UI_ERR=1 UI_BORDER=normal UI_THICK=double UI_SPINNER=line
  else UI_ACCENT=212 UI_DIM=99 UI_ERR=196 UI_BORDER=rounded UI_THICK=thick UI_SPINNER=dot; fi
  export GUM_CHOOSE_CURSOR_FOREGROUND=$UI_ACCENT GUM_CHOOSE_SELECTED_FOREGROUND=$UI_ACCENT GUM_CHOOSE_HEADER_FOREGROUND=$UI_ACCENT \
    GUM_FILTER_INDICATOR_FOREGROUND=$UI_ACCENT GUM_FILTER_MATCH_FOREGROUND=$UI_ACCENT GUM_FILTER_HEADER_FOREGROUND=$UI_ACCENT \
    GUM_INPUT_CURSOR_FOREGROUND=$UI_ACCENT GUM_INPUT_PROMPT_FOREGROUND=$UI_ACCENT GUM_INPUT_HEADER_FOREGROUND=$UI_ACCENT \
    GUM_CONFIRM_SELECTED_BACKGROUND=$UI_ACCENT GUM_SPIN_SPINNER_FOREGROUND=$UI_ACCENT GUM_SPIN_SPINNER=$UI_SPINNER
}
ui_gum() { [ "${UI_GUM:-0}" = 1 ]; }

ui_banner() {
  if ui_gum; then gum style --border double --border-foreground "$UI_ACCENT" --padding "${UI_PAD:-0 4}" --margin "${UI_MARGIN:-0}" --bold "BOID  -  installer" >&2
  else printf '\n%s== BOID installer ==%s\n\n' "$C_B" "$C_0" >&2; fi
}
# ui_logo FILE : the logo in its colours. $1 = bird (green), $2 = beak (amber) are literal markers in assets/logo/boid-ascii*.txt
ui_logo() { sed "s/\$1/$C_G/g; s/\$2/$C_Y/g" "$INSTALLER_ROOT/assets/logo/$1"; printf %s "$C_0"; }   # a colour lasts until the next marker, also over line ends
ui_logo_fits() { # FILE MINROWS : interactive, asset there, console big enough
  local rows cols; [ "${UI_FULL:-0}" = 1 ] && [ -r "$INSTALLER_ROOT/assets/logo/$1" ] || return 1
  read -r rows cols < <(stty size 2>/dev/null </dev/tty) || return 1
  [ "$rows" -ge "$2" ] && [ "$cols" -ge 60 ]
}
# ui_splash: the big logo once, before the first step
ui_splash() {
  ui_logo_fits boid-ascii.txt 24 || return 0
  printf '\e[H\e[2J' >&2; ui_logo boid-ascii.txt >&2; echo >&2
  ui_banner; sleep 3
}
# ui_finish: the big logo above the "Installation complete" box, unless that would push warnings of the installation off the screen
ui_finish() { [ "${UI_WARNED:-0}" = 0 ] && ui_logo_fits boid-ascii.txt 33 || return 0; printf '\e[H\e[2J' >&2; ui_logo boid-ascii.txt >&2; }
# ui_header CURRENT: full-screen mode only (interactive tty): clear, logo with the title beside it, step bar [x] done  [>] current  [ ] todo.
# The steps come from the UI_STEPS array of the caller (default list below). Review needs the room for the plan, and small screens
# (< 33 rows) too: they get the one-line banner instead of the logo.
UI_STEPS=(Profile Disk System Review Install)
ui_header() {
  [ "${UI_FULL:-0}" = 1 ] || return 0
  medium_check
  local cur=$1 s bar= seen=0 n=0 at=0 line right sep='  '
  [ "$(ui_cols)" -ge 90 ] || sep=' '   # seven steps with two spaces do not fit 80 columns
  for s in "${UI_STEPS[@]}"; do n=$((n+1))
    if [ "$s" = "$cur" ]; then bar+="[>] $s$sep"; seen=1; at=$n; elif [ $seen = 0 ]; then bar+="[x] $s$sep"; else bar+="[ ] $s$sep"; fi
  done
  bar=${bar%"$sep"}
  printf '\e[H\e[2J\e[3J' >&2
  if [ "$cur" != Review ] && ui_logo_fits boid-ascii-small.txt 33; then
    n=0; while IFS= read -r line; do n=$((n+1)); right=
      case $n in 4) right="${C_B}BOID$C_0";; 5) right="installer";; 7) right="Step $at of ${#UI_STEPS[@]}:  $C_B$cur$C_0";; esac
      printf '%s%s\e[27G%s\n' "$line" "$C_0" "$right"; done < <(ui_logo boid-ascii-small.txt) >&2
    echo >&2
  else UI_MARGIN=0; UI_PAD="0 4"; ui_banner; fi
  if ui_gum; then gum style --foreground "$UI_DIM" "$bar" >&2; else printf '%s\n' "$bar" >&2; fi
  echo >&2
}
ui_title() { if ui_gum; then gum style --bold --foreground "$UI_ACCENT" --margin "1 0 0 0" "$*" >&2; else printf '\n%s%s%s\n' "$C_B" "$*" "$C_0" >&2; fi; }
ui_info()  { printf '%s\n' "$*" >&2; }
ui_ok()    { printf '%s[ok]%s %s\n' "$C_G" "$C_0" "$*" >&2; }
ui_warn()  { local m="$*"; UI_WARNED=1; ui_gum || m=${m//Esc stops/Ctrl-C stops}   # Esc stops only the gum prompts
  printf '%s[warn]%s %s\n' "$C_Y" "$C_0" "$m" >&2; }
ui_error() { printf '%s[error]%s %s\n' "$C_R" "$C_0" "$*" >&2; }
ui_step()  { printf '%s[%s/%s]%s %s\n' "$C_C" "$1" "$2" "$C_0" "$3" >&2; }
ui_error_box() {
  local w; w=$(stty size 2>/dev/null </dev/tty | cut -d' ' -f2) || true; [ "${w:-0}" -gt 20 ] || w=80
  # --width wraps: without it the box is as wide as its longest sentence, wider than the console, and its borders fall apart
  if ui_gum; then gum style --width "$((w - 4))" --border "$UI_THICK" --border-foreground "$UI_ERR" --foreground "$UI_ERR" --padding "1 2" --bold "$1" "" "$2" "" "$3" >&2
  else printf '\n%s!!! %s !!!%s\n%s\n%s\n\n' "$C_R" "$1" "$C_0" "$2" "$3" >&2; fi
}
ui_cols() { local c; c=$(stty size 2>/dev/null </dev/tty | cut -d' ' -f2) || true; [ "${c:-0}" -gt 20 ] || c=80; echo "$c"; }
# ui_wrap WIDTH < text : break longer lines at spaces; the rest of a line is indented two more than its start
ui_wrap() {
  awk -v w="$1" '{ s = $0; match(s, /^ */); ind = substr(s, 1, RLENGTH) "  "
    while (length(s) > w) {
      cut = w; while (cut > length(ind) && substr(s, cut + 1, 1) != " ") cut--
      if (cut <= length(ind)) cut = w
      print substr(s, 1, cut); s = substr(s, cut + 1); sub(/^ +/, "", s); s = ind s
    }
    print s }'
}
# ui_box LINE... : gum does not wrap: a box wider than the console falls apart, so long lines are broken first (border + padding = 6)
ui_box() {
  if ui_gum; then local lines; mapfile -t lines < <(printf '%s\n' "$@" | ui_wrap $(($(ui_cols) - 6)))
    gum style --border "$UI_BORDER" --border-foreground "$UI_DIM" --padding "0 2" "${lines[@]}" >&2
  else printf -- '----\n%s\n----\n' "$*" >&2; fi
}

# ---- keys that would hurt: Ctrl-Z would stop the installer with nobody to continue it, Ctrl-S freezes the console, Ctrl-\ kills it.
UI_STTY=
ui_tty_guard() { [ "${UI_FULL:-0}" = 1 ] || return 0; UI_STTY=$(stty -g </dev/tty); stty susp undef quit undef stop undef start undef </dev/tty; }
# during the installation Ctrl-C is a plain key as well (ui_progress asks for it twice) and typing is not shown
ui_tty_install() { [ "${UI_FULL:-0}" = 1 ] || return 0; stty intr undef -icanon -echo min 1 time 0 </dev/tty; }
ui_tty_restore() { [ -z "$UI_STTY" ] || stty "$UI_STTY" </dev/tty 2>/dev/null; return 0; }
# ui_flush : forget keys pressed while nobody asked anything (they would answer the next question)
ui_flush() { [ "${UI_FULL:-0}" = 1 ] || return 0; local _ n=0; while [ $n -lt 2000 ] && IFS= read -rsn1 -t 0.02 _ </dev/tty; do n=$((n+1)); done; return 0; }

# ui_quit : Esc or Ctrl-C at a question. 0 = stop the installer, 1 = ask the question again.
ui_quit() { local rc=0; ui_gum || { ui_confirm "Stop the installer? Your answers are lost."; return; }; gum confirm --default=false --affirmative "Stop" --negative "Go on" "Stop the installer? Your answers are lost." </dev/tty >&2 || rc=$?; [ "$rc" != 1 ]; }
# ui_ask CMD... : run one gum prompt until it gives an answer. The caller's exit 130 reaches main.sh through set -e.
ui_ask() {
  local v rc n=0
  while :; do
    rc=0; v=$("$@") || rc=$?
    [ $rc = 0 ] && { printf '%s' "$v"; return 0; }
    n=$((n+1)); [ $n -lt 50 ] || return 130        # gum itself broken: no endless loop
    case $rc in 1|130) ui_quit && return 130;; esac   # Ctrl-C = 130; Esc = 130 or 1 ("nothing selected")
  done
}
# ui_input "Label" [default]
ui_input() {
  local label=$1 def=${2:-} v
  if ui_gum; then v=$(ui_ask gum input --header "$label" --value "$def" --placeholder "$def") || exit 130
  else IFS= read -r -p "$label${def:+ [$def]}: " v </dev/tty >&2 || exit 130; fi
  printf '%s' "${v:-$def}"
}
# ui_input_valid "Label" default CHECK : ask until CHECK VALUE prints nothing (validation.sh: check_*)
ui_input_valid() {
  local v m
  while :; do v=$(ui_input "$1" "$2") || exit 130; m=$("$3" "$v"); [ -n "$m" ] || break; ui_warn "$m"; done
  printf '%s' "$v"
}
# ui_password "Label"  (never echoed)
ui_password() {
  local v
  # gum cuts off after 400 characters without a word; no limit here, ui_secret refuses what is too long
  if ui_gum; then v=$(ui_ask gum input --password --char-limit 0 --header "$1") || exit 130
  else { set +x; } 2>/dev/null; IFS= read -r -s -p "$1: " v </dev/tty >&2 || exit 130; echo >&2; fi
  printf '%s' "$v"
}
# ui_secret "Label" "Repeat label" MINLEN : asked twice until both are the same and long enough
ui_secret() {
  local a b m
  while :; do
    a=$(ui_password "$1") || exit 130
    [ "${#a}" -ge "$3" ] || { if [ "$3" = 1 ]; then ui_warn "it must not be empty"; else ui_warn "too short: at least $3 characters"; fi; continue; }
    m=$(check_secret "$a"); [ -z "$m" ] || { ui_warn "$m"; continue; }
    b=$(ui_password "$2") || exit 130
    [ "$a" = "$b" ] && break; ui_warn "they differ; once more"
  done
  printf '%s' "$a"
}
# ui_choose "Label" item... : echoes the chosen item (full text)
ui_choose() {
  local label=$1; shift; local v i=1 n x
  ui_flush   # keys typed while the screen was busy (Wi-Fi scan) must not move the cursor: one Up on the first row lands on the last
  if ui_gum; then
    # explicit height: all rows on one page if the screen has room below the header (big logo from 33 rows on)
    n=$(stty size 2>/dev/null </dev/tty | cut -d' ' -f1) || true; n=${n:-24}; n=$(( n >= 33 ? n - 18 : n - 12 )); [ "$n" -ge 5 ] || n=5; [ "$n" -le $# ] || n=$#
    v=$(ui_ask gum choose --height "$n" --header "$label" -- "$@") || exit 130
  else
    printf '%s\n' "$label" >&2; for x in "$@"; do printf '  %d) %s\n' $i "$x" >&2; i=$((i+1)); done
    local range=1; [ $# = 1 ] || range=1-$#
    while :; do read -r -p "choice [$range], Enter = 1: " n </dev/tty >&2 || exit 130; n=${n:-1}
      case $n in *[!0-9]*) ;; *) [ "$n" -ge 1 ] && [ "$n" -le $# ] && { v=${!n}; break; };; esac
      ui_warn "type a number from 1 to $#"; done
  fi
  printf '%s' "$v"
}
ui_confirm() { # ui_confirm "Question" -> 0 yes / 1 no; Esc or Ctrl-C asks whether to stop
  local rc a
  if ui_gum; then while :; do rc=0; gum confirm "$1" >&2 || rc=$?; [ $rc = 130 ] || return $rc; ui_quit && on_stop; done
  else read -r -p "$1 [y/N] " a </dev/tty >&2 || exit 130; case $a in y|Y|yes|YES) return 0;; *) return 1;; esac; fi
}
# ui_key "Question" KEYS : one keypress out of KEYS into UI_KEY, no Enter; other keys do nothing, Esc or Ctrl-C asks whether to stop.
# Plain prompts: the letter and Enter, like every other question (an Enter typed out of habit would answer the next one).
# Call it directly, not in $( ): stopping has to end the installer.
ui_key() {
  local k rest old; ui_flush; UI_KEY=
  if ! ui_gum; then
    rest=${2//?/& / }; rest=${rest% / }
    while :; do
      read -r -p "$1 ($rest, then Enter): " k </dev/tty >&2 || exit 130
      case ${k,,} in ?) [[ $2 != *"${k,,}"* ]] || { UI_KEY=${k,,}; return 0; };; esac
      ui_warn "type one of $rest, or press Ctrl-C to stop"
    done
  fi
  old=$(stty -g </dev/tty)
  while :; do
    printf '%s ' "$1" >&2
    stty intr undef -icanon -echo min 1 time 0 </dev/tty   # Ctrl-C is a key here; nothing is echoed
    while :; do
      IFS= read -rsn1 k </dev/tty || { stty "$old" </dev/tty; on_stop; }
      case $k in
        $'\e') rest=; IFS= read -rsn8 -t 0.1 rest </dev/tty || true; [ -n "$rest" ] || break;;   # longer: an arrow or function key
        $'\003') break;;
        ?) [[ $2 != *"${k,,}"* ]] || { UI_KEY=${k,,}; break; };;
      esac
    done
    stty "$old" </dev/tty; echo "$UI_KEY" >&2
    [ -z "$UI_KEY" ] || return 0
    ! ui_quit || on_stop
  done
}
# ui_confirm_match ANSWER EXPECTED : the text itself; for a disk that is directly /dev/<name> also the bare <name>
ui_confirm_match() { [ "$1" = "$2" ] && return 0; case $1 in ''|*/*) return 1;; esac; [ "/dev/$1" = "$2" ]; }
# ui_typed_confirm "Type EXPECTED to continue" EXPECTED : asked again after a typo
ui_typed_confirm() {
  local v; while :; do v=$(ui_input "$1" "") || return 1; ui_confirm_match "$v" "$2" && return 0; ui_warn "that was '$v', expected exactly '$2' (Esc stops)"; done
}
# ui_progress "Title" cmd... : runs the command in the background (output -> log) and shows live progress: in full-screen mode the last
# UI_TAIL (default 6) log lines under a spinner title, otherwise one status line (and a heartbeat log line without a tty).
# Ctrl-C twice within 5 s stops the installation; every other key is swallowed. UI_SOFT=1: return the command's rc instead of aborting,
# and end a download that got no data for UI_STALL seconds (xbps itself waits forever when the network disappears).
ui_progress() {
  local title=$1; shift; log "+ $*"; local rc=0 last n=0 sp='|/-\' t=${UI_TAIL:-6} i w key armed=-9 note= size=0 now since=$SECONDS
  job_start "$@"
  if [ "$UI_TTY" = 1 ] && [ "${UI_FULL:-0}" = 1 ] && [ "$t" -gt 0 ]; then
    w=$(( $(stty size 2>/dev/null </dev/tty | cut -d' ' -f2) - 4 )); [ "$w" -gt 10 ] || w=70
    for i in $(seq 0 "$t"); do echo >&2; done      # reserve title + t lines
    while kill -0 "$JOB" 2>/dev/null; do
      ! medium_gone || { job_kill; rc=1; break; }
      note=; now=$(stat -c %s "$LOG"); [ "$now" = "$size" ] || { size=$now; since=$SECONDS; }
      if [ "${UI_SOFT:-0}" = 1 ] && [ $((SECONDS-since)) -ge 15 ] && tail -n 1 "$LOG" | tr '\r' '\n' | tail -n 1 | grep -Eq 'ETA:|avg rate:|Updating|Downloading' ; then
        note="${C_Y}   no data for $((SECONDS-since)) s: is the network up?$C_0"
        [ $((SECONDS-since)) -lt "${UI_STALL:-60}" ] || { log "download stalled for $((SECONDS-since)) s: ending it"; job_kill; rc=1; break; }
      fi
      [ $((SECONDS-armed)) -le 5 ] && note="${C_Y}   press Ctrl-C again to STOP the installation$C_0"
      n=$(( (n+1) % 4 )); printf '\e[%dA\r\e[K %s %s%s\n' $((t+1)) "${sp:$n:1}" "$title" "$note" >&2
      tail -n "$t" "$LOG" 2>/dev/null | tr -d '\r' | tr -c '[:print:]\n' ' ' | cut -c1-"$w" | { for ((i=0;i<t;i++)); do IFS= read -r last || last=; printf '\r\e[K   %s%s%s\n' "$C_0" "$last" "$C_0" >&2; done; }
      key=; IFS= read -rsn1 -t 0.5 key </dev/tty || true
      [ -z "$key" ] || [ "$key" = $'\003' ] || ui_flush
      if [ "$key" = $'\003' ]; then [ $((SECONDS-armed)) -le 5 ] && on_stop; armed=$SECONDS; fi
    done
  elif [ "$UI_TTY" = 1 ]; then
    while kill -0 "$JOB" 2>/dev/null; do
      last=$(tail -n1 "$LOG" 2>/dev/null | tr -d '\r' | cut -c1-70); n=$(( (n+1) % 4 ))
      printf '\r\e[K %s %s  %s' "${sp:$n:1}" "$title" "$last" >&2; sleep 0.5; done
    printf '\r\e[K' >&2
  else
    n=0; while kill -0 "$JOB" 2>/dev/null; do sleep 1; n=$((n+1)); [ $((n%15)) != 0 ] || log "(still running: $title)"; done
  fi
  [ -z "$JOB" ] || wait "$JOB" || rc=$?
  JOB=
  [ $rc -eq 0 ] || { log "rc=$rc: $*"; [ "${UI_SOFT:-0}" != 1 ] || return $rc; die "$title failed (rc=$rc). See $LOG"; }
}
# ui_review TEXT : the plan. Short -> boxed; longer than the screen -> pager (q closes), so it never scrolls off a 24-row console.
ui_review() {
  local rows text; rows=$(stty size 2>/dev/null </dev/tty | cut -d" " -f1 || true); rows=${rows:-24}
  text=$(ui_wrap $(($(ui_cols) - 10)) <<<"$1")   # neither the box nor the pager wraps: the end of a long line would be lost
  if [ "${UI_FULL:-0}" = 1 ] && [ "$(wc -l <<<"$text")" -gt $((rows-8)) ]; then
    if ui_gum; then printf '%s\n' "$text" | gum pager --no-soft-wrap >&2; else printf '%s\n' "$text" | less -R -P 'Review - arrows scroll, q continues' >&2; fi
    ui_info "(plan viewed; it is saved to $PLAN_FILE)"
  else ui_box "$text"; fi
}
ui_gum_filter() { printf '%s\n' "$3" | gum filter --header "$1" --placeholder "$2" --height 12; }
# ui_filter "Label" default < items on stdin : searchable list (gum filter) or, as a plain prompt, a name or a part of one (the matches
# are listed); the default is the first row (= plain Enter), and an answer that is not in the list is asked again
ui_filter() {
  local label=$1 def=${2:-} v items hits n; items=$(cat)
  ! grep -qxF -- "$def" <<<"$items" || items=$def$'\n'$(grep -vxF -- "$def" <<<"$items" || true)
  while :; do
    if ui_gum; then v=$(ui_ask ui_gum_filter "$label" "type to search" "$items") || exit 130
    else v=$(ui_input "$label - type the name, or part of a name to search" "$def") || exit 130; fi
    ! grep -qxF -- "${v:-?}" <<<"$items" || break
    hits=$(grep -iF -- "$v" <<<"$items" || true)
    if [ -z "$v" ] || [ -z "$hits" ]; then ui_warn "nothing in the list contains '$v'; try again"; continue; fi
    n=$(grep -c . <<<"$hits"); head -n 30 <<<"$hits" | tr '\n' ' ' | fold -s -w 76 >&2; echo >&2
    [ "$n" -le 30 ] || ui_info "... $((n - 30)) more: type more of the name"
    ui_info "Type one of these names exactly."
  done
  printf '%s' "$v"
}
