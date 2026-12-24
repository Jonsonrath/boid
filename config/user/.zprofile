
# ~/.local/bin (also set in .zshenv; kept for login shells that reset PATH)
case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) export PATH="$HOME/.local/bin:$PATH" ;; esac
