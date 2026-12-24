-- Bootstrap lazy.nvim
local lazypath = vim.fn.stdpath("data") .. "/lazy/lazy.nvim"
if not vim.uv.fs_stat(lazypath) then
  vim.fn.system({
    "git", "clone", "--filter=blob:none",
    "https://github.com/folke/lazy.nvim.git",
    "--branch=stable", lazypath
  })
end
vim.opt.rtp:prepend(lazypath)

require("core.options")
require("core.project")
require("core.keymaps")
require("core.windows")
require("core.buffers")
require("core.autocmds")
require("core.go").setup()

-- This is a custom lazy.nvim setup, not the full LazyVim distribution.
vim.g.lazyvim_check_order = false

require("lazy").setup("plugins", {
  -- Keep existing plugins eager until each subsystem declares a safe lazy trigger.
  defaults = { lazy = false, version = false },
  install = { colorscheme = { "catppuccin" } },
  change_detection = { notify = false },
  checker = { enabled = false },
  performance = {
    rtp = {
      disabled_plugins = {
        "netrwPlugin",
        "tohtml",
        "tutor",
      },
    },
  },
})



