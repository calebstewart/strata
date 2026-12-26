-- strata's Hyprland layout (nix/hm/layout.lua, #442) under a plain Lua with
-- a stub `hl`: kinds, the boxes for a project's usual windows, the slot on a
-- small screen, the layout messages and the focus handler. Run by
-- nix/tests/layout.nix as `lua layout.lua <path to nix/hm/layout.lua>`.

local path = assert(arg[1], "usage: lua layout.lua <layout.lua>")
local source = assert(io.open(path)):read("a")

local failures = 0
local function check(name, ok, detail)
  if ok then
    print("ok   " .. name)
  else
    failures = failures + 1
    print("FAIL " .. name .. (detail and (": " .. detail) or ""))
  end
end

local function show(v)
  if type(v) ~= "table" then
    return tostring(v)
  end
  local keys = {}
  for k in pairs(v) do
    keys[#keys + 1] = k
  end
  table.sort(keys, function(a, b)
    return tostring(a) < tostring(b)
  end)
  local parts = {}
  for _, k in ipairs(keys) do
    parts[#parts + 1] = tostring(k) .. "=" .. show(v[k])
  end
  return "{" .. table.concat(parts, ", ") .. "}"
end

local function same(a, b)
  return show(a) == show(b)
end

-- A stub `hl`: records the registered layout, event handlers and dispatches.
local function stub_hl()
  local hl = { registered = {}, handlers = {}, dispatched = {}, active = nil }
  hl.layout = {
    register = function(name, provider)
      hl.registered[name] = provider
    end,
  }
  hl.on = function(event, fn)
    hl.handlers[event] = fn
  end
  -- Windows by address: a focus dispatched to one makes it the active
  -- window, as in Hyprland.
  hl.windows = {}
  hl.dispatch = function(d)
    hl.dispatched[#hl.dispatched + 1] = d
    local address = d.focus and d.focus:match("^address:(.*)$")
    if address and hl.windows[address] then
      hl.active = hl.windows[address]
    end
  end
  hl.get_active_window = function()
    return hl.active
  end
  hl.dsp = {
    focus = function(t)
      if t.window ~= nil then
        return { focus = t.window }
      end
      return { direction = t.direction }
    end,
    layout = function(msg)
      return { layout = msg }
    end,
  }
  return hl
end

-- The module, loaded as the home-manager module writes it: options first.
local function load_layout(options, hl)
  local env = setmetatable({ hl = hl }, { __index = _G })
  local chunk = assert(load("local options = " .. options .. "\n" .. source, "layout.lua", "t", env))
  return chunk()
end

local laptop = { x = 0, y = 0, w = 1504, h = 1003 }
local desk = { x = 2560, y = 0, w = 2560, h = 1440 }

local function boxes(out)
  local by = {}
  for _, p in ipairs(out) do
    by[p.key] = p
  end
  return by
end

------------------------------------------------------------------------
-- Kinds.

do
  local M = load_layout("{ terminal_class = 'Alacritty' }", nil)
  check("agent by title", M.kind({ class = "org.quickshell", title = "Agents · strata" }) == "agent")
  check(
    "agent by initial title, retitled since",
    M.kind({ class = "org.quickshell", initial_title = "Agents · strata", title = "x" }) == "agent"
  )
  check("design by class", M.kind({ class = "strata-design", title = "strata-design:abc" }) == "design")
  check("terminal by class", M.kind({ class = "Alacritty", title = "nvim" }) == "terminal")
  check("other", M.kind({ class = "firefox", title = "Docs" }) == "other")
  check("a strata- tag wins", M.kind({ class = "firefox", title = "x", tags = { "strata-terminal*" } }) == "terminal")
  check("tags as a string", M.kind({ class = "firefox", title = "x", tags = "foo, strata-design" }) == "design")
  check("an unknown strata- tag is ignored", M.kind({ class = "Alacritty", tags = { "strata-zone" } }) == "terminal")
end

------------------------------------------------------------------------
-- Boxes: the side column stacked (side_visible 0, the default).

do
  local M = load_layout("{ ratio = 0.6 }", nil)
  local st = { order = {}, seen = {} }

  local out = M.arrange(desk, { { key = "a", kind = "agent" } }, st, 0)
  check("the agent alone has the whole area", same(out[1].box, desk), show(out[1].box))

  out = M.arrange(desk, { { key = "a", kind = "agent" }, { key = "d1", kind = "design" } }, st, 0)
  local b = boxes(out)
  check("agent at 60%", same(b.a.box, { x = 2560, y = 0, w = 1536, h = 1440 }), show(b.a.box))
  check("the design beside it", same(b.d1.box, { x = 4096, y = 0, w = 1024, h = 1440 }), show(b.d1.box))

  -- A terminal, then a second design: designs stay above terminals.
  out = M.arrange(desk, {
    { key = "a", kind = "agent" },
    { key = "d1", kind = "design" },
    { key = "t1", kind = "terminal" },
  }, st, 0)
  out = M.arrange(desk, {
    { key = "a", kind = "agent" },
    { key = "d1", kind = "design" },
    { key = "t1", kind = "terminal" },
    { key = "d2", kind = "design" },
  }, st, 0)
  b = boxes(out)
  check("column order: designs, then terminals", same(st.order, { "d1", "d2", "t1" }), show(st.order))
  check(
    "three rows, edge to edge",
    b.d1.box.y == 0 and b.d2.box.y == b.d1.box.h and b.t1.box.y == b.d2.box.y + b.d2.box.h and b.t1.box.y + b.t1.box.h == 1440,
    show(out)
  )
  check("nothing hidden when stacked", not (b.d1.hidden or b.d2.hidden or b.t1.hidden))

  -- An other window goes after the terminals; the agent window is found
  -- wherever it is in Hyprland's list.
  local st2 = { order = {}, seen = {} }
  out = M.arrange(laptop, {
    { key = "o", kind = "other" },
    { key = "t", kind = "terminal" },
    { key = "a", kind = "agent" },
  }, st2, 0)
  check("the agent window takes the main area wherever it is listed", out[1].key == "a")
  check("other windows after terminals", same(st2.order, { "t", "o" }), show(st2.order))

  local st3 = { order = {}, seen = {} }
  out = M.arrange(laptop, { { key = "t", kind = "terminal" }, { key = "f", kind = "other" } }, st3, 0)
  check("no agent window: the first window has the main area", out[1].key == "t")

  check("no windows, no boxes", #M.arrange(laptop, {}, { order = {}, seen = {} }, 0) == 0)
end

------------------------------------------------------------------------
-- The slot (side_visible 1): one side window at a time.

do
  local M = load_layout("{ ratio = 0.55, side_visible = 1 }", nil)
  local st = { order = {}, seen = {} }
  local items = { { key = "a", kind = "agent" }, { key = "t1", kind = "terminal" } }
  M.arrange(laptop, items, st, 1, "t1")
  items[3] = { key = "d1", kind = "design" }

  -- A design maps while the agent window has focus: it takes the slot.
  local out = M.arrange(laptop, items, st, 1, "a")
  local b = boxes(out)
  check("a new design takes the slot", not b.d1.hidden and b.t1.hidden, show(out))
  check("the slot is full height", b.d1.box.h == laptop.h and b.d1.box.x == b.a.box.w)
  check(
    "a hidden window waits off-screen at the slot's size",
    b.t1.box.y >= laptop.y + laptop.h + M.HIDDEN_GAP and b.t1.box.w == b.d1.box.w and b.t1.box.h == b.d1.box.h,
    show(b.t1.box)
  )

  -- A design maps while the shown terminal has focus: it waits.
  local st2 = { order = {}, seen = {} }
  local items2 = { { key = "a", kind = "agent" }, { key = "t1", kind = "terminal" } }
  M.arrange(laptop, items2, st2, 1, "t1")
  items2[3] = { key = "d1", kind = "design" }
  b = boxes(M.arrange(laptop, items2, st2, 1, "t1"))
  check("a new design does not hide the focused terminal", not b.t1.hidden and b.d1.hidden)
  b = boxes(M.arrange(laptop, items2, st2, 1, "t1"))
  check("and stays hidden on the next recalculation", not b.t1.hidden and b.d1.hidden)

  -- The shown window closes: another takes the slot.
  local items3 = { { key = "a", kind = "agent" }, { key = "d1", kind = "design" } }
  b = boxes(M.arrange(laptop, items3, st2, 1, "a"))
  check("the remaining side window shows when the shown one closes", not b.d1.hidden)
  check("one side window left: nothing hidden", st2.last.shown[1] == "d1")

  -- side_visible 2 with three side windows: two rows, one hidden.
  local st3 = { order = {}, seen = {} }
  local out3 = M.arrange(desk, {
    { key = "a", kind = "agent" },
    { key = "d1", kind = "design" },
    { key = "d2", kind = "design" },
    { key = "t1", kind = "terminal" },
  }, st3, 2, nil)
  local hidden = 0
  for _, p in ipairs(out3) do
    if p.hidden then
      hidden = hidden + 1
    end
  end
  check("side_visible 2: two shown, one hidden", hidden == 1 and #st3.last.shown == 2, show(st3.last))

  -- side_visible 2: the focused side window is never the one hidden.
  local st4 = { order = {}, seen = {} }
  local four = {
    { key = "a", kind = "agent" },
    { key = "x", kind = "design" },
    { key = "y", kind = "design" },
    { key = "z", kind = "design" },
  }
  M.arrange(desk, four, st4, 2, "a")
  st4.shown = "x"
  b = boxes(M.arrange(desk, four, st4, 2, "y"))
  check("x and y shown, y focused", not b.x.hidden and not b.y.hidden and b.z.hidden, show(st4.last))
  -- y moves above x: the group from x would be {x, z}.
  st4.order = { "y", "x", "z" }
  b = boxes(M.arrange(desk, four, st4, 2, "y"))
  check("moving the focused window keeps it shown", not b.y.hidden, show(st4.last))
  -- The first shown closes while the second has focus.
  st4.order = { "x", "y", "z" }
  st4.shown = "x"
  M.arrange(desk, four, st4, 2, "y")
  b = boxes(M.arrange(desk, { four[1], four[3], four[4] }, st4, 2, "y"))
  check("closing the first shown keeps the focused one shown", not b.y.hidden, show(st4.last))

  -- side_visible 2: stepping through the column slides the run shown and
  -- never wraps it, so the slots keep the column's order.
  local hl5 = stub_hl()
  local M5 = load_layout("{ ratio = 0.6, side_visible = 2 }", hl5)
  local st5 = M5.state
  local ws = { name = "w" }
  local function run(active)
    local s = st5.w or { order = {}, seen = {} }
    st5.w = s
    local out = M5.arrange(desk, four, s, 2, active)
    local b = boxes(out)
    local keys = {}
    for _, k in ipairs(s.last.shown) do
      keys[#keys + 1] = k
    end
    return b, keys
  end
  run("a")
  st5.w.order = { "x", "y", "z" }
  st5.w.shown = "x"
  local b5, keys = run("y")
  check("x over y shown", same(keys, { "x", "y" }) and b5.x.box.y < b5.y.box.y, show(keys))
  M5.message("w", { address = "y", workspace = ws }, "focus down")
  b5, keys = run("z")
  check("down from the bottom slot: y moves up, z below it", same(keys, { "y", "z" }) and b5.y.box.y < b5.z.box.y, show(keys))
  M5.message("w", { address = "z", workspace = ws }, "focus down")
  b5, keys = run("x")
  check("down from the last: back to the top, in order", same(keys, { "x", "y" }) and b5.x.box.y < b5.y.box.y, show(keys))
  M5.message("w", { address = "x", workspace = ws }, "focus up")
  b5, keys = run("z")
  check("up from the first: the last two, in order", same(keys, { "y", "z" }) and b5.y.box.y < b5.z.box.y, show(keys))
  -- Focused from elsewhere: the run moves as little as it can.
  st5.w.shown = "x"
  run("x")
  check("a hidden window focused from elsewhere joins the run", M5.activated({ address = "z", workspace = ws }))
  _, keys = run("z")
  check("and the run slides to it", same(keys, { "y", "z" }), show(keys))
  -- A new window at the column's end: the run slides down to it.
  check("reveal clamps at the end", M5.reveal({ "p", "q", "r", "s" }, "p", "s", 2) == "r")
  check("reveal keeps a run that holds the key", M5.reveal({ "p", "q", "r", "s" }, "q", "r", 2) == "q")

  -- Hidden windows wait just past the edges, in the column's order, so a
  -- step slides the column by one slot rather than flying a window in.
  local five = {
    { key = "a", kind = "agent" },
    { key = "p", kind = "design" },
    { key = "q", kind = "design" },
    { key = "r", kind = "design" },
    { key = "s", kind = "design" },
  }
  local st6 = { order = {}, seen = {} }
  M5.arrange(desk, five, st6, 2, "a")
  st6.order = { "p", "q", "r", "s" }
  st6.shown = "q"
  local b6 = boxes(M5.arrange(desk, five, st6, 2, "q"))
  local slot_h = b6.q.box.h
  check("q and r shown", not b6.q.hidden and not b6.r.hidden and b6.p.hidden and b6.s.hidden)
  check("p waits just above the screen", b6.p.box.y == desk.y - M5.HIDDEN_GAP - slot_h, show(b6.p.box))
  check("s waits just below it", b6.s.box.y == desk.y + desk.h + M5.HIDDEN_GAP, show(b6.s.box))
  check("hidden windows keep the column's x and the slot's size", b6.p.box.x == b6.q.box.x and b6.s.box.h == slot_h)
  -- A monitor below this one: the spot below is on it, so s waits far away.
  local below = { { x = desk.x, y = desk.y + desk.h, w = desk.w, h = desk.h } }
  b6 = boxes(M5.arrange(desk, five, st6, 2, "q", below))
  check("a hidden window never lands on another monitor", b6.s.box.y >= desk.y + desk.h + M5.HIDDEN_OFFSET, show(b6.s.box))
  check("the spot above is still used", b6.p.box.y == desk.y - M5.HIDDEN_GAP - slot_h, show(b6.p.box))
  -- The other monitors, from hl.get_monitors(): this one (scaled) left out.
  local others = M5.elsewhere(desk, {
    { x = desk.x, y = desk.y, width = desk.w * 1.5, height = desk.h * 1.5, scale = 1.5 },
    { x = desk.x + desk.w, y = desk.y, width = 3840, height = 2160, scale = 1.5 },
    { name = "broken" },
  })
  check("the other monitors, without this one", #others == 1 and others[1].x == desk.x + desk.w and others[1].w == 3840, show(others))
end

------------------------------------------------------------------------
-- Messages and the focus handler, through the registered provider.

do
  local hl = stub_hl()
  local M = load_layout("{ ratio = 0.6, side_visible = 1 }", hl)
  local provider = hl.registered.strata
  check("registered as strata", provider ~= nil and provider.recalculate ~= nil and provider.layout_msg ~= nil)
  check("a focus handler", hl.handlers["window.active"] ~= nil)

  local placed = {}
  local function window(address, class, title)
    return { address = address, class = class, title = title, initial_title = title, workspace = { name = "strata" } }
  end
  local windows = {
    window("0xa", "org.quickshell", "Agents · strata"),
    window("0xt", "Alacritty", "zsh"),
    window("0xd", "strata-design", "strata-design:x"),
  }
  for _, w in ipairs(windows) do
    hl.windows[w.address] = w
  end
  local function ctx()
    local targets = {}
    for i, w in ipairs(windows) do
      targets[i] = {
        window = w,
        place = function(_, box)
          placed[w.address] = box
        end,
      }
    end
    return { area = { x = 0, y = 0, w = 1000, h = 800 }, targets = targets }
  end

  hl.active = windows[1]
  provider.recalculate(ctx())
  check("recalculate places every window", placed["0xa"] and placed["0xt"] and placed["0xd"])
  check("the agent window at 60%", placed["0xa"].w == 600, show(placed["0xa"]))
  local function off(box)
    return box.y + box.h <= 0 or box.y >= 800
  end
  check("the newest side window in the slot", placed["0xd"].y == 0 and off(placed["0xt"]))

  check("ratio +0.05", provider.layout_msg(ctx(), "ratio +0.05") == true)
  provider.recalculate(ctx())
  check("the agent window at 65%", placed["0xa"].w == 650, show(placed["0xa"]))
  provider.layout_msg(ctx(), "ratio +1")
  provider.recalculate(ctx())
  check("ratio is clamped", placed["0xa"].w == 800, show(placed["0xa"]))
  provider.layout_msg(ctx(), "ratio 0.5")
  provider.recalculate(ctx())
  check("ratio set outright", placed["0xa"].w == 500, show(placed["0xa"]))
  check("ratio without a number is an error", type(provider.layout_msg(ctx(), "ratio wide")) == "string")
  check("an unknown message is an error", type(provider.layout_msg(ctx(), "explode")) == "string")
  check("refresh", provider.layout_msg(ctx(), "refresh") == true)

  -- Focus: right from the agent window goes to the shown side window.
  hl.dispatched = {}
  provider.layout_msg(ctx(), "focus right")
  check("focus right: the shown side window", same(hl.dispatched, { { focus = "address:0xd" } }), show(hl.dispatched))

  -- Down from the shown design: the terminal comes into the slot.
  hl.active = windows[3]
  hl.dispatched = {}
  provider.layout_msg(ctx(), "focus down")
  provider.recalculate(ctx())
  check("focus down: the next side window", same(hl.dispatched, { { focus = "address:0xt" } }), show(hl.dispatched))
  check("and it is brought into the slot", placed["0xt"].y == 0 and off(placed["0xd"]))

  hl.active = windows[2]
  hl.dispatched = {}
  provider.layout_msg(ctx(), "focus left")
  check("focus left: the main window", same(hl.dispatched, { { focus = "address:0xa" } }), show(hl.dispatched))

  -- Past the workspace's edges, Hyprland's own focus, to another monitor.
  hl.active = windows[1]
  hl.dispatched = {}
  provider.layout_msg(ctx(), "focus left")
  check("focus left from the main window: Hyprland's", same(hl.dispatched, { { direction = "l" } }), show(hl.dispatched))
  hl.active = windows[2]
  hl.dispatched = {}
  provider.layout_msg(ctx(), "focus right")
  check("focus right from the side column: Hyprland's", same(hl.dispatched, { { direction = "r" } }), show(hl.dispatched))
  hl.dispatched = {}
  provider.layout_msg({ area = { x = 0, y = 0, w = 1000, h = 800 }, targets = {} }, "focus right")
  check("focus with nothing tiled: Hyprland's", same(hl.dispatched, { { direction = "r" } }), show(hl.dispatched))
  check("focus nowhere is an error", type(provider.layout_msg(ctx(), "focus inward")) == "string")
  hl.active = windows[1]
  hl.dispatched = {}
  provider.layout_msg(ctx(), "focus down")
  check("focus down from the main window does nothing", #hl.dispatched == 0, show(hl.dispatched))
  hl.active = windows[2]

  -- Swap: the focused side window takes the main area, and back.
  provider.layout_msg(ctx(), "swap")
  provider.recalculate(ctx())
  check("swap: the terminal in the main area", placed["0xt"].x == 0 and placed["0xt"].w == 500)
  hl.active = windows[2]
  provider.layout_msg(ctx(), "swap")
  provider.recalculate(ctx())
  check("swap again: the agent window back", placed["0xa"].x == 0 and placed["0xa"].w == 500)

  -- Move: the focused side window one place down the column.
  hl.active = windows[3]
  local before = show(M.state.strata.order)
  provider.layout_msg(ctx(), "move down")
  check("move down reorders the column", show(M.state.strata.order) ~= before, before .. " -> " .. show(M.state.strata.order))

  -- A hidden window focused from elsewhere is brought in.
  provider.recalculate(ctx())
  local hidden_key = off(placed["0xt"]) and "0xt" or "0xd"
  local hidden_window = hidden_key == "0xt" and windows[2] or windows[3]
  hl.dispatched = {}
  hl.active = hidden_window
  hl.handlers["window.active"](hidden_window)
  check("focusing a hidden window asks for a recalculation", same(hl.dispatched, { { layout = "refresh" } }), show(hl.dispatched))
  provider.recalculate(ctx())
  check("and it is in the slot", placed[hidden_key].y == 0, show(placed[hidden_key]))
  hl.dispatched = {}
  hl.handlers["window.active"](hidden_window)
  check("focusing the shown window does nothing", #hl.dispatched == 0)
  hl.handlers["window.active"](nil)
  check("no window focused does nothing", #hl.dispatched == 0)

  -- Each workspace has its own state.
  local other = { address = "0xo", class = "Alacritty", title = "zsh", workspace = { name = "stewos" } }
  provider.recalculate({
    area = { x = 0, y = 0, w = 1000, h = 800 },
    targets = { { window = other, place = function(_, box)
      placed["0xo"] = box
    end } },
  })
  check("another workspace starts from the default ratio", M.state.stewos ~= nil and M.state.strata.ratio == 0.5)
  check("a window alone on its workspace fills it", placed["0xo"].w == 1000)

  -- A removed workspace's state goes with it.
  check("a handler for removed workspaces", hl.handlers["workspace.removed"] ~= nil)
  hl.handlers["workspace.removed"]({ name = "stewos" })
  check("its state is dropped", M.state.stewos == nil and M.state.strata ~= nil)
  hl.handlers["workspace.removed"]("strata")
  check("by name too", M.state.strata == nil)
end

if failures > 0 then
  print(failures .. " failed")
  os.exit(1)
end
print("all passed")
