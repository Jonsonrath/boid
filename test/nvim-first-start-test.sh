#!/bin/bash
# Neovim after the first start, as a new user gets it: no errors, colours, language server, completion, format on save.
#   test/nvim-first-start-test.sh        (host side; needs podman or docker, and the network; about 10 minutes, 3 GB)
# In a Void container: the editor's tools from manifests/, plus the programs the configuration expects but no list installs
# (ADDED below, printed at the end). Not covered: a real terminal, the clipboard, debugging, Mason's own downloads.
# XBPS_CACHE=<folder> keeps the downloaded packages for the next run.
set -uo pipefail
D=$(dirname "$(readlink -f "$0")")
ADDED="clang-tools-extra pyright gopls rust-src"
WANTED="neovim git curl wget gcc clang make rust cargo rust-analyzer go python3 nodejs tree-sitter-cli ripgrep fd unzip bash"
if [ "${1:-}" != guest ]; then
  run=$(command -v podman || command -v docker) || { echo "needs podman or docker" >&2; exit 1; }
  exec "$run" run --rm ${CT_NAME:+--name "$CT_NAME"} --memory=2g --cpus=4 ${XBPS_CACHE:+-v "$XBPS_CACHE:/var/cache/xbps"} \
    -v "$D/..:/src:ro,z" ghcr.io/void-linux/void-glibc-full \
    sh -c "{ xbps-install -Syu -y xbps && xbps-install -y bash; } >/dev/null && exec bash /src/test/nvim-first-start-test.sh guest"   # the image has no bash
fi

if [ "$(id -u)" = 0 ]; then
  listed=$(sed 's/#.*//' /src/manifests/minimal.txt /src/manifests/full.txt | tr -s ' \t' '\n')
  pkgs=()
  for p in $WANTED; do   # base-system's own tools (bash) are not listed; anything else missing from the lists is a fault
    if [ "$p" = bash ] || grep -qx -- "$p" <<<"$listed"; then pkgs+=("$p"); else echo "FAIL $p is in no package list"; exit 1; fi
  done
  # shellcheck disable=SC2086
  { xbps-install -Syu -y xbps && xbps-install -Syu -y && xbps-install -y "${pkgs[@]}" $ADDED; } >/tmp/xbps.log 2>&1 || { tail -20 /tmp/xbps.log; exit 1; }
  useradd -m -s /bin/bash t
  for d in /src/config/user /src/config/desktop/skel; do cp -a "$d/." /home/t/; done   # as config/system/apply.sh fills /etc/skel
  chown -R t:t /home/t
  exec su t -c 'cd && LANG=C.UTF-8 LC_ALL=C.UTF-8 bash /src/test/nvim-first-start-test.sh guest'
fi

fail=0
ok() { if [ "$1" = "$2" ]; then echo "PASS $3"; else echo "FAIL $3 (got '$1' want '$2')"; fail=1; fi; }

# the first start: lazy.nvim fetches the plugins, then the tree-sitter parsers are compiled
cat > /tmp/first.lua <<'LUA'
local want = { "bash", "c", "cpp", "go", "python", "rust" }
vim.wait(600000, function()
  -- the files themselves: Neovim's runtime search does not see a folder made after the start
  return vim.iter(want):all(function(p) return vim.uv.fs_stat(vim.fn.stdpath("data") .. "/site/parser/" .. p .. ".so") ~= nil end)
end, 1000)
vim.wait(30000, function() return false end)   -- the other parsers
LUA
first=$(timeout 700 nvim --headless -c 'luafile /tmp/first.lua' -c 'qa!' 2>&1)
ok "$?" 0 "first start ends by itself"
ok "$(grep -cE 'E[0-9]+:|Error |stack traceback' <<<"$first")" 0 "first start without errors"
grep -E 'E[0-9]+:|Error |stack traceback' <<<"$first" | head -5

cat > /tmp/probe.lua <<'LUA'
local buf = vim.api.nvim_get_current_buf()
local lsp, pat, format = vim.env.LSP, vim.env.PAT, vim.env.FORMAT
vim.api.nvim_exec_autocmds("User", { pattern = "VeryLazy" })   -- no UI here, so lazy.nvim does not fire it
local items = 0
if lsp ~= "-" then
  vim.wait(60000, function() return #vim.lsp.get_clients({ bufnr = buf, name = lsp }) > 0 end, 500)
  for n, l in ipairs(vim.api.nvim_buf_get_lines(buf, 0, -1, false)) do
    local _, e = l:find(pat, 1, true)
    if e then
      vim.wait(90000, function()   -- the server may still be reading the project
        local res = vim.lsp.buf_request_sync(buf, "textDocument/completion",
          { textDocument = { uri = vim.uri_from_bufnr(buf) }, position = { line = n - 1, character = e } }, 10000) or {}
        for _, r in pairs(res) do
          if r.result then items = #(r.result.items or r.result) end
        end
        return items > 0
      end, 2000)
      break
    end
  end
end
local colours = vim.treesitter.highlighter.active[buf] and "tree-sitter" or (vim.bo.syntax ~= "" and "syntax" or "none")
local names = vim.tbl_map(function(c) return c.name end, vim.lsp.get_clients({ bufnr = buf }))
local before = table.concat(vim.api.nvim_buf_get_lines(buf, 0, -1, false), "\n")
vim.cmd("silent write")
local formatted = before ~= table.concat(vim.api.nvim_buf_get_lines(buf, 0, -1, false), "\n")
local messages = vim.fn.execute("messages")
local errors = (messages:match("E%d+:") or messages:match("stack traceback") or messages:match("Error")) and messages or ""
io.stdout:write(("\nRESULT|%s|%s|%s|%s|%s\n"):format(colours, #names > 0 and table.concat(names, ",") or "-",
  lsp == "-" and "-" or (items > 0 and "yes" or "no"), formatted and "yes" or "no", errors:gsub("%s+", " ")))
LUA

# one small, badly formatted project per language
mkdir -p p/go p/rust/src p/py p/c p/js p/lua p/sh
printf 'module p\n\ngo 1.22\n' > p/go/go.mod
printf 'package main\n\nimport "fmt"\n\nfunc main() {\n      fmt.Println( 1 )\n}\n' > p/go/main.go
printf '[package]\nname = "p"\nversion = "0.1.0"\nedition = "2021"\n' > p/rust/Cargo.toml
printf 'fn main() {\n      std::process::id();\n}\n' > p/rust/src/main.rs
touch p/py/pyproject.toml; printf 'import os\ndef f( x ):\n      return os.getcwd( )+x\n' > p/py/main.py
touch p/c/Makefile; printf '#include <stdio.h>\nint main(void){\n      printf("x");return 0;}\n' > p/c/main.c
echo '{}' > p/js/package.json; printf 'const x=1\nconsole.log( x )\n' > p/js/main.js
printf 'local x=1\nprint( x )\n' > p/lua/main.lua
printf '#!/bin/bash\nf(){\n      echo  "$1"\n}\n' > p/sh/main.sh

table="| File | Colours | Language server | Completion | Format on save |\n|---|---|---|---|---|"
# file : server : completion is asked after this text : colours : completion : format : what
for row in "go/main.go:gopls:fmt.:tree-sitter:yes:yes" "rust/src/main.rs:rust_analyzer:std:::tree-sitter:yes:yes" \
  "py/main.py:pyright:os.:tree-sitter:yes:no" "c/main.c:clangd:prin:tree-sitter:yes:yes" "js/main.js:-:-:syntax:-:no" \
  "lua/main.lua:-:-:tree-sitter:-:no" "sh/main.sh:-:-:tree-sitter:-:no"; do
  f=${row%%:*}; rest=${row#*:}; server=${rest%%:*}; rest=${rest#*:}
  format=${rest##*:}; rest=${rest%:*}; items=${rest##*:}; rest=${rest%:*}; colours=${rest##*:}; pat=${rest%:*}
  dir=p/${f%%/*}
  got=$(cd "$dir" && LSP=$server PAT=$pat timeout 200 nvim --headless "$HOME/p/$f" -c 'luafile /tmp/probe.lua' -c 'qa!' 2>&1 | grep '^RESULT' | tr -d '\r')
  IFS='|' read -r _ c s i w errors <<<"$got"
  ok "$c $s $i $w" "$colours $server $items $format" "$f: colours, server, completion, format"
  ok "$errors" "" "$f: no error messages"
  table+="\n| $f | $c | $s | $i | $w |"
done

printf '\n%b\n\n' "$table"
echo "Installed by no package list, added for this test: $ADDED"
echo "Expected by the configuration, neither listed nor added: dlv (delve), debugpy, goimports, golangci-lint, qmlls, qmlformat"
exit $fail
