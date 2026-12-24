return {
  {
    "stevearc/conform.nvim",
    event = { "BufReadPre", "BufNewFile" },
    cmd = { "ConformInfo" },
    keys = {
      {
        "<leader>cf",
        function()
          require("conform").format({ async = true, lsp_format = "fallback" })
        end,
        mode = { "n", "v" },
        desc = "Format buffer",
      },
    },
    opts = {
      formatters_by_ft = {
        go = { "goimports", "gofmt", stop_after_first = true },
        -- qmlformat is preferred when it is on PATH; otherwise Conform falls
        -- back to the formatting capability provided by qmlls.
        qml = { "qmlformat" },
      },
      default_format_opts = {
        lsp_format = "fallback",
      },
    },
    config = function(_, opts)
      local conform = require("conform")
      conform.setup(opts)

      vim.api.nvim_create_user_command("FormatToggle", function(args)
        if args.bang then
          vim.b.disable_autoformat = not vim.b.disable_autoformat
          vim.notify("Buffer format-on-save " .. (vim.b.disable_autoformat and "disabled" or "enabled"))
        else
          vim.g.disable_autoformat = not vim.g.disable_autoformat
          vim.notify("Global format-on-save " .. (vim.g.disable_autoformat and "disabled" or "enabled"))
        end
      end, {
        bang = true,
        desc = "Toggle format-on-save (! for current buffer)",
      })

      vim.api.nvim_create_autocmd("BufWritePre", {
        group = vim.api.nvim_create_augroup("ide-format-on-save", { clear = true }),
        callback = function(event)
          if vim.g.disable_autoformat or vim.b[event.buf].disable_autoformat then
            return
          end
          require("core.go").organize_imports(event.buf, 300)
          conform.format({
            bufnr = event.buf,
            lsp_format = "fallback",
            timeout_ms = 800,
          })
        end,
      })
    end,
  },
  {
    "mfussenegger/nvim-lint",
    event = { "BufReadPost", "BufWritePost" },
    keys = {
      {
        "<leader>cl",
        function()
          require("lint").try_lint()
        end,
        desc = "Lint buffer",
      },
    },
    config = function()
      local lint = require("lint")
      lint.linters_by_ft = {
        go = vim.fn.executable("golangci-lint") == 1 and { "golangcilint" } or {},
      }
      vim.api.nvim_create_autocmd("BufWritePost", {
        group = vim.api.nvim_create_augroup("ide-lint", { clear = true }),
        callback = function()
          require("lint").try_lint()
        end,
      })
    end,
  },
}
