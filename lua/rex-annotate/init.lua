-- rex-annotate: annotate terminal selections in Rex and paste them as Markdown.
-- Every store operation goes through the bin/rex-annotate command. This module
-- makes the Rex calls: it copies the selection, looks up names, opens windows,
-- pastes, binds keys and decides what Cmd+S means.

local M = {}

local TERMINAL = "com.superlogical.terminal"
local SHELL = "com.superlogical.terminal.shell"
local SAVE_KEY = "\19" -- Ctrl+S, the save key of both windows
local LABELS = { annotate = "rex-annotate", manager = "rex-annotate manager" }
-- Runs a window's program, its arguments, then closes the window's block. Rex returns the focus to the
-- pane you came from when a block is closed, but not when its program exits. After an error the block
-- stays open, so the message can be read. exit 0 lets Rex remove the block if the close fails.
local RUN_THEN_CLOSE = '"$@" || exit; '
  .. '"$REX_BIN_DIR/rex" --autostart=false --timeout 2s block close "$REX_BLOCK" >/dev/null 2>&1; exit 0'

local function module_dir()
  local src = (debug and debug.getinfo(1, "S").source) or ""
  src = src:gsub("^@", "")
  return src:match("^(.*)/[^/]*$") or "."
end

M.defaults = {
  keys = {
    annotate = "cmd+a",
    manager = "cmd+shift+a",
    send = "cmd+s",
    paste = "cmd+shift+s",
  },
  -- The CLI sits two levels up from lua/rex-annotate/, both in a release and in a
  -- source checkout, where install.sh builds it. The path goes through the
  -- installed symlink, if there is one, and the system resolves ".." from its target.
  bin = module_dir() .. "/../../bin/rex-annotate",
  data_dir = nil, -- store directory; the CLI's default when nil
  bounds = {
    annotate = { 0.15, 0.15, 0.7, 0.6 },
    manager = { 0.06, 0.06, 0.88, 0.88 },
  },
}

local cfg = M.defaults

local function merge(base, over)
  local out = {}
  for k, v in pairs(base) do
    out[k] = v
  end
  for k, v in pairs(over or {}) do
    if type(v) == "table" and type(base[k]) == "table" and #v == 0 then
      out[k] = merge(base[k], v)
    else
      out[k] = v
    end
  end
  return out
end

local function command(name, ctx, extra)
  local file = io.open(cfg.bin)
  if not file then
    error("rex-annotate: its program is missing from " .. cfg.bin
      .. ". Reinstall rex-annotate, or run install.sh in a source checkout.")
  end
  file:close()
  local argv = { cfg.bin }
  if cfg.data_dir then
    argv[#argv + 1] = "--data-dir"
    argv[#argv + 1] = cfg.data_dir
  end
  for _, a in ipairs({ name, "--session", ctx.session_id }) do
    argv[#argv + 1] = a
  end
  if name ~= "render" then -- the only command that takes no block
    argv[#argv + 1] = "--block"
    argv[#argv + 1] = ctx.block_id
  end
  for _, a in ipairs(extra or {}) do
    argv[#argv + 1] = a
  end
  return argv
end

local function run(ctx, name, extra)
  local r, err = rex.exec(command(name, ctx, extra), { timeout = 20 })
  if not r then
    error("rex-annotate: " .. tostring(err))
  end
  if not r.ok then
    error("rex-annotate " .. name .. " failed: " .. ((r.stderr ~= "" and r.stderr) or r.stdout or ""))
  end
  return r.stdout or ""
end

-- The path in a file:// URL, with %XX escapes decoded.
local function url_path(url)
  local path = url:match("^file://[^/]*(/.*)$") or url
  return (path:gsub("%%(%x%x)", function(h)
    return string.char(tonumber(h, 16))
  end))
end

local function block_call(ctx, method)
  local ok, res = pcall(rex.block.call, TERMINAL, method, { block_id = ctx.block_id })
  return ok and res or nil
end

-- What Rex knows about the focused block: the session's label, the block's
-- label, title and directory, and its window. One session.view call gives
-- the labels and the window.
local function where(ctx)
  local session = { id = ctx.session_id, label = "" }
  local block = { id = ctx.block_id }
  local view = rex.call("session.view", { session_id = ctx.session_id })
  if view then
    session.label = view.label or ""
    for i, w in ipairs(view.windows or {}) do
      for _, layer in ipairs(w.layers or {}) do
        for _, b in ipairs(layer.blocks or {}) do
          if b.block_id == ctx.block_id then
            block.label = b.label or ""
            block.window = { id = w.window_id, label = w.label or "", index = i }
          end
        end
      end
    end
  end
  return session, block
end

-- The title and directory cost one call each, so only the windows that show
-- them ask.
local function details(ctx, block)
  local t = block_call(ctx, "title")
  block.title = (t and t.title) or ""
  local p = block_call(ctx, "process")
  local cwd = p and p.foreground and p.foreground.cwd
  if not cwd or cwd == "" then
    local pw = block_call(ctx, "pwd")
    cwd = (pw and pw.pwd and pw.pwd ~= "") and url_path(pw.pwd) or ""
  end
  block.cwd = cwd
  return block
end

local function is_ours(block)
  return block.label == LABELS.annotate or block.label == LABELS.manager
end

-- Whether a client can copy a terminal's selection. The app can; a command-line
-- connection (an action run with `rex do`) can't, and asking it would only wait
-- for the timeout.
local function can_copy(client_id)
  local ok, res = pcall(rex.call, "client.inspect", { client_id = client_id })
  if not ok or not res then
    return false
  end
  for _, a in ipairs(res.actions or {}) do
    if a.name == "pane.copy" then
      return true
    end
  end
  return false
end

-- Ask the app to copy the focused terminal's selection, and wait until it has.
-- Without an app there is nothing to copy with; the clipboard then holds
-- whatever was copied last.
local function copy_selection(ctx)
  if not ctx.client_id or not can_copy(ctx.client_id) then
    return
  end
  pcall(rex.call, "client.perform", { client_id = ctx.client_id, action = "pane.copy", timeout_ms = 3000 })
end

local function open(ctx, kind)
  if not ctx.block_id then
    error("rex-annotate: no focused block")
  end
  local session, block = where(ctx)
  if is_ours(block) then
    return nil
  end
  local extra = {}
  if kind == "annotate" then
    copy_selection(ctx)
    details(ctx, block)
    extra = { "--context", rex.json.encode({ session = session, block = block }) }
  end
  local argv = { "/bin/sh", "-c", RUN_THEN_CLOSE, "rex-annotate" }
  for _, a in ipairs(command(kind, ctx, extra)) do
    argv[#argv + 1] = a
  end
  local res, err = rex.session.new_layer({
    session_id = ctx.session_id,
    window_id = block.window and block.window.id,
    bounds = cfg.bounds[kind],
    focus = true,
    layout = rex.layout.block({
      flavor = SHELL,
      label = LABELS[kind],
      options = { command = argv },
    }),
  })
  if not res then
    error("rex-annotate: could not open the window: " .. tostring(err))
  end
  return { layer_id = res.layer_id }
end

local function paste(ctx, send)
  if not ctx.block_id then
    error("rex-annotate: no focused block")
  end
  local session, block = where(ctx)
  if is_ours(block) then
    -- Terminals never see Cmd keys, so pass Cmd+S on as the windows' save key.
    if send then
      rex.block.call(TERMINAL, "write", { block_id = ctx.block_id, data = SAVE_KEY })
    end
    return nil
  end
  local pending = rex.json.decode(run(ctx, "render", { "--json" }))
  if not pending.ids or #pending.ids == 0 then
    return { message = "No pending annotations in this session." }
  end
  local ok, err = rex.call("block.event", {
    session_id = ctx.session_id,
    block_id = ctx.block_id,
    event = { type = "paste", payload = { text = pending.text } },
  })
  if not ok then
    error("rex-annotate: could not paste: " .. tostring(err))
  end
  local sent, enter_err = false, nil
  if send then
    sent, enter_err = rex.call("block.event", {
      session_id = ctx.session_id,
      block_id = ctx.block_id,
      event = { type = "key", payload = { key = "enter" } },
    })
  end
  -- The text is in the block, so the annotations move to history even if Enter
  -- failed; otherwise the next paste would repeat them.
  details(ctx, block)
  local extra = { "--context", rex.json.encode({ session = session, block = block }), "--ids" }
  for _, id in ipairs(pending.ids) do
    extra[#extra + 1] = id
  end
  if sent then
    extra[#extra + 1] = "--sent"
  end
  local done = rex.json.decode(run(ctx, "move-to-history", extra))
  if send and not sent then
    error("rex-annotate: pasted, but could not press Enter: " .. tostring(enter_err))
  end
  return { message = string.format("Pasted %d into %s%s.", done.moved or 0, done.into_name or ctx.block_id,
    send and " and sent" or "") }
end

local ACTIONS = {
  {
    key = "annotate",
    name = "rex_annotate",
    title = "Annotate Selection",
    description = "Add a comment to the selected text and keep it for pasting later.",
    run = function(ctx)
      return open(ctx, "annotate")
    end,
  },
  {
    key = "manager",
    name = "rex_annotate_manager",
    title = "Manage Annotations",
    description = "Browse, edit, copy, paste and restore annotations.",
    run = function(ctx)
      return open(ctx, "manager")
    end,
  },
  {
    key = "send",
    name = "rex_annotate_send",
    title = "Paste and Send Annotations",
    description = "Paste this session's pending annotations into the focused block and press Enter. Saves in the annotate window.",
    run = function(ctx)
      return paste(ctx, true)
    end,
  },
  {
    key = "paste",
    name = "rex_annotate_paste",
    title = "Paste Annotations",
    description = "Paste this session's pending annotations into the focused block without pressing Enter.",
    run = function(ctx)
      return paste(ctx, false)
    end,
  },
}

function M.setup(opts)
  cfg = merge(M.defaults, opts)
  for _, a in ipairs(ACTIONS) do
    rex.action({
      name = a.name,
      title = a.title,
      description = a.description,
      category = "Annotate",
      keywords = "annotate annotation comment selection",
      run = a.run,
    })
    local key = cfg.keys[a.key]
    if key then
      rex.bind(key, a.name)
    end
  end
  return M
end

return M
