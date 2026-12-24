return {
  "nvim-neo-tree/neo-tree.nvim",
  cmd = "Neotree",
  keys = {
    {
      "<leader>e",
      function()
        require("neo-tree.command").execute({
          toggle = true,
          source = "filesystem",
          position = "left",
          dir = require("core.project").root(0),
        })
      end,
      desc = "Toggle project explorer",
    },
    {
      "<leader>er",
      function()
        require("neo-tree.command").execute({
          reveal = true,
          source = "filesystem",
          position = "left",
          dir = require("core.project").root(0),
        })
      end,
      desc = "Reveal current file",
    },
  },
  dependencies = {
    "nvim-lua/plenary.nvim",
    "nvim-tree/nvim-web-devicons",
    "MunifTanjim/nui.nvim",
  },
  opts = {
    close_if_last_window = false,
    enable_diagnostics = true,
    enable_git_status = true,
    open_files_do_not_replace_types = { "terminal", "Trouble", "qf" },
    popup_border_style = "rounded",
    window = {
      position = "left",
      width = 34,
      mappings = {
        ["."] = "set_root",
        ["a"] = "add",
        ["A"] = "add_directory",
        ["c"] = "copy",
        ["d"] = "delete",
        ["m"] = "move",
        ["r"] = "rename",
        ["R"] = "refresh",
        ["?"] = "show_help",
      },
    },
    filesystem = {
      bind_to_cwd = true,
      follow_current_file = { enabled = false },
      filtered_items = {
        hide_dotfiles = false,
        hide_gitignored = false,
      },
      hijack_netrw_behavior = "open_default",
    },
  },
}
