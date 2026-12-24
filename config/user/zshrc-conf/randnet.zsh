# void-iso: randnet was a second, OpenRC-flavoured copy of rando (wlan0 hardcoded, rc-service).
# Both now share one Void implementation: see rando() in ~/.zshrc. Same flags as before:
#   randnet [-k|--keep-hostname] [-n|--hostname <name>]
randnet() {
  rando "$@"
}
