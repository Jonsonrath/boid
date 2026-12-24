#!/bin/bash
# Unit test of test/doclinks.py (relative links and anchors) on a made-up repository. No network, no VM, no root.
set -uo pipefail; S=$(dirname "$(readlink -f "$0")")/doclinks.py; fail=0
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
ok() { [ "$1" = "$2" ] && echo "PASS $3" || { echo "FAIL $3 (got '$1' want '$2')"; fail=1; }; }
# doc <text>: docs/a.md becomes that; the run's exit code and the reported targets
run() {
	printf '%s\n' "$1" >"$T/docs/a.md"; git -C "$T" add -A
	out=$(python3 -I "$S" "$T"); got="$? $(sed -n 's/^FAIL [^:]*: \([^ ]*\) .*/\1/p' <<<"$out" | tr '\n' ' ')"
}
git init -q "$T"; mkdir "$T/docs"
# shellcheck disable=SC2016 # backticks are Markdown here
printf '# Top\n## The `runkit` tool, and more!\n## Twice\n## Twice\n## What `boid <name>` does\n```\n# not a heading\n```\n' >"$T/docs/b.md"

run '[1](b.md) [2](b.md#the-runkit-tool-and-more) [3](b.md#twice-1) [4](/docs/b.md "title") [5](#here) ![6](b.md)
[7](b.md#what-boid-name-does) [8](https://h.invalid/x) <a href="b.md">9</a>
[ref]: b.md#top
## Here'
ok "$got" "0 " "good links, anchors and an external address pass"
run '[1](gone.md) [2](b.md#gone)
[ref]: ../gone.md'
ok "$got" "1 gone.md b.md#gone ../gone.md " "a missing file and a missing heading fail"
run '[1](b.md#not-a-heading) [2](b.md#twice-2)'
ok "$got" "1 b.md#not-a-heading b.md#twice-2 " "no anchor from a comment in a code block or a third heading"
# shellcheck disable=SC2016
run 'Write `[x](gone.md)` or
```
[y](gone.md)
```
<!-- [z](gone.md) -->'
ok "$got" "0 " "code and comments are not links"
exit $fail
