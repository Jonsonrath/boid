# bash completion for runkit(1)
# No command takes the name of an existing service, so no service names are offered:
# `new` refuses a name that exists.

_runkit() {
    local cur=${COMP_WORDS[COMP_CWORD]} prev=${COMP_WORDS[COMP_CWORD - 1]}
    local cmd='' at=0 i start words
    local opts='--root --config --escalate --void-packages --help --version'
    COMPREPLY=()
    # bash splits --flag=VALUE at the "="
    [[ $cur == = ]] && cur=''
    [[ $prev == = ]] && prev=${COMP_WORDS[COMP_CWORD - 2]}

    # the command: the first word that is neither an option nor the value of one
    for ((i = 1; i < COMP_CWORD; i++)); do
        case ${COMP_WORDS[i]} in
            --root | --config | --escalate | --void-packages)
                [[ ${COMP_WORDS[i + 1]} == = ]] && ((i += 1))
                ((i += 1))
                ;;
            -*) ;;
            *)
                cmd=${COMP_WORDS[i]} at=$i
                break
                ;;
        esac
    done

    if [[ $cmd == new ]]; then
        ((COMP_CWORD == at + 1)) && return # the name of the new service
        start=$((at + 2))
        ((start < COMP_CWORD)) && [[ ${COMP_WORDS[start]} == --no-log ]] && ((start += 1))
        ((start < COMP_CWORD)) && [[ ${COMP_WORDS[start]} == -- ]] && ((start += 1))
        if ((COMP_CWORD == start)); then
            if [[ $cur == -* ]]; then
                mapfile -t COMPREPLY < <(compgen -W '--no-log' -- "$cur")
            else
                mapfile -t COMPREPLY < <(compgen -c -- "$cur")
            fi
        elif ((COMP_CWORD > start)); then
            # the arguments are the command's own; bash-completion knows how to hand them over
            if declare -F _command_offset >/dev/null; then
                _command_offset "$start"
            else
                compopt -o filenames 2>/dev/null
                mapfile -t COMPREPLY < <(compgen -f -- "$cur")
            fi
        fi
        return
    fi

    case $prev in
        --escalate)
            mapfile -t COMPREPLY < <(compgen -W 'sudo doas pkexec' -- "$cur")
            return
            ;;
        --root | --void-packages)
            compopt -o filenames 2>/dev/null
            mapfile -t COMPREPLY < <(compgen -d -- "$cur")
            return
            ;;
        --config)
            compopt -o filenames 2>/dev/null
            mapfile -t COMPREPLY < <(compgen -f -- "$cur")
            return
            ;;
    esac

    case $cmd in
        '') words='list doctor boot new' ;;
        list | doctor) words='--json' ;;
        *) words='' ;;
    esac
    [[ $cur == -* ]] && words="$words $opts"
    mapfile -t COMPREPLY < <(compgen -W "$words" -- "$cur")
}

complete -F _runkit runkit
