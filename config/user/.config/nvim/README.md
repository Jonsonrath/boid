# Neovim IDE configuration

A keyboard-first Neovim setup with Go as a first-class language. It keeps the
Catppuccin Mocha theme and uses focused plugins around Neovim's native LSP,
diagnostics, quickfix, terminal, and buffer primitives.

`<leader>` is `Space`. Press `Space` and pause to discover grouped mappings with
which-key.

## Configuration layout

`init.lua` bootstraps Lazy.nvim, loads the shared `lua/core/` modules, and then
loads every plugin specification under `lua/plugins/`.

| Path | Responsibility |
| --- | --- |
| `init.lua` | Startup order and Lazy.nvim defaults |
| `lua/core/` | Options, keymaps, project-root detection, windows, buffers, autocmds, and Go helpers |
| `lua/plugins/` | One or more Lazy.nvim plugin specs per subsystem |
| `lazy-lock.json` | Reproducible plugin revisions |
| `matugen_colors.lua` | Generated theme colors used by the configuration |

Keep reusable editor behavior in `lua/core/`; keep plugin ownership and plugin
configuration in `lua/plugins/`. The shared project-root helper should be used
when a feature needs to choose a project directory.

### Adding a plugin safely

1. Add a focused file such as `lua/plugins/example.lua` that returns a list of
   Lazy.nvim specs:

   ```lua
   return {
     {
       "author/plugin.nvim",
       event = "VeryLazy",
       opts = {},
     },
   }
   ```

2. Prefer declarative `opts`, `dependencies`, and the narrowest useful
   `event`, `cmd`, or `keys` trigger. Put custom commands and mappings in the
   owning spec, and use `pcall` or an executable check for optional tools.
3. Search existing `lua/plugins/` files before adding a dependency or mapping;
   extend the existing spec when the plugin is already present rather than
   declaring it twice.
4. Open `:Lazy` to inspect the spec, then run the startup smoke test and the
   relevant workflow checks before keeping the change:

   ```bash
   nvim --headless "+qa"
   ```

   Commit the resulting `lazy-lock.json` change only when the plugin revision
   was intentionally updated. Never add system-package installation or
   unconditional external commands to a plugin spec.

## Everyday workflow

| Action | Mapping |
| --- | --- |
| Toggle project explorer | `<leader>e` |
| Reveal current file in explorer | `<leader>er` |
| Find project file | `<leader>ff` |
| Grep project | `<leader>fg` |
| Search current buffer | `<leader>f/` |
| Switch open buffer | `<leader>fb` |
| Recent files | `<leader>fr` |
| Previous / next buffer | `[b` / `]b` |
| Close current buffer safely | `<leader>bd` |
| Close all other buffers | `<leader>bo` |
| Toggle project terminal | `<leader>tt` |
| Save | `<C-s>` |

Buffer deletion preserves the window layout and prompts before discarding
unsaved changes.

## Project explorer

Neo-tree opens at the shared project root and closes when toggled, so it does not
permanently consume screen space.

| In the explorer | Action |
| --- | --- |
| `<Enter>` | Open file or expand directory |
| `a` | Create a file; end the name with `/` to create a directory |
| `A` | Create a directory |
| `r` | Rename |
| `m` | Move |
| `c` | Copy |
| `d` | Delete |
| `R` | Refresh |
| `.` | Make selected directory the tree root |
| `?` | Show all explorer mappings |

The shared project root prefers `go.work`, then `go.mod`, then common project
markers such as `.git`, `Cargo.toml`, `package.json`, `pyproject.toml`, and
`Makefile`. Use `:ProjectRoot` to print the detected root.

## Finding and navigation

| Mapping | Action |
| --- | --- |
| `<leader>fF` | Find files from the current working directory |
| `<leader>fG` | Grep open buffers |
| `<leader>fp` | Command palette |
| `<leader>fk` | Search keymaps |
| `<leader>fh` | Search help |
| `<leader>fs` / `<leader>fS` | Document / workspace symbols |
| `<leader>fd` | Search diagnostics |
| `<leader>cr` | Search references |
| `<leader>gf` | Git files |
| `<leader>gc` | Git commits |
| `<leader>gs` | Changed Git files |

## LSP and completion

`gopls`, `clangd`, `rust_analyzer`, `pyright`, and `qmlls` are enabled when
available. Mason manages `gopls`; the other servers remain external and
optional.

| Mapping | Action |
| --- | --- |
| `gd` / `gD` | Definition / declaration |
| `gi` / `gr` | Implementation / references |
| `gy` | Type definition |
| `K` | Hover documentation |
| `<C-k>` in insert mode | Signature help |
| `<leader>ca` | Code action |
| `<leader>rn` | Rename symbol |
| `<leader>cs` / `<leader>cS` | Document / workspace symbols |
| `<leader>co` | Organize imports |
| `<leader>ch` | Toggle inlay hints |
| `<leader>cd` | Diagnostics for the current line |

Completion uses LSP, snippets, buffer words, and filesystem paths. `<C-n>` and
`<C-p>` select items, `<C-Space>` opens completion, `<C-e>` closes it, `<CR>`
confirms only an explicitly selected item, and `<Tab>` / `<S-Tab>` navigate
completion or snippet stops.

Diagnostics use signs, concise virtual text, and rounded floating windows.
`[d` / `]d` move between diagnostics. `<leader>xx` toggles workspace problems,
`<leader>xX` limits them to the current buffer, and `<leader>xq` opens quickfix
problems.

## QML and Quickshell

QML files use Tree-sitter highlighting and Qt's `qmlls` for completion,
diagnostics, symbols, renaming, and formatting. The language server honours
`QML_IMPORT_PATH`, so export the directory containing external modules when a
Quickshell project reports unresolved imports. Project-specific Qt build and
import settings belong in that project's `.qmlls.ini`, not in this global
Neovim configuration.

On save, `qmlformat` is used when it is on `PATH`; otherwise formatting falls
back to `qmlls`. Fedora's Qt tool is available at
`/usr/lib64/qt6/bin/qmlformat` on this machine, but this configuration does not
change your system or `PATH` automatically.

## Go

Saving a Go file organizes imports and formats it. If `goimports` is installed,
Conform uses it; otherwise `gopls` organizes imports and `gofmt` formats. This
keeps one formatting path active instead of running competing formatters.

| Mapping | Action |
| --- | --- |
| `<leader>Gr` | `go run .` for the current package |
| `<leader>Gf` | Run the current Go file |
| `<leader>Gp` | `go test .` for the current package |
| `<leader>Ga` | `go test ./...` from the project root |
| `<leader>Gb` | `go build ./...` |
| `<leader>Gv` | `go vet ./...` |
| `<leader>cf` | Format the current buffer or selection |
| `<leader>cl` | Run the configured linter |

Build, vet, and direct test commands populate quickfix on errors. Use `:cnext`
and `:cprev` to navigate failures. `:FormatToggle` toggles format-on-save
globally; `:FormatToggle!` toggles it only for the current buffer.

### Tests

| Mapping | Action |
| --- | --- |
| `<leader>tr` | Run nearest test |
| `<leader>tf` | Test current file |
| `<leader>tp` | Test current package/directory |
| `<leader>ta` | Test project |
| `<leader>tl` | Rerun last test |
| `<leader>to` | Open test output |
| `<leader>ts` | Toggle test summary |
| `<leader>td` | Debug nearest test with Delve |

### Debugging

Delve support activates only when `dlv` is available. Missing Delve produces a
helpful warning and does not affect editing or tests.

| Mapping | Action |
| --- | --- |
| `<leader>db` / `<leader>dB` | Breakpoint / conditional breakpoint |
| `<leader>dc` | Continue or start |
| `<leader>di` / `<leader>do` / `<leader>du` | Step into / over / out |
| `<leader>dU` | Toggle debugger UI |
| `<leader>dr` | Toggle debugger REPL |
| `<leader>dt` | Debug current Go test |

## Git, terminal, and windows

Git signs are always sufficient for basic work; LazyGit is an optional extra.

| Mapping | Action |
| --- | --- |
| `[c` / `]c` | Previous / next hunk |
| `<leader>hp` | Preview hunk |
| `<leader>hs` / `<leader>hr` | Stage / reset hunk |
| `<leader>hb` | Blame current line |
| `<leader>hd` | Diff current file |
| `<leader>gg` | Open LazyGit when installed |
| `<leader>tn` | Open another project terminal |
| `<Esc><Esc>` in a terminal | Return to normal mode |
| `<leader>ws` / `<leader>wv` | Horizontal / vertical split |
| `<leader>wc` | Close split |
| `<leader>wm` | Maximize / restore split |
| `<C-h/j/k/l>` | Move between splits |
| `<C-Arrow>` | Resize splits |

## Tools

Required for the full search and Go experience: Neovim 0.12+, Go, `git`,
`ripgrep`, and `fd`. `gopls` is installed by Mason on first use.

Recommended optional tools on Fedora:

```bash
sudo dnf install golang-x-tools-goimports golangci-lint delve lazygit
```

Nothing in this configuration runs `sudo` or installs system packages. Missing
`goimports`, `golangci-lint`, `dlv`, or `lazygit` is handled gracefully.

## Maintenance

- `:Lazy` manages plugins; `:Mason` shows language tools.
- `:ConformInfo` explains formatter selection.
- `:checkhealth` runs Neovim and plugin health checks.
- `nvim --headless "+qa"` is the minimal startup smoke test.
