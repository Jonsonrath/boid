local M = {}

local function root()
  return require("core.project").root(0)
end

local function package_dir()
  local name = vim.api.nvim_buf_get_name(0)
  if vim.bo.filetype == "go" and name ~= "" then
    return vim.fs.dirname(name)
  end
  return root()
end

local function command_string(command)
  return table.concat(vim.tbl_map(vim.fn.shellescape, command), " ")
end

local function terminal(command, cwd, title)
  local Terminal = require("toggleterm.terminal").Terminal
  Terminal:new({
    cmd = command_string(command),
    close_on_exit = false,
    count = vim.v.count > 0 and vim.v.count or nil,
    dir = cwd,
    direction = "float",
    display_name = title,
    hidden = true,
  }):toggle()
end

local function quickfix_items(output, cwd)
  local items = {}
  for _, line in ipairs(vim.split(output, "\n", { plain = true, trimempty = true })) do
    local file, lnum, col, message = line:match("^%s*(.-):(%d+):(%d+):%s*(.*)$")
    if not file then
      file, lnum, message = line:match("^%s*(.-):(%d+):%s*(.*)$")
    end
    if file then
      if not vim.startswith(file, "/") then
        file = vim.fs.joinpath(cwd, file)
      end
      table.insert(items, {
        filename = file,
        lnum = tonumber(lnum),
        col = tonumber(col) or 1,
        text = message,
      })
    else
      table.insert(items, { text = line })
    end
  end
  return items
end

local function quickfix(command, cwd, title)
  if vim.fn.executable(command[1]) ~= 1 then
    vim.notify(command[1] .. " is not available on PATH", vim.log.levels.WARN)
    return
  end

  vim.notify(title .. " started", vim.log.levels.INFO)
  vim.system(command, { cwd = cwd, text = true }, function(result)
    vim.schedule(function()
      local output = table.concat({ result.stdout or "", result.stderr or "" }, "\n")
      vim.fn.setqflist({}, " ", {
        title = title,
        items = quickfix_items(output, cwd),
      })
      if result.code == 0 then
        vim.notify(title .. " passed", vim.log.levels.INFO)
      else
        vim.notify(title .. " failed; see quickfix", vim.log.levels.ERROR)
        vim.cmd("cwindow")
      end
    end)
  end)
end

function M.organize_imports(bufnr, timeout_ms)
  bufnr = bufnr or 0
  if vim.bo[bufnr].filetype ~= "go" or vim.fn.executable("goimports") == 1 then
    return
  end

  local client = vim.lsp.get_clients({ bufnr = bufnr, name = "gopls" })[1]
  if not client then
    return
  end

  local params = vim.lsp.util.make_range_params(0, client.offset_encoding)
  params.context = { only = { "source.organizeImports" }, diagnostics = {} }
  local response = client:request_sync("textDocument/codeAction", params, timeout_ms or 300, bufnr)
  if not response or response.err then
    return
  end

  for _, action in ipairs(response.result or {}) do
    if action.edit then
      vim.lsp.util.apply_workspace_edit(action.edit, client.offset_encoding)
    end
    if type(action.command) == "table" then
      client:exec_cmd(action.command, { bufnr = bufnr })
    elseif type(action.command) == "string" then
      client:exec_cmd(action, { bufnr = bufnr })
    end
  end
end

function M.setup()
  vim.api.nvim_create_user_command("GoRunPackage", function()
    terminal({ "go", "run", "." }, package_dir(), "go run .")
  end, { desc = "Run the current Go package" })
  vim.api.nvim_create_user_command("GoRunFile", function()
    local file = vim.api.nvim_buf_get_name(0)
    if vim.bo.filetype ~= "go" or file == "" then
      vim.notify("Open a Go file first", vim.log.levels.WARN)
      return
    end
    terminal({ "go", "run", file }, package_dir(), "go run " .. vim.fn.fnamemodify(file, ":t"))
  end, { desc = "Run the current Go file" })
  vim.api.nvim_create_user_command("GoTestPackage", function()
    quickfix({ "go", "test", "." }, package_dir(), "go test (package)")
  end, { desc = "Test the current Go package" })
  vim.api.nvim_create_user_command("GoTestAll", function()
    quickfix({ "go", "test", "./..." }, root(), "go test ./...")
  end, { desc = "Test all Go packages" })
  vim.api.nvim_create_user_command("GoBuild", function()
    quickfix({ "go", "build", "./..." }, root(), "go build ./...")
  end, { desc = "Build all Go packages" })
  vim.api.nvim_create_user_command("GoVet", function()
    quickfix({ "go", "vet", "./..." }, root(), "go vet ./...")
  end, { desc = "Vet all Go packages" })

  local map = vim.keymap.set
  map("n", "<leader>Gr", "<cmd>GoRunPackage<cr>", { desc = "Run package" })
  map("n", "<leader>Gf", "<cmd>GoRunFile<cr>", { desc = "Run file" })
  map("n", "<leader>Gp", "<cmd>GoTestPackage<cr>", { desc = "Test package" })
  map("n", "<leader>Ga", "<cmd>GoTestAll<cr>", { desc = "Test all packages" })
  map("n", "<leader>Gb", "<cmd>GoBuild<cr>", { desc = "Build all packages" })
  map("n", "<leader>Gv", "<cmd>GoVet<cr>", { desc = "Vet all packages" })
end

return M
