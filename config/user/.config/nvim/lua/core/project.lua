local M = {}

local general_markers = {
  ".git",
  "Cargo.toml",
  "Makefile",
  "package.json",
  "pyproject.toml",
  "requirements.txt",
  "justfile",
}

local function start_path(bufnr)
  local name = vim.api.nvim_buf_get_name(bufnr or 0)
  if name == "" then
    return vim.uv.cwd()
  end

  return vim.fs.dirname(vim.fs.normalize(name))
end

---Return one stable project root for pickers, terminals, LSP, and project tools.
---@param bufnr? integer
---@return string
function M.root(bufnr)
  local start = start_path(bufnr)
  if not start or start == "" then
    return vim.uv.cwd()
  end

  -- A Go workspace intentionally wins over a nested module.
  local root = vim.fs.root(start, { "go.work" })
    or vim.fs.root(start, { "go.mod" })
    or vim.fs.root(start, general_markers)

  return root or vim.uv.cwd()
end

function M.setup()
  local group = vim.api.nvim_create_augroup("IdeProjectRoot", { clear = true })
  vim.api.nvim_create_autocmd({ "BufEnter", "BufFilePost" }, {
    group = group,
    callback = function(args)
      if vim.bo[args.buf].buftype == "" then
        vim.b[args.buf].project_root = M.root(args.buf)
      end
    end,
  })

  vim.api.nvim_create_user_command("ProjectRoot", function()
    vim.notify(M.root(), vim.log.levels.INFO, { title = "Project root" })
  end, { desc = "Show the current project root" })
end

M.setup()

return M
