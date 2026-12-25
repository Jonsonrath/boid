#!/bin/bash
# The example dev shells of config/user/dev-shells: each is entered with direnv and builds and runs a "hello world".
#   test/dev-shells-test.sh [shell...]              on a Full installation, as your user
#   test/dev-shells-test.sh --container [shell...]  in a throwaway Void container (podman or docker)
# Needs the network; several GB are downloaded. Prints time and download size per shell ("-": it was all there already).
# NIX_VOLUME=<folder or volume> keeps the container's /nix for the next run, XBPS_CACHE=<folder> the Void packages.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")")

if [ "${1:-}" = --container ]; then
  shift
  run=$(command -v podman || command -v docker) || { echo "needs podman or docker" >&2; exit 1; }
  exec "$run" run --rm ${CT_NAME:+--name "$CT_NAME"} ${NIX_VOLUME:+-v "$NIX_VOLUME:/nix"} ${XBPS_CACHE:+-v "$XBPS_CACHE:/var/cache/xbps"} --memory=2g --cpus=4 \
    -v "$D/..:/src:ro,z" ghcr.io/void-linux/void-glibc-full \
    sh -c '{ xbps-install -Syu -y xbps && xbps-install -y bash; } >/dev/null && exec bash /src/test/dev-shells-test.sh --guest "$@"' sh "$@"
fi

if [ "${1:-}" = --guest ]; then
  shift
  { xbps-install -Syu -y && xbps-install -y nix direnv curl; } >/tmp/xbps.log 2>&1 || { tail -20 /tmp/xbps.log; exit 1; }
  # nix-direnv is our own package: take the release its template names, with the template's checksum
  . <(grep -E '^(version|distfiles|checksum)=' /src/pkgs/srcpkgs/nix-direnv/template)
  # shellcheck disable=SC2154   # set by the template lines above
  curl -fsSL "$distfiles" -o /tmp/nd.tgz && echo "$checksum  /tmp/nd.tgz" | sha256sum -c --quiet || exit 1
  mkdir -p /usr/share/nix-direnv; tar xzf /tmp/nd.tgz -O "nix-direnv-$version/direnvrc" > /usr/share/nix-direnv/direnvrc
  cp /src/config/system/etc/nix/nix.conf /etc/nix/nix.conf
  # a container may not set up Nix's build sandbox; the installed system has it on
  echo 'sandbox = false' >> /etc/nix/nix.conf
  getent group nixbld >/dev/null || groupadd -r nixbld
  for i in 1 2 3 4; do id "nixbld$i" >/dev/null 2>&1 || useradd -r -g nixbld -G nixbld -s /bin/false "nixbld$i"; done
  nix-daemon >/tmp/nix-daemon.log 2>&1 &
  useradd -m -s /bin/bash t
  cp -a /src/config/user/. /home/t/; chown -R t:t /home/t   # as config/system/apply.sh fills /etc/skel
  exec su t -c 'cd && export NIX_REMOTE=daemon && exec bash /src/test/dev-shells-test.sh "$@"' t "$@"
fi

for p in nix direnv; do command -v "$p" >/dev/null || { echo "missing: $p (Full profile, or --container)" >&2; exit 1; }; done
SHELLS=${SHELLS_DIR:-$D/../config/user/dev-shells}
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
export XDG_DATA_HOME=$T/data DIRENV_WARN_TIMEOUT=30m   # the "allow" notes of these throwaway folders stay in $T
fail=0
if [ $# -eq 0 ]; then set -- cpp go java node python rust; fi
declare -A VERSION_ARG=([go]=version)

# hello <shell>: write the program into $p; TOOL and BUILD are the compiler to look for and the command that runs it
hello() {
  case $1 in
    cpp) TOOL=g++
      printf 'cmake_minimum_required(VERSION 3.20)\nproject(h CXX)\nadd_executable(hello hello.cpp)\n' > "$p/CMakeLists.txt"
      printf '#include <iostream>\nint main() { std::cout << "hello\\n"; }\n' > "$p/hello.cpp"
      BUILD='cmake -S . -B out -G Ninja >&2 && ninja -C out >&2 && out/hello';;
    go) TOOL=go
      printf 'module hello\n' > "$p/go.mod"
      printf 'package main\n\nimport "fmt"\n\nfunc main() { fmt.Println("hello") }\n' > "$p/main.go"
      BUILD='go build -o hello . && ./hello';;
    java) TOOL=javac
      printf 'public class Hello { public static void main(String[] a) { System.out.println("hello"); } }\n' > "$p/Hello.java"
      # gradle and maven run on JAVA_HOME too: they must start with it
      : > "$p/settings.gradle"
      BUILD='gradle -q --no-daemon help >&2 && mvn -q --version >&2 && javac Hello.java && java Hello';;
    node) TOOL=node
      printf 'const greeting: string = "hello";\nconsole.log(greeting);\n' > "$p/hello.ts"
      BUILD='tsc hello.ts >&2 && node hello.js';;
    python) TOOL=python3
      printf 'print("hello")\n' > "$p/hello.py"
      BUILD='uv venv -q --python "$(command -v python3)" venv && venv/bin/python hello.py';;
    rust) TOOL=cargo
      mkdir "$p/src"
      printf '[package]\nname = "hello"\nversion = "0.1.0"\nedition = "2024"\n' > "$p/Cargo.toml"
      printf 'fn main() { println!("hello"); }\n' > "$p/src/main.rs"
      BUILD='cargo run -q';;
    *) return 1;;
  esac
}

table="| Shell | Result | Seconds | Download | Unpacked | Version |\n|---|---|---|---|---|---|"
for s in "$@"; do
  p=$T/$s; mkdir -p "$p"
  cp "$SHELLS/$s/flake.nix" "$SHELLS/$s/.envrc" "$p/" && hello "$s" || { echo "FAIL $s: no such shell"; fail=1; continue; }
  start=$SECONDS
  sizes=$(nix build --dry-run "path:$p#devShells.x86_64-linux.default" 2>&1 | grep -oE '\([0-9.]+ [KMG]iB download, [0-9.]+ [KMG]iB unpacked\)' | tr -d '()' | head -1)
  down=${sizes%% download*}; unpacked=${sizes##*, }; unpacked=${unpacked% unpacked}
  direnv allow "$p"
  # direnv runs the command even when the flake failed to load: the tool must come from the Nix store
  out=$(cd "$p" && direnv exec . bash -c "case \$(command -v $TOOL) in /nix/store/*) ;; *) echo 'the shell did not load' >&2; exit 1;; esac; $TOOL ${VERSION_ARG[$s]:---version} 2>&1 | head -1; $BUILD" 2>"$p/err")
  rc=$?; secs=$((SECONDS - start))
  version=$(head -1 <<<"$out")
  if [ "$rc" = 0 ] && [ "$(tail -1 <<<"$out")" = hello ]; then r=PASS; else r=FAIL; fail=1; tail -15 "$p/err"; fi
  echo "$r $s: hello world in ${secs}s"
  table+="\n| $s | $r | $secs | ${down:--} | ${unpacked:--} | $version |"
done
rev=$(grep -m1 -oE '"rev": "[0-9a-f]+"' "$T/$1/flake.lock" 2>/dev/null | cut -d'"' -f4)
printf '\n%b\n\nnixpkgs %s\n' "$table" "${rev:-unknown}"
exit $fail
