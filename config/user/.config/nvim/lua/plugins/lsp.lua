local servers = { "clangd", "rust_analyzer", "pyright", "gopls", "qmlls" }

return {
  {
    "mason-org/mason.nvim",
    cmd = { "Mason", "MasonInstall", "MasonLog", "MasonUninstall", "MasonUpdate" },
    opts = {
      ui = { border = "rounded" },
    },
  },
  {
    "mason-org/mason-lspconfig.nvim",
    event = { "BufReadPre", "BufNewFile" },
    dependencies = {
      "mason-org/mason.nvim",
      "neovim/nvim-lspconfig",
      "hrsh7th/cmp-nvim-lsp",
      {
        "SmiteshP/nvim-navic",
        opts = {
          depth_limit = 4,
          highlight = true,
          lazy_update_context = true,
          lsp = { auto_attach = false },
          separator = " > ",
        },
      },
    },
    opts = {
      -- Other servers may live on PATH or already be managed by Mason. Go is
      -- the only new server this configuration promises to provision.
      ensure_installed = { "gopls" },
      automatic_enable = false,
    },
    config = function(_, opts)
      require("mason-lspconfig").setup(opts)

      local capabilities = require("cmp_nvim_lsp").default_capabilities()
      vim.lsp.config("*", { capabilities = capabilities })
      vim.lsp.config("gopls", {
        capabilities = capabilities,
        settings = {
          gopls = {
            analyses = {
              nilness = true,
              unusedparams = true,
              unusedvariable = true,
              unusedwrite = true,
            },
            completeUnimported = true,
            gofumpt = true,
            hints = {
              assignVariableTypes = true,
              compositeLiteralFields = true,
              compositeLiteralTypes = true,
              constantValues = true,
              functionTypeParameters = true,
              parameterNames = true,
              rangeVariableTypes = true,
            },
            semanticTokens = true,
            staticcheck = true,
            usePlaceholders = true,
          },
        },
      })
      vim.lsp.config("qmlls", {
        capabilities = capabilities,
        -- Honour QML_IMPORT_PATH so Quickshell modules can be resolved without
        -- baking a machine-specific QML import path into this configuration.
        cmd = { "qmlls", "-E" },
        -- Quickshell projects conventionally use shell.qml as their entrypoint.
        -- Treat it as a root marker so nested modules such as qs.config keep
        -- the project import context instead of falling back to their folder.
        root_markers = { "qmldir", "shell.qml", "CMakeLists.txt", ".git" },
      })

      vim.lsp.enable(servers)

      local diagnostic_icons = {
        [vim.diagnostic.severity.ERROR] = "󰅚 ",
        [vim.diagnostic.severity.WARN] = "󰀪 ",
        [vim.diagnostic.severity.INFO] = "󰋽 ",
        [vim.diagnostic.severity.HINT] = "󰌶 ",
      }
      vim.diagnostic.config({
        severity_sort = true,
        update_in_insert = false,
        underline = true,
        signs = { text = diagnostic_icons },
        virtual_text = {
          prefix = "●",
          source = "if_many",
          spacing = 2,
        },
        float = {
          border = "rounded",
          header = "",
          prefix = "",
          source = true,
        },
      })

      local group = vim.api.nvim_create_augroup("ide-lsp", { clear = true })
      vim.api.nvim_create_autocmd("LspAttach", {
        group = group,
        callback = function(event)
          local client = vim.lsp.get_client_by_id(event.data.client_id)
          if not client then
            return
          end

          local function map(lhs, rhs, desc)
            vim.keymap.set("n", lhs, rhs, { buffer = event.buf, desc = desc })
          end
          local function telescope(picker)
            return function()
              require("telescope.builtin")[picker]({ reuse_win = true })
            end
          end

          map("gd", telescope("lsp_definitions"), "Definition")
          map("gD", vim.lsp.buf.declaration, "Declaration")
          map("gi", telescope("lsp_implementations"), "Implementation")
          map("gr", telescope("lsp_references"), "References")
          map("gy", telescope("lsp_type_definitions"), "Type definition")
          map("K", function()
            vim.lsp.buf.hover({ border = "rounded" })
          end, "Hover documentation")
          vim.keymap.set("i", "<C-k>", function()
            vim.lsp.buf.signature_help({ border = "rounded" })
          end, { buffer = event.buf, desc = "Signature help" })
          map("<leader>ca", vim.lsp.buf.code_action, "Code action")
          map("<leader>rn", vim.lsp.buf.rename, "Rename symbol")
          map("<leader>cs", telescope("lsp_document_symbols"), "Document symbols")
          map("<leader>cS", telescope("lsp_dynamic_workspace_symbols"), "Workspace symbols")
          map("<leader>co", function()
            vim.lsp.buf.code_action({
              context = { only = { "source.organizeImports" }, diagnostics = {} },
              apply = true,
            })
          end, "Organize imports")
          map("<leader>ch", function()
            local enabled = vim.lsp.inlay_hint.is_enabled({ bufnr = event.buf })
            vim.lsp.inlay_hint.enable(not enabled, { bufnr = event.buf })
          end, "Toggle inlay hints")
          map("<leader>cd", vim.diagnostic.open_float, "Line diagnostics")

          if client:supports_method("textDocument/documentSymbol") then
            local ok, navic = pcall(require, "nvim-navic")
            if ok then
              navic.attach(client, event.buf)
              vim.api.nvim_set_option_value(
                "winbar",
                "%{%v:lua.require'nvim-navic'.get_location()%}",
                { win = 0 }
              )
            end
          end

          if client:supports_method("textDocument/documentHighlight") then
            vim.api.nvim_create_autocmd({ "CursorHold", "CursorHoldI" }, {
              group = group,
              buffer = event.buf,
              callback = vim.lsp.buf.document_highlight,
            })
            vim.api.nvim_create_autocmd({ "CursorMoved", "CursorMovedI" }, {
              group = group,
              buffer = event.buf,
              callback = vim.lsp.buf.clear_references,
            })
          end
        end,
      })
    end,
  },
}
