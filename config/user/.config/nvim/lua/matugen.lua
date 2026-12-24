 local M = {}

function M.setup()
  require('base16-colorscheme').setup({
    base00 = '#1a241a',
    base01 = '#222f22',
    base02 = '#2b3b2b',
    base03 = '#606f5f',
    base04 = '#afb6af',
    base05 = '#f2f3f2',
    base06 = '#f2f3f2',
    base07 = '#f2f3f2',
    base08 = '#fd4663',
    base09 = '#66cccc',
    base0A = '#5cd69a',
    base0B = '#67e467',
    base0C = '#96e9e9',
    base0D = '#93ec93',
    base0E = '#96e9c0',
    base0F = '#bef4d9',
  })

  local hi = function(group, opts)
    vim.api.nvim_set_hl(0, group, opts)
  end

  -- telescope.nvim
  hi('TelescopeNormal',         { fg = '#f2f3f2',          bg = '#1a241a' })
  hi('TelescopeBorder',         { fg = '#606f5f',             bg = '#1a241a' })
  hi('TelescopePromptNormal',   { fg = '#f2f3f2',          bg = '#1a241a' })
  hi('TelescopePromptBorder',   { fg = '#606f5f',             bg = '#1a241a' })
  hi('TelescopePromptPrefix',   { fg = '#67e467',             bg = '#1a241a' })
  hi('TelescopePromptCounter',  { fg = '#afb6af',  bg = '#1a241a' })
  hi('TelescopePromptTitle',    { fg = '#1a241a',             bg = '#67e467' })
  hi('TelescopePreviewTitle',   { fg = '#1a241a',             bg = '#5cd69a' })
  hi('TelescopeResultsTitle',   { fg = '#1a241a',             bg = '#66cccc' })
  hi('TelescopeSelection',      { fg = '#f2f3f2',          bg = '#2b3b2b' })
  hi('TelescopeSelectionCaret', { fg = '#67e467',             bg = '#2b3b2b' })
  hi('TelescopeMatching',       { fg = '#67e467',             bold = true })

  -- mini.pick
  hi('MiniPickNormal',         { fg = '#f2f3f2',          bg = '#1a241a' })
  hi('MiniPickBorder',         { fg = '#606f5f',             bg = '#1a241a' })
  hi('MiniPickPrompt',   { fg = '#f2f3f2',          bg = '#1a241a' })
  hi('MiniPickPromptPrefix',   { fg = '#67e467',             bg = '#1a241a' })
  hi('MiniPickBorderText',    { fg = '#1a241a',             bg = '#67e467' })
  hi('MiniPickMatchCurrent',      { fg = '#f2f3f2',          bg = '#2b3b2b' })
  hi('MiniPickPromptCaret', { fg = '#67e467',             bg = '#2b3b2b' })
  hi('MiniPickMatchRanges',       { fg = '#67e467',             bold = true })
end

-- Register a signal handler for SIGUSR1 (matugen updates).
-- The handler re-requires this module, which re-runs the code below, so the
-- previous handle is stopped first; otherwise handlers double on every signal.
if _G.__matugen_signal then
  _G.__matugen_signal:stop()
  _G.__matugen_signal:close()
end

local signal = vim.uv.new_signal()
_G.__matugen_signal = signal
signal:start(
  'sigusr1',
  vim.schedule_wrap(function()
    package.loaded['matugen'] = nil
    require('matugen').setup()
  end)
)

return M
