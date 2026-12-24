local function project_root()
  return require("core.project").root(0)
end

return {
  {
    "lewis6991/gitsigns.nvim",
    event = { "BufReadPre", "BufNewFile" },
    opts = function()
      local function on_attach(bufnr)
        local gitsigns = require("gitsigns")
        local function map(mode, lhs, rhs, desc)
          vim.keymap.set(mode, lhs, rhs, { buffer = bufnr, desc = desc, silent = true })
        end

        map("n", "]c", function()
          if vim.wo.diff then
            vim.cmd.normal({ "]c", bang = true })
          else
            gitsigns.nav_hunk("next")
          end
        end, "Next hunk")
        map("n", "[c", function()
          if vim.wo.diff then
            vim.cmd.normal({ "[c", bang = true })
          else
            gitsigns.nav_hunk("prev")
          end
        end, "Previous hunk")
        map("n", "<leader>hp", gitsigns.preview_hunk, "Preview hunk")
        map("n", "<leader>hs", gitsigns.stage_hunk, "Stage hunk")
        map("n", "<leader>hr", gitsigns.reset_hunk, "Reset hunk")
        map("v", "<leader>hs", function()
          gitsigns.stage_hunk({ vim.fn.line("."), vim.fn.line("v") })
        end, "Stage selected hunk")
        map("v", "<leader>hr", function()
          gitsigns.reset_hunk({ vim.fn.line("."), vim.fn.line("v") })
        end, "Reset selected hunk")
        map("n", "<leader>hS", gitsigns.stage_buffer, "Stage buffer")
        map("n", "<leader>hR", gitsigns.reset_buffer, "Reset buffer")
        map("n", "<leader>hb", function() gitsigns.blame_line({ full = true }) end, "Blame current line")
        map("n", "<leader>hd", gitsigns.diffthis, "Diff current file")
        map("n", "<leader>gb", function() gitsigns.blame_line({ full = true }) end, "Blame current line")
        map("n", "<leader>gd", gitsigns.diffthis, "Diff current file")
      end

      return {
        on_attach = on_attach,
        signs = {
          add = { text = "▎" },
          change = { text = "▎" },
          delete = { text = "▁" },
          topdelete = { text = "▔" },
          changedelete = { text = "~" },
          untracked = { text = "┆" },
        },
        sign_priority = 6,
        update_debounce = 100,
        current_line_blame = false,
      }
    end,
    keys = {
      {
        "<leader>gg",
        function()
          if vim.fn.executable("lazygit") ~= 1 then
            vim.notify("lazygit is not installed", vim.log.levels.WARN)
            return
          end
          local ok, Terminal = pcall(require, "toggleterm.terminal")
          if not ok then
            vim.notify("toggleterm is unavailable", vim.log.levels.WARN)
            return
          end
          local terminal = Terminal:new({
            cmd = "lazygit",
            direction = "float",
            dir = project_root(),
            close_on_exit = true,
          })
          terminal:toggle()
        end,
        desc = "Open LazyGit",
      },
    },
  },
}
