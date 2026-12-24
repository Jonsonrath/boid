#!/bin/bash
# check-updates.sh : which packages in pkgs/srcpkgs have a newer upstream version? Prints a table, changes nothing.
# Exit: 0 nothing newer, 1 something is newer, 2 a lookup failed (and nothing is newer).
# Needs bash, git, curl and sort -V; no builder machine, no login.
set -uo pipefail
SRCPKGS=${SRCPKGS:-$(cd "$(dirname "$0")/.." && pwd)/pkgs/srcpkgs}
DOTNET_META=https://builds.dotnet.microsoft.com/dotnet/release-metadata
declare -A TAGS
newer_found=0 failed=0

# line 1: version, then one distfiles address per line. bash expands the template's own variables.
read_template() {
	env -i PATH="$PATH" bash --norc --noprofile -c '
		set -f; XBPS_TARGET_LIBC=glibc; . "$1" >/dev/null || exit 1
		printf "%s\n" "$version"; for u in $distfiles; do printf "%s\n" "${u%%>*}"; done' _ "$1"
}

# tags of a GitHub repository into TAGS[owner/repo]. git, not the API: no hourly limit. No user config, so no
# stored login and no address rewriting.
load_tags() {
	[ -n "${TAGS[$1]+x}" ] && return
	TAGS[$1]=$(GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 \
		git -c credential.helper= ls-remote --tags --refs "https://github.com/$1" | sed 's|.*refs/tags/||')
}

# newest tag shaped like ours (same prefix, numbers and dots only): leaves out rc, beta and other platforms' tags
newest_tag() {
	local prefix=${2%%[0-9]*}
	grep -E "^${prefix//./\\.}[0-9]+(\.[0-9]+)*\$" <<<"$1" | sort -V | tail -n 1
}

is_newer() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n 1)" = "$2" ]; }

row() { printf '%-42s | %-12s | %-13s | %s\n' "$@"; }

report() { # name ours newest link
	if [ -z "$3" ]; then row "$1" "$2" "lookup failed" "$4"; failed=1; return; fi
	row "$1" "$2" "$3" "$4"
	if is_newer "$2" "$3"; then newer_found=1; fi
}

github_row() { # name owner/repo tag
	load_tags "$2"
	local new; new=$(newest_tag "${TAGS[$2]}" "$3")
	report "$1" "${3#v}" "${new#v}" "https://github.com/$2/releases"
}

row package ours newest link
for t in "$SRCPKGS"/*/template; do
	d=${t%/template}; pkg=${d##*/}
	[ -L "$d" ] && continue # a subpackage is a link to its main package
	if ! info=$(read_template "$t"); then row "$pkg" "?" "lookup failed" "$t"; failed=1; continue; fi
	mapfile -t lines <<<"$info"
	version=${lines[0]} urls=("${lines[@]:1}") sources=()
	for url in "${urls[@]}"; do
		if [[ $url =~ ^https://github\.com/([^/]+/[^/]+)/(releases/download|archive/refs/tags|archive)/(.+)$ ]]; then
			repo=${BASH_REMATCH[1]} rest=${BASH_REMATCH[3]}
			if [ "${BASH_REMATCH[2]}" = releases/download ]; then tag=${rest%%/*}; else tag=${rest%.tar.gz}; fi
			# a commit instead of a tag has no "newer" to compare with
			[[ $tag =~ ^v?[0-9]+(\.[0-9]+)+$ ]] && sources+=("$repo $tag")
		elif [[ $url == https://builds.dotnet.microsoft.com/dotnet/Sdk/* ]]; then
			channel=$(cut -d. -f1,2 <<<"$version")
			new=$(curl -q -fsSL --proto =https --max-time 60 -A boid-check-updates "$DOTNET_META/$channel/releases.json" |
				sed -n 's/.*"latest-sdk": *"\([0-9.]*\)".*/\1/p' | head -n 1)
			report "$pkg" "$version" "$new" "https://dotnet.microsoft.com/download/dotnet/$channel"
			sources+=("dotnet")
		fi
	done
	if [ ${#sources[@]} -eq 0 ]; then row "$pkg" "$version" "check by hand" "${urls[0]:-no distfiles}"; continue; fi
	for s in "${sources[@]}"; do
		[ "$s" = dotnet ] && continue
		read -r repo tag <<<"$s"
		name=$pkg; [ ${#sources[@]} -gt 1 ] && name=$pkg/${repo#*/}
		github_row "$name" "$repo" "$tag"
	done
done
[ $newer_found = 1 ] && exit 1
[ $failed = 1 ] && exit 2
exit 0
