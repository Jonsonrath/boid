local function project_root()
  return require("core.project").root(0)
end

local function picker(name, options)
  return function()
    local builtin = require("telescope.builtin")
    local opts = type(options) == "function" and options() or options
    if opts == false then
      return
    end
    builtin[name](opts)
  end
end

return {
  "nvim-telescope/telescope.nvim",
  cmd = "Telescope",
  keys = {
      { "<leader>ff", picker("find_files", function() return { cwd = project_root() } end), desc = "Find project files" },
      { "<leader>fF", picker("find_files", function() return { cwd = vim.fn.getcwd() } end), desc = "Find files in cwd" },
      { "<leader>fg", picker("live_grep", function() return { cwd = project_root() } end), desc = "Grep project" },
      { "<leader>fG", picker("live_grep", { grep_open_files = true }), desc = "Grep open files" },
      { "<leader>f/", picker("current_buffer_fuzzy_find"), desc = "Search current buffer" },
      { "<leader>fb", picker("buffers"), desc = "Open buffers" },
      { "<leader>fr", picker("oldfiles"), desc = "Recent files" },
      { "<leader>fp", picker("commands"), desc = "Command palette" },
      { "<leader>fk", picker("keymaps"), desc = "Keymaps" },
      { "<leader>fh", picker("help_tags"), desc = "Help tags" },
      { "<leader>fs", picker("lsp_document_symbols"), desc = "Document symbols" },
      { "<leader>fS", picker("lsp_dynamic_workspace_symbols"), desc = "Workspace symbols" },
      { "<leader>fd", picker("diagnostics"), desc = "Diagnostics" },
      { "<leader>cr", picker("lsp_references"), desc = "References" },
      { "<leader>gf", picker("git_files", function() return { cwd = project_root() } end), desc = "Git files" },
      { "<leader>gc", picker("git_commits", function() return { cwd = project_root() } end), desc = "Git commits" },
      { "<leader>gs", picker("git_status", function() return { cwd = project_root() } end), desc = "Git status" },
      {
        "<leader>fw",
        picker("grep_string", function() return { cwd = project_root(), search = vim.fn.expand("<cword>") } end),
        desc = "Search word in project",
      },
  },
  dependencies = { "nvim-lua/plenary.nvim" },
  opts = {
    defaults = {
      prompt_prefix = "  ",
      selection_caret = "  ",
      sorting_strategy = "ascending",
      layout_config = {
        prompt_position = "top",
      },
      file_ignore_patterns = { "%.git/", "node_modules/", "vendor/" },
    },
  },
}
