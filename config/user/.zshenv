
# ~/.local/bin (user scripts, Claude Code, pipx, uv tools)
case ":${PATH}:" in *:"$HOME/.local/bin":*) ;; *) export PATH="$HOME/.local/bin:$PATH" ;; esac
