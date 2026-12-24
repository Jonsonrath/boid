return {
  {
    "mfussenegger/nvim-dap",
    cmd = {
      "DapContinue",
      "DapNew",
      "DapRestartFrame",
      "DapSetLogLevel",
      "DapShowLog",
      "DapStepInto",
      "DapStepOut",
      "DapStepOver",
      "DapTerminate",
      "DapToggleBreakpoint",
    },
    keys = {
      {
        "<leader>db",
        function()
          require("dap").toggle_breakpoint()
        end,
        desc = "Toggle breakpoint",
      },
      {
        "<leader>dB",
        function()
          require("dap").set_breakpoint(vim.fn.input("Breakpoint condition: "))
        end,
        desc = "Conditional breakpoint",
      },
      {
        "<leader>dc",
        function()
          require("dap").continue()
        end,
        desc = "Continue",
      },
      {
        "<leader>di",
        function()
          require("dap").step_into()
        end,
        desc = "Step into",
      },
      {
        "<leader>do",
        function()
          require("dap").step_over()
        end,
        desc = "Step over",
      },
      {
        "<leader>du",
        function()
          require("dap").step_out()
        end,
        desc = "Step out",
      },
      {
        "<leader>dr",
        function()
          require("dap").repl.toggle()
        end,
        desc = "Debug REPL",
      },
      {
        "<leader>dU",
        function()
          require("dapui").toggle()
        end,
        desc = "Debug UI",
      },
      {
        "<leader>dt",
        function()
          if vim.fn.executable("dlv") ~= 1 then
            vim.notify("Delve (dlv) is not installed", vim.log.levels.WARN)
            return
          end
          require("dap-go").debug_test()
        end,
        desc = "Debug Go test",
      },
    },
    dependencies = {
      "nvim-neotest/nvim-nio",
      "rcarriga/nvim-dap-ui",
      "mfussenegger/nvim-dap-python",
      "leoluz/nvim-dap-go",
    },
    config = function()
      local dap = require("dap")
      local dapui = require("dapui")

      dapui.setup({ controls = { enabled = true } })
      dap.listeners.after.event_initialized["ide-dapui"] = function()
        dapui.open()
      end
      dap.listeners.before.event_terminated["ide-dapui"] = function()
        dapui.close()
      end
      dap.listeners.before.event_exited["ide-dapui"] = function()
        dapui.close()
      end

      vim.fn.sign_define("DapBreakpoint", { text = "●", texthl = "DiagnosticError" })
      vim.fn.sign_define("DapBreakpointCondition", { text = "◆", texthl = "DiagnosticWarn" })
      vim.fn.sign_define("DapStopped", { text = "󰁕", texthl = "DiagnosticInfo", linehl = "Visual" })

      local codelldb = vim.fn.stdpath("data") .. "/mason/bin/codelldb"
      if vim.fn.executable(codelldb) == 1 then
        dap.adapters.codelldb = {
          type = "server",
          port = "${port}",
          executable = {
            command = codelldb,
            args = { "--port", "${port}" },
          },
        }
        for _, language in ipairs({ "c", "cpp", "rust" }) do
          dap.configurations[language] = {
            {
              type = "codelldb",
              request = "launch",
              name = "Launch executable",
              program = function()
                return vim.fn.input("Binary: ", require("core.project").root(0) .. "/", "file")
              end,
              cwd = "${workspaceFolder}",
            },
          }
        end
      end

      if vim.fn.executable("python3") == 1 then
        require("dap-python").setup("python3")
      end
      if vim.fn.executable("dlv") == 1 then
        require("dap-go").setup()
      end
    end,
  },
}
