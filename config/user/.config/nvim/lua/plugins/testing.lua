return {
  {
    "nvim-neotest/neotest",
    ft = { "go" },
    dependencies = {
      "nvim-lua/plenary.nvim",
      "nvim-neotest/nvim-nio",
      "nvim-treesitter/nvim-treesitter",
      "antoinemadec/FixCursorHold.nvim",
      { "fredrikaverpil/neotest-golang", version = "*" },
    },
    keys = {
      {
        "<leader>tr",
        function()
          require("neotest").run.run()
        end,
        desc = "Run nearest test",
      },
      {
        "<leader>tf",
        function()
          require("neotest").run.run(vim.fn.expand("%"))
        end,
        desc = "Test file",
      },
      {
        "<leader>tp",
        function()
          require("neotest").run.run(vim.fn.expand("%:p:h"))
        end,
        desc = "Test package",
      },
      {
        "<leader>ta",
        function()
          require("neotest").run.run(require("core.project").root(0))
        end,
        desc = "Test project",
      },
      {
        "<leader>tl",
        function()
          require("neotest").run.run_last()
        end,
        desc = "Rerun last test",
      },
      {
        "<leader>to",
        function()
          require("neotest").output.open({ auto_close = true, enter = true })
        end,
        desc = "Test output",
      },
      {
        "<leader>ts",
        function()
          require("neotest").summary.toggle()
        end,
        desc = "Test summary",
      },
      {
        "<leader>td",
        function()
          if vim.fn.executable("dlv") ~= 1 then
            vim.notify("Delve (dlv) is not installed", vim.log.levels.WARN)
            return
          end
          require("neotest").run.run({ strategy = "dap" })
        end,
        desc = "Debug nearest test",
      },
    },
    opts = function()
      return {
        adapters = {
          require("neotest-golang")({
            runner = "go",
            go_test_args = { "-v", "-count=1", "-timeout=60s" },
          }),
        },
        discovery = { enabled = true },
        output = { open_on_run = "short" },
        quickfix = { open = false },
        running = { concurrent = true },
        summary = { animated = false },
      }
    end,
    config = function(_, opts)
      require("neotest").setup(opts)
    end,
  },
}
