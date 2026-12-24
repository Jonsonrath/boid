local M = {}
local map = vim.keymap.set

function M.toggle_maximize()
  if vim.t.ide_window_restore then
    vim.cmd(vim.t.ide_window_restore)
    vim.t.ide_window_restore = nil
    return
  end

  vim.t.ide_window_restore = vim.fn.winrestcmd()
  vim.cmd("wincmd |")
  vim.cmd("wincmd _")
end

map("n", "<C-h>", "<C-w>h", { desc = "Window left" })
map("n", "<C-j>", "<C-w>j", { desc = "Window down" })
map("n", "<C-k>", "<C-w>k", { desc = "Window up" })
map("n", "<C-l>", "<C-w>l", { desc = "Window right" })

map("n", "<C-Up>", "<cmd>resize +2<cr>", { desc = "Increase window height" })
map("n", "<C-Down>", "<cmd>resize -2<cr>", { desc = "Decrease window height" })
map("n", "<C-Left>", "<cmd>vertical resize -2<cr>", { desc = "Decrease window width" })
map("n", "<C-Right>", "<cmd>vertical resize +2<cr>", { desc = "Increase window width" })

map("n", "<leader>ws", "<cmd>split<cr>", { desc = "Split below" })
map("n", "<leader>wv", "<cmd>vsplit<cr>", { desc = "Split right" })
map("n", "<leader>wc", "<cmd>close<cr>", { desc = "Close window" })
map("n", "<leader>wm", M.toggle_maximize, { desc = "Maximize/restore window" })

return M
