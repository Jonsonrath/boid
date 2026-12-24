local M = {}

local function modified_action(bufnr)
  if not vim.bo[bufnr].modified then
    return true
  end

  local name = vim.fn.fnamemodify(vim.api.nvim_buf_get_name(bufnr), ":t")
  if name == "" then
    name = "[No Name]"
  end

  local choice = vim.fn.confirm(
    ("Save changes to %s?"):format(name),
    "&Save\n&Discard\n&Cancel",
    1
  )
  if choice == 1 then
    local ok, err = pcall(vim.api.nvim_buf_call, bufnr, function()
      vim.cmd("write")
    end)
    if not ok then
      vim.notify(err, vim.log.levels.ERROR, { title = "Buffer not deleted" })
      return false
    end
  elseif choice == 2 then
    vim.bo[bufnr].modified = false
  else
    return false
  end

  return true
end

function M.delete(bufnr)
  bufnr = bufnr or vim.api.nvim_get_current_buf()
  if not vim.api.nvim_buf_is_valid(bufnr) or not modified_action(bufnr) then
    return false
  end

  local ok, bufremove = pcall(require, "mini.bufremove")
  if ok then
    bufremove.delete(bufnr, false)
  else
    vim.cmd("bdelete " .. bufnr)
  end
  return true
end

function M.delete_others()
  local current = vim.api.nvim_get_current_buf()
  for _, info in ipairs(vim.fn.getbufinfo({ buflisted = 1 })) do
    if info.bufnr ~= current and vim.api.nvim_buf_is_valid(info.bufnr) then
      if not M.delete(info.bufnr) then
        return
      end
    end
  end
end

function M.pick()
  if vim.fn.exists(":BufferLinePick") == 2 then
    vim.cmd("BufferLinePick")
    return
  end

  local choices = {}
  for _, info in ipairs(vim.fn.getbufinfo({ buflisted = 1 })) do
    table.insert(choices, info.bufnr)
  end
  vim.ui.select(choices, {
    prompt = "Switch buffer",
    format_item = function(bufnr)
      return vim.fn.fnamemodify(vim.api.nvim_buf_get_name(bufnr), ":~:.")
    end,
  }, function(bufnr)
    if bufnr then
      vim.api.nvim_set_current_buf(bufnr)
    end
  end)
end

return M
