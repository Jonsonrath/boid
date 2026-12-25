#!/bin/bash
# check-sources.sh : can everything the build downloads still be fetched? Every distfiles address of pkgs/srcpkgs, the
# base ISO and the pinned commits of builder/pins.env. Asks for headers only; prints a table.
# Exit: 0 everything there, 1 something is missing. Needs bash, git and curl; no builder machine, no login.
set -uo pipefail
R=$(cd "$(dirname "$0")/.." && pwd)
SRCPKGS=${SRCPKGS:-$R/pkgs/srcpkgs}
PINS=${PINS:-$R/builder/pins.env}
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
missing=0

# one distfiles address per line. bash expands the template's own variables.
read_template() {
	env -i PATH="$PATH" bash --norc --noprofile -c '
		set -f; XBPS_TARGET_LIBC=glibc; . "$1" >/dev/null || exit 1
		for u in $distfiles; do printf "%s\n" "${u%%>*}"; done' _ "$1"
}

http_code() {
	curl -q -sSL --proto =https,http --retry 2 --max-time 60 -A boid-check-sources -o /dev/null -w '%{http_code}' "$@" 2>/dev/null
}

row() { printf '%-7s | %-24s | %s\n' "$@"; }
result() { # state what address
	row "$@"
	case $1 in ok) ;; *) missing=1 ;; esac
}

check_url() { # what url
	local code; code=$(http_code -I "$2")
	# some servers refuse HEAD: ask for the first byte instead. The size limit covers a server that ignores that.
	[ "$code" = 200 ] || code=$(http_code -r 0-0 --max-filesize 1000000 "$2")
	case $code in 200 | 206) result ok "$1" "$2" ;; *) result "$code" "$1" "$2" ;; esac
}

# fetches the commit object alone, so this is what the build will be able to fetch
check_commit() { # what url commit
	local d=$T/$1
	if git init -q --bare "$d" && GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 \
		git -C "$d" -c credential.helper= fetch -q --depth=1 --filter=tree:0 "$2" "$3" 2>/dev/null; then
		result ok "$1" "$2 @ $3"
	else
		result MISSING "$1" "$2 @ $3"
	fi
}

row state what address
count=0
for t in "$SRCPKGS"/*/template; do
	d=${t%/template}; pkg=${d##*/}
	[ -L "$d" ] && continue # a subpackage is a link to its main package
	count=$((count + 1))
	if ! urls=$(read_template "$t"); then result BROKEN "$pkg" "$t"; continue; fi
	while IFS= read -r url; do
		[ -n "$url" ] && check_url "$pkg" "$url"
	done <<<"$urls"
done
[ $count -gt 0 ] || { echo "no templates in $SRCPKGS" >&2; exit 1; }

# shellcheck source=pins.env
. "$PINS" || exit 1
check_url "base ISO" "${BASE_ISO_URL:?}"
check_commit void-packages "${VOID_PACKAGES_URL:?}" "${VOID_PACKAGES_REF:?}"
check_commit void-mklive "${VOID_MKLIVE_URL:?}" "${VOID_MKLIVE_REF:?}"
exit $missing
