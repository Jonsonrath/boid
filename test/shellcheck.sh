#!/bin/bash
# Usage: test/shellcheck.sh [options]. Runs shellcheck over every tracked shell script of the project: *.sh, a shell
# shebang or a "# shellcheck shell=" line. Severity: warning and up.
# CI and local runs use the same version; without a matching shellcheck on PATH:
#   docker run --rm -v "$PWD:/mnt" -w /mnt --entrypoint sh koalaman/shellcheck-alpine:v0.12.0 -c 'apk add -q bash git && git config --global --add safe.directory /mnt && test/shellcheck.sh'
set -euo pipefail
cd "$(dirname "$0")/.."
files=()
while IFS= read -r -d '' f; do
  # runkit and boid are being changed elsewhere (CONTRIBUTING.md): not checked yet
  case $f in runkit/*|pkgs/srcpkgs/runkit/*|test/runkit-*|test/boid-*) continue ;; esac
  [ -f "$f" ] && [ ! -L "$f" ] || continue
  first=; IFS= read -r first < "$f" 2>/dev/null || true
  if [[ $f == *.sh || $first =~ ^'#!'.*[/[:blank:]](ba|da)?sh([[:blank:]]|$) ]] || grep -qI '^# shellcheck shell=' "$f"; then files+=("$f"); fi
done < <(git ls-files -z)
[ ${#files[@]} -gt 0 ] || { echo "no shell scripts found" >&2; exit 1; }
echo "shellcheck: ${#files[@]} files"
shellcheck -S warning "$@" "${files[@]}"
