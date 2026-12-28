# Add deno completions to search path
# the deno package installs its completions system-wide; this directory is for your own completions
if [[ ":$FPATH:" != *":$HOME/.zsh/completions:"* ]]; then export FPATH="$HOME/.zsh/completions:$FPATH"; fi
# Enable Powerlevel10k instant prompt. Should stay close to the top of ~/.zshrc.
# Initialization code that may require console input (password prompts, [y/n]
# confirmations, etc.) must go above this block; everything else may go below.

# quiet instant prompt
typeset -g POWERLEVEL9K_INSTANT_PROMPT=quiet

if [[ -r "${XDG_CACHE_HOME:-$HOME/.cache}/p10k-instant-prompt-${(%):-%n}.zsh" ]]; then
  source "${XDG_CACHE_HOME:-$HOME/.cache}/p10k-instant-prompt-${(%):-%n}.zsh"
fi


# history, kept over terminals and restarts; a command that starts with a space is not saved
HISTFILE=${XDG_STATE_HOME:-$HOME/.local/state}/zsh/history HISTSIZE=50000 SAVEHIST=50000
[[ -d ${HISTFILE:h} ]] || command mkdir -p -m 700 ${HISTFILE:h}
setopt share_history hist_ignore_dups hist_ignore_space

# plugins come from xbps packages (zsh-autosuggestions, zsh-syntax-highlighting, zsh-completions, void-iso-zsh-plugins), so the first
# start needs no network. zsh-completions installs into /usr/share/zsh/site-functions, which is already in $fpath.
_zp=/usr/share/zsh/plugins
# load an installed plugin file, stay quiet when its package was removed
_plugin() { [[ -r $_zp/$1 ]] && source "$_zp/$1"; }

_plugin zsh-autosuggestions/zsh-autosuggestions.plugin.zsh
# the default, colour 8 of the wallpaper theme, was 3:1 on the background; 246 is 4.5:1 and more
ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=246'

# zsh-autocomplete keeps its recent-directories file here and does not create the directory
[[ -d ${XDG_DATA_HOME:-$HOME/.local/share}/zsh ]] || command mkdir -p ${XDG_DATA_HOME:-$HOME/.local/share}/zsh
_plugin zsh-autocomplete/zsh-autocomplete.plugin.zsh

#CTRL R to search
# the fzf package provides the key bindings, loaded by `eval "$(fzf --zsh)"` further down.

_plugin zsh-bat/zsh-bat.plugin.zsh

# zoxide is set up by `zoxide init` further down

_plugin powerlevel10k/powerlevel10k.zsh-theme

# your own plugins: put a *.zsh file into ~/zshrc-conf/ (loaded further down)

alias ls="eza --icons auto"
alias lst="eza --icons auto --tree "
command -v zoxide >/dev/null 2>&1 && alias cd="z"   # z is defined by `zoxide init` below
_plugin fzf-tab/fzf-tab.plugin.zsh



#functions
# rando: randomise the Wi-Fi MAC address, get a new DHCP lease and set a random hostname.
# For Void (runit, NetworkManager + iwd, no hostnamectl):
#   - Wi-Fi interface is detected, override with -i
#   - NetworkManager is told to drop/re-establish the connection so a fresh DHCP lease is requested
#     with the new MAC and the new hostname
#   - hostname is set with hostname(1) + /etc/hostname
#   - the interface is brought back up even if macchanger fails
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





_plugin zsh-syntax-highlighting/zsh-syntax-highlighting.plugin.zsh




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


# replaces djui/alias-tips (it has no licence, so it cannot be packaged): same reminder when an alias exists
_plugin you-should-use/you-should-use.plugin.zsh
unfunction _plugin; unset _zp

# A zinit you installed yourself keeps working: `zinit light ...` lines in ~/zshrc-conf/*.zsh are honoured.
[[ -r $HOME/.local/share/zinit/zinit.git/zinit.zsh ]] && source "$HOME/.local/share/zinit/zinit.git/zinit.zsh"

#source every .zsh

for f in ~/zshrc-conf/*.zsh(N); do source "$f"; done

# mise and the fzf key bindings
command -v mise >/dev/null 2>&1 && eval "$(mise activate zsh)"
# (only with a terminal: without one `zsh -i -c ...` prints "can't change option: zle")
[[ -t 0 ]] && command -v fzf >/dev/null 2>&1 && eval "$(fzf --zsh)"


# Dynamic System Paths
# wallpapers ship in /usr/share/backgrounds/void-iso, ~/Pictures/Wallpapers links to them
export WALLPAPER_DIR="$HOME/Pictures/Wallpapers"

# a fixed npm user prefix (`npm config get prefix` is slow), so that `npm i -g` works without root and lands in ~/.local/bin
export NPM_CONFIG_PREFIX="$HOME/.local"
export PATH="$HOME/.local/bin:$HOME/.spicetify:$PATH"

# Allow # comments in interactive shell
setopt interactivecomments
eval "$(direnv hook zsh)"
