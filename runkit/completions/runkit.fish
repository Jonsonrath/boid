# fish completion for runkit(1)
# No command takes the name of an existing service, so no service names are offered:
# `new` refuses a name that exists.

# The words before the cursor from the command on, without the global options and their values.
function __runkit_words
    set -l tokens (commandline -opc)
    set -e tokens[1]
    while set -q tokens[1]
        switch $tokens[1]
            case --root --config --escalate --void-packages
                set -e tokens[1]
                set -q tokens[1]; and set -e tokens[1]
            case '-*'
                set -e tokens[1]
            case '*'
                printf '%s\n' $tokens
                return
        end
    end
end

function __runkit_no_command
    set -l words (__runkit_words)
    test (count $words) -eq 0
end

function __runkit_command
    set -l words (__runkit_words)
    test (count $words) -gt 0; and contains -- $words[1] $argv
end

function __runkit_not_new
    not __runkit_command new
end

# The words of the command line that `new NAME` is to run, before the cursor.
function __runkit_new_rest
    set -l words (__runkit_words)
    set -e words[1..2]
    test "$words[1]" = --no-log; and set -e words[1]
    test "$words[1]" = --; and set -e words[1]
    # printf would print an empty line for no words
    set -q words[1]; and printf '%s\n' $words
end

# After `new NAME`: the command and its own arguments.
function __runkit_new_complete
    set -l words (__runkit_words)
    test (count $words) -ge 2; or return
    set -l current (commandline -ct)
    if test (count $words) -eq 2; and string match -q -- '-*' $current
        echo --no-log
        return
    end
    set -l rest (__runkit_new_rest)
    complete -C (string join ' ' -- (string escape -- $rest) "$current")
end

complete -c runkit -f
complete -c runkit -n __runkit_no_command -a list -d 'Print every service and its state'
complete -c runkit -n __runkit_no_command -a doctor -d 'Print the services that need attention'
complete -c runkit -n __runkit_no_command -a boot -d 'Draw when each service started after boot'
complete -c runkit -n __runkit_no_command -a new -d 'Create a user service'
complete -c runkit -n '__runkit_command list doctor' -l json -d 'Print JSON'
complete -c runkit -n __runkit_not_new -l root -x -a '(__fish_complete_directories)' -d 'Filesystem root (testing)'
complete -c runkit -n __runkit_not_new -l config -r -F -d 'Config file'
complete -c runkit -n __runkit_not_new -l escalate -x -a 'sudo doas pkexec' -d 'Privilege escalator'
complete -c runkit -n __runkit_not_new -l void-packages -x -a '(__fish_complete_directories)' -d 'void-packages checkout'
complete -c runkit -n __runkit_not_new -s h -l help -d 'Show the help'
complete -c runkit -n __runkit_not_new -s V -l version -d 'Show the version'
complete -c runkit -n '__runkit_command new' -x -a '(__runkit_new_complete)'
