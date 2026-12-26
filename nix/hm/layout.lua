-- strata's layout (#442): places a project's windows by kind. The agent
-- window takes the main area on the left; designs, terminals and other
-- windows stack in a side column beside it. With `side_visible` set (1 on a
-- small screen), the side column shows that many at once and the rest wait
-- off-screen, a key away (strata-shell's badge counts them,
-- shell/layout/SlotBadge.qml).
--
-- Registered as `lua:strata` (`general.layout`). The home-manager module
-- prepends `local options = {...}` (nix/hm/hyprland.nix); the check in
-- nix/tests/layout.nix runs this file under a plain Lua with a stub `hl`.
--
-- What Hyprland 0.57.2 does with a Lua layout, seen in a VM (the #442
-- spike), not only read from its stubs:
--   - `ctx.targets` are the workspace's tiled windows in a list: a new one
--     is appended, `movewindow` swaps neighbours in it. Floating windows are
--     not in it. Each workspace (special ones too) is recalculated on its own.
--   - Recalculated when a window maps, unmaps, moves workspace or floats,
--     and after a `layoutmsg`; not on a focus change. (After a tag change
--     too, it seemed, but a resize followed it in the spike.)
--   - Fullscreen and maximize are Hyprland's: a fullscreen window keeps its
--     screen whatever box it is given here.
--   - Dragging a border, or `resizeactive`, changes nothing: the layout is
--     told nothing but "recalculate". The ratio is changed with keys.
--   - The border is drawn inside the box.
--   - Of tiled windows given the same box, the one focused last is drawn
--     on top, and `alter_zorder` does not change that (it is for floating
--     windows). A design maps without taking focus, so it could not be
--     shown by stacking: a hidden side window is placed off-screen instead,
--     at the slot's size (so showing it does not resize it), and focusing
--     one from anywhere (a notification, a dispatch) brings it in.
--   - A window placed somewhere new slides there with the `windowsMove`
--     animation, from wherever it was: one parked far away flies in from
--     there, overshooting by the curve's overshoot of that whole distance.
--     So hidden windows wait just past the screen's top and bottom edges,
--     in the column's order, and stepping through the column slides it by
--     one slot. Only where that would put a window on another monitor
--     (stacked above or below) does it wait far away instead.
--   - A window rule matching the agent window's title (`^Agents · `) does
--     not tag it, so kinds are matched here, by class and title, and a
--     `strata-<kind>` tag (from a rule of the user's own) wins over both.
--   - `hl.dispatch` works inside `layout_msg`.
--   - `hl.on("window.active")` runs on every focus change.

local options = options or {}
local ratio_default = options.ratio or 0.6
local side_visible = options.side_visible or 0
local agent_title_prefix = options.agent_title_prefix or "Agents · "
local design_class = options.design_class or "strata-design"
local terminal_class = options.terminal_class or "Alacritty"

local RATIO_MIN, RATIO_MAX = 0.2, 0.8

local M = {}

-- Per workspace name: ratio, main (address of a window swapped into the
-- main area), shown (the first side window shown), order (the side
-- column's addresses, in order), seen (addresses already placed once), and
-- last (the most recent arrangement, for the keys).
M.state = {}

local function workspace_state(name)
  local st = M.state[name]
  if st == nil then
    st = { order = {}, seen = {} }
    M.state[name] = st
  end
  return st
end

local function tag_list(tags)
  if type(tags) == "table" then
    return tags
  end
  local out = {}
  if type(tags) == "string" then
    for tag in tags:gmatch("[^,%s]+") do
      out[#out + 1] = tag
    end
  end
  return out
end

-- A window's kind: "agent", "design", "terminal" or "other".
function M.kind(w)
  for _, tag in ipairs(tag_list(w.tags)) do
    -- A tag set by a rule is reported with a trailing `*`.
    local kind = tag:gsub("%*$", ""):match("^strata%-(%a+)$")
    if kind == "agent" or kind == "design" or kind == "terminal" or kind == "other" then
      return kind
    end
  end
  local title = w.initial_title ~= nil and w.initial_title ~= "" and w.initial_title or w.title or ""
  if title:sub(1, #agent_title_prefix) == agent_title_prefix or (w.title or ""):sub(1, #agent_title_prefix) == agent_title_prefix then
    return "agent"
  end
  if w.class == design_class then
    return "design"
  end
  if w.class == terminal_class then
    return "terminal"
  end
  return "other"
end

local RANK = { agent = 0, design = 1, terminal = 2, other = 3 }

local function round(v)
  return math.floor(v + 0.5)
end

-- `n` rows of `box`, edge to edge in whole pixels.
local function rows(box, n)
  local out = {}
  for i = 1, n do
    local top = box.y + round(box.h * (i - 1) / n)
    local bottom = box.y + round(box.h * i / n)
    out[i] = { x = box.x, y = top, w = box.w, h = bottom - top }
  end
  return out
end

local function index_of(list, value)
  for i, v in ipairs(list) do
    if v == value then
      return i
    end
  end
  return nil
end

-- The side column's order: the order kept so far, then each new window
-- before the first one of a later kind (designs, then terminals, then the
-- rest). Windows gone are dropped.
local function side_order(st, side)
  local present = {}
  for _, it in ipairs(side) do
    present[it.key] = it
  end
  local order = {}
  for _, key in ipairs(st.order) do
    if present[key] ~= nil then
      order[#order + 1] = key
      present[key] = false
    end
  end
  for _, it in ipairs(side) do
    if present[it.key] then
      local at = #order + 1
      for i, key in ipairs(order) do
        local other
        for _, o in ipairs(side) do
          if o.key == key then
            other = o
          end
        end
        if RANK[other.kind] > RANK[it.kind] then
          at = i
          break
        end
      end
      table.insert(order, at, it.key)
    end
  end
  st.order = order
  return order
end

-- How far below the area a hidden side window waits when the spot beside
-- the screen is on another monitor: off every monitor.
M.HIDDEN_OFFSET = 100000

-- The gap between the screen's edge and the nearest hidden window, so no
-- edge of it shows past a bar or a reserved strip of the monitor.
M.HIDDEN_GAP = 200

local function overlaps(a, b)
  return a.x < b.x + b.w and b.x < a.x + a.w and a.y < b.y + b.h and b.y < a.y + a.h
end

-- The first of the `visible` side windows to show so that `key` is among
-- them, moving the run shown from `first` (a key, or nil) as little as it
-- can. The run never wraps around the column's end: the slots, top to
-- bottom, always show the column's order, so stepping through it moves the
-- windows up or down rather than shuffling them.
function M.reveal(order, first, key, visible)
  local at = index_of(order, key)
  if at == nil or #order == 0 then
    return first
  end
  local from = first and index_of(order, first) or nil
  if from == nil then
    from = at - visible + 1
  elseif at < from then
    from = at
  elseif at > from + visible - 1 then
    from = at - visible + 1
  end
  from = math.max(1, math.min(from, #order - visible + 1))
  return order[from]
end

-- Pure: the boxes for `items` ({key, kind}, in Hyprland's list order) in
-- `area`, with the workspace's state `st`, `visible` side windows shown
-- (0: all), `active` the focused window's key (or nil) and `elsewhere` the
-- other monitors' boxes (or nil), which no hidden window may land on.
-- Returns a list of {key, box, hidden}, the main window first.
function M.arrange(area, items, st, visible, active, elsewhere)
  visible = visible or side_visible
  if #items == 0 then
    st.last = nil
    return {}
  end
  local by_key = {}
  for _, it in ipairs(items) do
    by_key[it.key] = it
  end

  local main = st.main and by_key[st.main] or nil
  if main == nil then
    st.main = nil
    for _, it in ipairs(items) do
      if it.kind == "agent" then
        main = it
        break
      end
    end
  end
  main = main or items[1]

  local side = {}
  for _, it in ipairs(items) do
    if it ~= main then
      side[#side + 1] = it
    end
  end
  local order = side_order(st, side)

  -- In Hyprland's list order, so the last is the newest.
  local new = {}
  for _, it in ipairs(side) do
    if not st.seen[it.key] then
      new[#new + 1] = it.key
    end
  end
  local seen = {}
  for _, it in ipairs(items) do
    seen[it.key] = true
  end
  st.seen = seen

  if #order == 0 then
    st.last = { main = main.key, side = {}, shown = {} }
    st.shown = nil
    return { { key = main.key, box = area, hidden = false } }
  end

  local ratio = st.ratio or ratio_default
  local main_w = round(area.w * ratio)
  local out = { { key = main.key, box = { x = area.x, y = area.y, w = main_w, h = area.h }, hidden = false } }
  local column = { x = area.x + main_w, y = area.y, w = area.w - main_w, h = area.h }

  local shown = {}
  if visible <= 0 or visible >= #order then
    for i, box in ipairs(rows(column, #order)) do
      out[#out + 1] = { key = order[i], box = box, hidden = false }
      shown[#shown + 1] = order[i]
    end
    -- Kept for when the next window would hide one: the first shown.
    st.shown = order[1]
  else
    -- The newest window shows.
    local first = st.shown
    if #new > 0 then
      first = M.reveal(order, first, new[#new], visible)
    end
    if first == nil or index_of(order, first) == nil then
      first = M.reveal(order, nil, order[#order], visible)
    end
    -- But never so that the focused side window is hidden, after a window
    -- maps, closes or moves: the keys would go to a window off-screen. A
    -- design that maps while you type in a terminal waits instead, and the
    -- badge counts it.
    if active ~= nil and index_of(order, active) then
      first = M.reveal(order, first, active, visible)
    end
    first = M.reveal(order, first, first, visible)
    st.shown = first
    local function group(key)
      local at = index_of(order, key)
      local keys = {}
      for i = 1, visible do
        keys[i] = order[at + i - 1]
      end
      return keys
    end
    local slots = rows(column, visible)
    local visible_keys = {}
    for i, key in ipairs(group(first)) do
      visible_keys[key] = slots[i]
      shown[#shown + 1] = key
    end
    -- The hidden ones wait in the column's order just past the edges: those
    -- before the run above the screen, those after it below.
    local from = index_of(order, first)
    local s1 = slots[1]
    for i, key in ipairs(order) do
      if visible_keys[key] then
        out[#out + 1] = { key = key, box = visible_keys[key], hidden = false }
      else
        local y
        if i < from then
          y = area.y - M.HIDDEN_GAP - (from - i) * s1.h
        else
          y = area.y + area.h + M.HIDDEN_GAP + (i - from - visible) * s1.h
        end
        local box = { x = s1.x, y = y, w = s1.w, h = s1.h }
        for _, m in ipairs(elsewhere or {}) do
          if overlaps(box, m) then
            box.y = area.y + area.h + M.HIDDEN_OFFSET
            break
          end
        end
        out[#out + 1] = { key = key, box = box, hidden = true }
      end
    end
  end
  st.last = { main = main.key, side = order, shown = shown, visible = visible }
  return out
end

-- The next side window from `key` (`step` +1 or -1), wrapping; from the
-- main window, the first shown.
function M.step(st, key, step)
  local last = st.last
  if last == nil or #last.side == 0 then
    return nil
  end
  local at = index_of(last.side, key)
  if at == nil then
    return last.shown[1]
  end
  return last.side[(at - 1 + step) % #last.side + 1]
end

local function window_key(w)
  return w and w.address or nil
end

local function focus(address)
  hl.dispatch(hl.dsp.focus({ window = "address:" .. address }))
end

-- Hyprland's own focus by direction ("l", "r", "u" or "d"): what the keys
-- do past this workspace's edges, so they still reach another monitor.
local function focus_direction(dir)
  hl.dispatch(hl.dsp.focus({ direction = dir }))
end

local DIRECTIONS = { left = "l", l = "l", right = "r", r = "r", up = "u", u = "u", down = "d", d = "d" }

local function msg_direction(arg)
  return DIRECTIONS[arg]
end

-- `layoutmsg` (the keys in nix/hm/keymap.nix send these):
--   ratio +0.05 | ratio -0.05 | ratio 0.6   the main area's share
--   swap          the focused side window and the main one change places;
--                 from the main window, the agent window goes back to it
--   focus left|right|up|down   left: the main window; right: the side
--                 window shown; up/down: the previous or next side window,
--                 brought into the slot
--   move up|down  the focused side window one place up or down the column
--   refresh       nothing: Hyprland recalculates after any layoutmsg
function M.message(ws, active, msg)
  local st = workspace_state(ws)
  local verb, arg = msg:match("^%s*(%S+)%s*(.-)%s*$")
  if verb == "refresh" then
    return true
  end
  if verb == "ratio" then
    local n = tonumber(arg)
    if n == nil then
      return "ratio takes a number: ratio +0.05, ratio 0.6"
    end
    local current = st.ratio or ratio_default
    local value = (arg:match("^[+-]") and current + n) or n
    st.ratio = math.max(RATIO_MIN, math.min(RATIO_MAX, value))
    return true
  end
  local dir = msg_direction(arg)
  local last = st.last
  local key = window_key(active)
  if verb == "focus" and dir == nil then
    return "focus takes left, right, up or down"
  end
  -- Nothing tiled here (a floating window has focus): Hyprland's own
  -- directional focus, which also crosses to another monitor.
  if last == nil then
    if verb == "focus" then
      focus_direction(dir)
    end
    return true
  end
  if verb == "swap" then
    if key == nil or key == last.main then
      st.main = nil
    elseif index_of(last.side, key) then
      st.main = key
    end
    return true
  end
  if verb == "focus" then
    local target
    if dir == "l" then
      -- From the main window, left is past this workspace's edge.
      if key ~= nil and key == last.main then
        focus_direction(dir)
        return true
      end
      target = last.main
    elseif dir == "r" then
      -- From the side column (or with nothing beside the main window),
      -- right is past the edge.
      if (key ~= nil and key ~= last.main) or last.shown[1] == nil then
        focus_direction(dir)
        return true
      end
      target = last.shown[1]
    else
      -- Up and down move through the side column only.
      if key == nil or key == last.main then
        return true
      end
      target = M.step(st, key, dir == "d" and 1 or -1)
      if target ~= nil and not index_of(last.shown, target) then
        st.shown = M.reveal(last.side, st.shown, target, last.visible or 1)
      end
    end
    if target ~= nil and target ~= key then
      focus(target)
    end
    return true
  end
  if verb == "move" then
    local at = key and index_of(st.order, key) or nil
    if at == nil then
      return true
    end
    local to = at + (dir == "d" and 1 or -1)
    if to >= 1 and to <= #st.order then
      st.order[at], st.order[to] = st.order[to], st.order[at]
    end
    return true
  end
  return "unknown layoutmsg: " .. msg
end

local function targets_of(ctx)
  local items, targets, ws = {}, {}, nil
  for _, t in ipairs(ctx.targets) do
    local w = t.window
    if w ~= nil then
      ws = ws or (w.workspace and w.workspace.name) or ""
      local key = window_key(w)
      items[#items + 1] = { key = key, kind = M.kind(w) }
      targets[key] = t
    end
  end
  return items, targets, ws or ""
end

-- The boxes of the monitors other than the one `area` is on, in layout
-- coordinates. A monitor's width and height are its mode's pixels: kept as
-- they are, which is never smaller than its box in layout coordinates
-- (scale >= 1), so a spot that might be on it counts as on it.
function M.elsewhere(area, monitors)
  local out = {}
  local cx, cy = area.x + area.w / 2, area.y + area.h / 2
  for _, m in ipairs(monitors or {}) do
    local x, y, w, h = tonumber(m.x), tonumber(m.y), tonumber(m.width), tonumber(m.height)
    if x and y and w and h then
      local scale = tonumber(m.scale) or 1
      local own = cx >= x and cx < x + w / scale and cy >= y and cy < y + h / scale
      if not own then
        out[#out + 1] = { x = x, y = y, w = w, h = h }
      end
    end
  end
  return out
end

function M.recalculate(ctx)
  local items, targets, ws = targets_of(ctx)
  local active = hl.get_active_window and window_key(hl.get_active_window()) or nil
  local monitors = hl.get_monitors and hl.get_monitors() or {}
  local elsewhere = M.elsewhere(ctx.area, monitors)
  for _, p in ipairs(M.arrange(ctx.area, items, workspace_state(ws), side_visible, active, elsewhere)) do
    targets[p.key]:place(p.box)
  end
end

-- A side window waiting off-screen that is focused (by strata-core, a
-- notification, a click on nothing) is brought into the slot. Pure but for
-- the return: whether the workspace needs a recalculation.
function M.activated(w)
  if w == nil or w.workspace == nil then
    return false
  end
  local st = M.state[w.workspace.name]
  local key = window_key(w)
  if st == nil or st.last == nil or key == nil or st.shown == key then
    return false
  end
  if index_of(st.last.side, key) and not index_of(st.last.shown, key) then
    st.shown = M.reveal(st.last.side, st.shown, key, st.last.visible or 1)
    return true
  end
  return false
end

-- `ws`: the workspace Hyprland removed, or its name.
function M.forget(ws)
  local name = type(ws) == "table" and ws.name or ws
  if type(name) == "string" then
    M.state[name] = nil
  end
end

function M.layout_msg(ctx, msg)
  local _, _, ws = targets_of(ctx)
  local active = hl.get_active_window and hl.get_active_window() or nil
  return M.message(ws, active, msg)
end

if hl ~= nil and hl.layout ~= nil then
  hl.layout.register("strata", {
    recalculate = M.recalculate,
    layout_msg = M.layout_msg,
  })
  hl.on("window.active", function(w)
    if M.activated(w) then
      hl.dispatch(hl.dsp.layout("refresh"))
    end
  end)
  -- A workspace's state goes with it (a project closed, a space emptied).
  hl.on("workspace.removed", M.forget)
end

return M
