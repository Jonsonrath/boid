return {
  "catppuccin/nvim",
  name = "catppuccin",
  priority = 1000,
  lazy = false,
  opts = function()
    local theme = require("core.mango_theme")
    return {
      flavour = theme.flavour,
      integrations = {
        cmp = true,
        dap = true,
        dap_ui = true,
        gitsigns = true,
        lsp_trouble = true,
        mason = true,
        navic = { enabled = true, custom_bg = "NONE" },
        neotest = true,
        neotree = true,
        telescope = true,
        treesitter = true,
        which_key = true,
      },
    }
  end,
  config = function(_, opts)
    require("catppuccin").setup(opts)
    vim.cmd.colorscheme("catppuccin")
  end,
}
