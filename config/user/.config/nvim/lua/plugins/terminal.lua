return {
  {
    "akinsho/toggleterm.nvim",
    version = "*",
    lazy = true,
    cmd = { "ToggleTerm" },
    keys = {
      { "<leader>tt", "<cmd>ProjectTerminal<cr>", desc = "Toggle project terminal" },
      { "<leader>tn", "<cmd>ProjectTerminalNew<cr>", desc = "New project terminal" },
    },
    opts = {
      direction = "float",
      close_on_exit = false,
      start_in_insert = true,
      insert_mappings = true,
      persist_size = true,
      shade_terminals = true,
      shading_factor = 2,
      float_opts = { border = "rounded" },
    },
    config = function(_, opts)
      require("toggleterm").setup(opts)

      local Terminal = require("toggleterm.terminal").Terminal
      local terminals = {}
      local next_id = 1

      local function new_terminal(root)
        local terminal = Terminal:new({
          id = next_id,
          dir = root,
          direction = "float",
          hidden = true,
        })
        next_id = next_id + 1
        return terminal
      end

      vim.api.nvim_create_user_command("ProjectTerminal", function()
        local root = require("core.project").root()
        terminals[root] = terminals[root] or new_terminal(root)
        terminals[root]:toggle()
      end, { desc = "Toggle a terminal at the current project root", force = true })

      vim.api.nvim_create_user_command("ProjectTerminalNew", function()
        new_terminal(require("core.project").root()):toggle()
      end, { desc = "Open another terminal at the current project root", force = true })

      local group = vim.api.nvim_create_augroup("IdeTerminal", { clear = true })
      vim.api.nvim_create_autocmd("TermOpen", {
        group = group,
        pattern = "term://*",
        callback = function(args)
          vim.keymap.set("t", "<Esc><Esc>", "<C-\\><C-n>", {
            buffer = args.buf,
            desc = "Exit terminal mode",
          })
        end,
      })
    end,
  },
}
