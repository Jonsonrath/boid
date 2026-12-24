# Add deno completions to search path
# void-iso: was a hardcoded home; the deno package installs its completions system-wide,
# this directory is kept for user-installed completions.
if [[ ":$FPATH:" != *":$HOME/.zsh/completions:"* ]]; then export FPATH="$HOME/.zsh/completions:$FPATH"; fi
# Enable Powerlevel10k instant prompt. Should stay close to the top of ~/.zshrc.
# Initialization code that may require console input (password prompts, [y/n]
# confirmations, etc.) must go above this block; everything else may go below.

# void-iso: quiet instant prompt (was also there to avoid a double fastfetch with Ryoku; Ryoku is gone).
typeset -g POWERLEVEL9K_INSTANT_PROMPT=quiet

if [[ -r "${XDG_CACHE_HOME:-$HOME/.cache}/p10k-instant-prompt-${(%):-%n}.zsh" ]]; then
  source "${XDG_CACHE_HOME:-$HOME/.cache}/p10k-instant-prompt-${(%):-%n}.zsh"
fi


### Added by Zinit's installer
# void-iso: offline-safe. Until a start has loaded every plugin (marker file below) GitHub is probed first (curl, 4 s). Without a network (no Wi-Fi yet at
# the first login) the shell starts silently without zinit and the plugins and `zinit` is a no-op; the first start with a network clones zinit and the
# plugins. Once complete, zinit is loaded without any network check.
_zi=$HOME/.local/share/zinit; _zi_net=1
[[ -e $_zi/.void-iso-complete ]] || command curl -fsI --max-time 4 -o /dev/null https://github.com 2>/dev/null || _zi_net=0
if (( _zi_net )) && [[ ! -f $_zi/zinit.git/zinit.zsh ]]; then
    print -P "%F{33} %F{220}Installing %F{33}ZDHARMA-CONTINUUM%F{220} Initiative Plugin Manager (%F{33}zdharma-continuum/zinit%F{220})…%f"
    command mkdir -p "$_zi" && command chmod g-rwX "$_zi"
    command git clone https://github.com/zdharma-continuum/zinit "$_zi/zinit.git" && \
        print -P "%F{33} %F{34}Installation successful.%f%b" || \
        print -P "%F{160} The clone has failed.%f%b"
fi

if (( _zi_net )) && [[ -f $_zi/zinit.git/zinit.zsh ]]; then
    source "$_zi/zinit.git/zinit.zsh"
    autoload -Uz _zinit
    (( ${+_comps} )) && _comps[zinit]=_zinit
else
    zinit() { :; }   # offline (or not installed yet): no plugins until the next start with a network
fi
### End of Zinit's installer chunk
#
#
zinit light zsh-users/zsh-autosuggestions

zinit light zsh-users/zsh-completions

zinit light marlonrichert/zsh-autocomplete

#CTRL R to search
# void-iso: no `zinit light junegunn/fzf` (the repo has no zsh files: zinit printed "compile plugin hook returned with 1"); the fzf package provides
# the key bindings, loaded by `eval "$(fzf --zsh)"` further down.

zinit light fdellwing/zsh-bat

zinit light ajeetdsouza/zoxide

zinit ice depth=1; zinit light romkatv/powerlevel10k



#add new ones here

# void-iso: eza comes from the Void package (with its zsh completions). `zinit light eza-community/eza` cloned the whole Rust repo, which has
# no zsh files, and printed "zinit-compile-plugin-hook hook returned with 1" at the first start.
alias ls="eza --icons auto"
alias lst="eza --icons auto --tree "
command -v zoxide >/dev/null 2>&1 && alias cd="z"   # z is defined by `zoxide init` below
zinit light Aloxaf/fzf-tab



#functions
# rando: randomise the Wi-Fi MAC address, get a new DHCP lease and set a random hostname.
# void-iso: adapted for Void (runit, NetworkManager + iwd, no systemd/hostnamectl):
#   - Wi-Fi interface is detected (was hardcoded wlp192s0), override with -i
#   - NetworkManager is told to drop/re-establish the connection so a fresh DHCP lease is requested
#     with the new MAC and the new hostname
#   - hostname is set with hostname(1) + /etc/hostname (was hostnamectl)
#   - the interface is brought back up even if macchanger fails (it was left down before)
#   usage: rando [-k|--keep-hostname] [-n|--hostname <name>] [-i|--iface <iface>]
rando() {
    local keep_hostname=false custom_hostname="" iface="" d new_hostname

    while (( $# )); do
        case "$1" in
            -k|--keep-hostname) keep_hostname=true; shift ;;
            -n|--hostname)      custom_hostname="$2"; shift 2 ;;
            -i|--iface)         iface="$2"; shift 2 ;;
            *) echo "Usage: rando [-k|--keep-hostname] [-n|--hostname <name>] [-i|--iface <iface>]"; return 1 ;;
        esac
    done

    if [[ -z $iface ]]; then
        iface="$(nmcli -t -f DEVICE,TYPE device 2>/dev/null | awk -F: '$2=="wifi"{print $1; exit}')"
    fi
    if [[ -z $iface ]]; then
        for d in /sys/class/net/*(N); do [[ -d $d/wireless ]] && { iface=${d:t}; break; }; done
    fi
    [[ -n $iface ]] || { echo "rando: no Wi-Fi interface found (use -i <iface>)" >&2; return 1; }

    if [[ -n $custom_hostname && ! $custom_hostname =~ '^[A-Za-z0-9][A-Za-z0-9-]{0,62}$' ]]; then
        echo "rando: invalid hostname: $custom_hostname" >&2; return 1
    fi
    local c
    for c in sudo ip macchanger; do
        command -v $c >/dev/null 2>&1 || { echo "rando: '$c' not found" >&2; return 1; }
    done
    $keep_hostname || command -v openssl >/dev/null 2>&1 || [[ -n $custom_hostname ]] \
        || { echo "rando: 'openssl' not found (or pass -n <name>)" >&2; return 1; }

    sudo -v || return 1

    echo "Randomizing $iface MAC address..."
    # keep NetworkManager from re-associating while the link is down
    command -v nmcli >/dev/null 2>&1 && sudo nmcli device disconnect "$iface" >/dev/null 2>&1
    sudo ip link set "$iface" down || return 1
    if ! sudo macchanger -r "$iface"; then
        sudo ip link set "$iface" up
        command -v nmcli >/dev/null 2>&1 && sudo nmcli device connect "$iface" >/dev/null 2>&1
        return 1
    fi
    sudo ip link set "$iface" up

    if $keep_hostname; then
        echo "Keeping hostname: $(hostname)"
    else
        new_hostname="${custom_hostname:-$(openssl rand -hex 8)}"
        echo "Changing hostname to: $new_hostname"
        sudo hostname "$new_hostname" || return 1
        print -r -- "$new_hostname" | sudo tee /etc/hostname >/dev/null
        # refresh zsh's own idea of the hostname (prompt)
        HOST="$new_hostname"; HOSTNAME="$new_hostname"
    fi

    # reconnect: NetworkManager requests a new DHCP lease using the new MAC and hostname
    if command -v nmcli >/dev/null 2>&1; then
        echo "Reconnecting $iface (new DHCP lease)..."
        sudo nmcli device connect "$iface" >/dev/null 2>&1 || echo "rando: could not reconnect $iface automatically (use the Noctalia network panel)" >&2
    fi

    echo
    echo "New MAC:"
    ip link show "$iface" | grep -oE 'link/ether [0-9a-f:]+' | awk '{print $2}'

    echo "New hostname:"
    hostname
}





zinit light zsh-users/zsh-syntax-highlighting




export _ZO_DOCTOR=0

eval "$(zoxide init zsh)"


# To customize prompt, run `p10k configure` or edit ~/.p10k.zsh.
[[ ! -f ~/.p10k.zsh ]] || source ~/.p10k.zsh




# ALIAS ZONE
alias ll="command ls -a"
alias ga="git add -A"
alias gc="git commit -m"
alias gp="git push"


alias cat="bat"

alias zexec="exec zsh"

alias u="source ~/.zshrc"
alias v="nvim"


zinit light djui/alias-tips
#source every .zsh

for f in ~/zshrc-conf/*.zsh(N); do source "$f"; done

# void-iso: re-added what ryoku.zsh used to provide for tools that stay (mise, fzf key bindings).
command -v mise >/dev/null 2>&1 && eval "$(mise activate zsh)"
command -v fzf >/dev/null 2>&1 && eval "$(fzf --zsh)"


# Dynamic System Paths
# void-iso: wallpapers ship in /usr/share/backgrounds/void-iso, ~/Pictures/Wallpapers links to them.
# SCRIPT_DIR (~/.config/hypr/scripts) dropped: Hyprland leftover.
export WALLPAPER_DIR="$HOME/Pictures/Wallpapers"

# void-iso: single ~/.local/bin entry (was repeated 4x incl. the Codex installer block).
# `npm config get prefix` (slow, ran on every shell) is replaced by a fixed user prefix so that
# `npm i -g` (e.g. Claude Code npm fallback) works without root and lands in ~/.local/bin.
export NPM_CONFIG_PREFIX="$HOME/.local"
export PATH="$HOME/.local/bin:$HOME/.spicetify:$PATH"
# dropped: /usr/local/cuda/bin (NVIDIA is future work), /var/lib/snapd/snap/bin (no snap on Void)

# Allow # comments in interactive shell
setopt interactivecomments
eval "$(direnv hook zsh)"
# dropped: Ryoku (ryoku.zsh) and ~/.deno/env (deno is an xbps package; completions are installed system-wide)

# void-iso: all plugins cloned (the last `zinit light` above is djui/alias-tips) -> stop probing the network at every start
[[ -d $HOME/.local/share/zinit/plugins/djui---alias-tips ]] && : > $HOME/.local/share/zinit/.void-iso-complete
