#!/bin/sh
# Host side of the Void integration tests. Opt-in: needs podman and
# network (xbps mirrors, crates.io). Usage: tests/void/run.sh [glibc|musl ...]   (default: both)
#
# Each libc gets a throwaway `podman run --rm` container. The repo is mounted read-only; the only
# host path written is target/void-it/<libc>/ (cargo cache and build output). Nothing else on the
# host is touched, and no host service or system file is involved.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo=$(CDPATH= cd -- "$here/../.." && pwd)
[ "$#" -gt 0 ] || set -- glibc musl

rc=0
for libc in "$@"; do
	case "$libc" in
	glibc | musl) ;;
	*) echo "unknown libc: $libc (use glibc or musl)" >&2; exit 2 ;;
	esac
	cache="$repo/target/void-it/$libc"
	mkdir -p "$cache"
	echo "=== void-$libc ==="
	if podman run --rm --pull=missing --security-opt label=disable --cap-add SYS_ADMIN \
		-v "$repo:/src:ro" -v "$cache:/cache" \
		-e RUNKIT_VOID_LIBC="$libc" \
		"ghcr.io/void-linux/void-$libc-full:latest" \
		/bin/sh /src/tests/void/container.sh; then
		echo "=== void-$libc: PASS ==="
	else
		echo "=== void-$libc: FAIL ===" >&2
		rc=1
	fi
done
exit "$rc"
