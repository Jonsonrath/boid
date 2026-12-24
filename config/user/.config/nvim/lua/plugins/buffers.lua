return {
  {
    "echasnovski/mini.bufremove",
    version = false,
    lazy = true,
    config = function()
      require("mini.bufremove").setup()
    end,
  },
  {
    "akinsho/bufferline.nvim",
    version = "*",
    lazy = true,
    event = "VeryLazy",
    dependencies = {
      "nvim-tree/nvim-web-devicons",
      "echasnovski/mini.bufremove",
    },
    keys = {
      { "<leader>bd", function() require("core.buffers").delete() end, desc = "Delete buffer" },
      { "<leader>bo", function() require("core.buffers").delete_others() end, desc = "Delete other buffers" },
      { "<leader>bp", function() require("core.buffers").pick() end, desc = "Pick buffer" },
      { "[b", "<cmd>BufferLineCyclePrev<cr>", desc = "Previous buffer" },
      { "]b", "<cmd>BufferLineCycleNext<cr>", desc = "Next buffer" },
    },
    opts = function()
      return {
        options = {
          mode = "buffers",
          always_show_bufferline = false,
          diagnostics = "nvim_lsp",
          show_buffer_close_icons = false,
          show_close_icon = false,
          separator_style = "slant",
          offsets = {
            {
              filetype = "neo-tree",
              text = "Explorer",
              highlight = "Directory",
              separator = true,
            },
          },
        },
        highlights = require("catppuccin.special.bufferline").get_theme(),
      }
    end,
  },
}
