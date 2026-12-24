local o = vim.opt

-- Keep the existing two-space baseline; language tooling may override it locally.
o.number = true
o.relativenumber = true
o.tabstop = 2
o.softtabstop = 2
o.shiftwidth = 2
o.expandtab = true
o.smartindent = true
o.wrap = false

o.termguicolors = true
o.winborder = "rounded"
o.signcolumn = "yes"
o.cursorline = true
o.cursorlineopt = { "line", "number" }
o.scrolloff = 8
o.sidescrolloff = 8
o.updatetime = 200 -- responsive diagnostics without needlessly frequent events
o.timeoutlen = 300

o.ignorecase = true
o.smartcase = true
o.inccommand = "split"

o.splitright = true
o.splitbelow = true
o.confirm = true -- protect modified buffers when closing or deleting them
o.undofile = true
o.swapfile = true -- retain crash recovery; persistent undo is not a substitute
o.backup = false

o.mouse = "a"
o.clipboard = "unnamedplus"
o.completeopt = { "menu", "menuone", "noselect" }
o.pumheight = 12
o.laststatus = 3
o.showmode = false -- lualine already shows the current mode
