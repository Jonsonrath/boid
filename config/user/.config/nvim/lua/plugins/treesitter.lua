local parsers = {
  "bash",
  "c",
  "cpp",
  "go",
  "gomod",
  "gosum",
  "gowork",
  "json",
  "lua",
  "markdown",
  "markdown_inline",
  "python",
  "qmljs",
  "query",
  "rust",
  "toml",
  "vim",
  "vimdoc",
  "yaml",
}

return {
  {
    "nvim-treesitter/nvim-treesitter",
    lazy = false,
    build = ":TSUpdate",
    config = function()
      -- The 0.12 rewrite uses Neovim's native highlighting API. Install only
      -- parsers that are missing and keep experimental indentation disabled.
      local missing = vim.iter(parsers):filter(function(parser)
        return #vim.api.nvim_get_runtime_file("parser/" .. parser .. ".so", false) == 0
      end):totable()
      if #missing > 0 then
        require("nvim-treesitter").install(missing)
      end

      vim.api.nvim_create_autocmd("FileType", {
        group = vim.api.nvim_create_augroup("ide-treesitter", { clear = true }),
        pattern = {
          "bash",
          "c",
          "cpp",
          "go",
          "gomod",
          "gosum",
          "gowork",
          "json",
          "jsonc",
          "lua",
          "markdown",
          "python",
          "qml",
          "qmljs",
          "query",
          "rust",
          "sh",
          "toml",
          "vim",
          "yaml",
        },
        callback = function()
          pcall(vim.treesitter.start)
        end,
      })
    end,
  },
}
