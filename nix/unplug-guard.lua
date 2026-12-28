-- strata's unplug guard (#567, media.pauseOnUnplug): while the default
-- output goes away, no sound reaches another output until strata-core has
-- paused the players (crates/strata-core/src/media).
--
-- Two guards, one for each way sound gets out:
--
-- * Hold. WirePlumber would relink the streams to the next sink in the
--   next rescan. For HOLD_MSEC no rescan runs: the streams stay unlinked,
--   so silent, and one rescan follows. It holds when:
--   - the default sink is removed (a Bluetooth or USB headset, a dock),
--     unless a new sink of the same device appears (a Bluetooth profile
--     switch, A2DP to HFP for a call), which ends the hold at once;
--   - the default moves off a sink that failed (state "error");
--   - the default moves off a sink whose headphones or headset route now
--     says nothing is plugged in (a jack whose headphones and speakers are
--     nodes of their own, as SOF/UCM cards have them).
--   WirePlumber's own linking/mpris-pause.lua holds rescans too, but only
--   while its Pause call is in flight: a player that answers before the
--   rescan (Chromium, in ~20 ms) is relinked with its queue still
--   playing. strata turns its setting off (linking.pause-playback) and
--   strata-core pauses.
-- * Mute. The default sink stays, but its device switches it from a
--   headphones or headset route that now says nothing is plugged in to
--   another (a jack with one node for both). The new route is applied
--   muted, as part of WirePlumber's own select-routes step (save = false:
--   never stored), and unmuted after HOLD_MSEC if it still reads muted
--   and no later mute took over.
--
-- A sink counts if it is an Audio/Sink that is not virtual, not a filter
-- (node.link-group) and not one of strata's role sinks (strata.*).

cutils = require ("common-utils")

log = Log.open_topic ("s-strata-unplug-guard")

HOLD_MSEC = 1000

-- The default sink's name as last seen, and each sink's node state.
last_default = nil
states = {}

-- The hold: its timer, the device whose sink went (a new sink of it ends
-- the hold), and whether a rescan was stopped.
hold_source = nil
held_device = nil
held_rescan = false

-- The jack mute's pending unmute, by device: a newer mute replaces it.
unmute_tokens = {}
next_token = 0

function guarded (props)
  if props == nil then
    return false
  end
  local name = props ["node.name"]
  return props ["media.class"] == "Audio/Sink"
      and name ~= nil
      and name:find ("^strata%.") == nil
      and not cutils.parseBool (props ["node.virtual"])
      and props ["node.link-group"] == nil
end

function defaultSink ()
  local metadata = cutils.get_default_metadata_object ()
  if metadata == nil then
    return nil
  end
  local value = metadata:find (0, "default.audio.sink")
  if value == nil then
    return nil
  end
  local ok, parsed = pcall (function () return Json.Raw (value):parse () end)
  if ok and type (parsed) == "table" then
    return parsed.name
  end
  return nil
end

function sinkNode (name)
  if name == nil then
    return nil
  end
  return cutils.get_object_manager ("node"):lookup {
    Constraint { "node.name", "=", name, type = "pw-global" },
    Constraint { "media.class", "=", "Audio/Sink", type = "pw-global" },
  }
end

function deviceOf (node)
  local id = node.properties ["device.id"]
  if id == nil then
    return nil
  end
  return cutils.get_object_manager ("device"):lookup {
    Constraint { "bound-id", "=", id, type = "gobject" },
  }
end

-- A route's `port.type`, from its info: a count, then keys and values.
function portType (route)
  local info = route.info
  if type (info) ~= "table" then
    return nil
  end
  for i, v in ipairs (info) do
    if v == "port.type" then
      return info [i + 1]
    end
  end
  return nil
end

function headphones (route)
  local kind = portType (route)
  local name = (route.name or ""):lower ()
  return kind == "headphones" or kind == "headset"
      or name:find ("headphone") ~= nil or name:find ("headset") ~= nil
end

-- The device's output route: by index, or the active one for `cpd`.
function findRoute (device, param_id, index, cpd)
  for p in device:iterate_params (param_id) do
    local route = cutils.parseParam (p, param_id)
    if route and route.direction == "Output" then
      if index ~= nil and route.index == index then
        return route
      end
      if index == nil and route.device == cpd then
        return route
      end
    end
  end
  return nil
end

function routeMuted (route)
  local props = route.props and route.props.properties
  return props ~= nil and props.mute == true
end

-- The sink plays to a headphones or headset route that is now unplugged.
function jackUnplugged (node)
  local device = deviceOf (node)
  local cpd = tonumber (node.properties ["card.profile.device"])
  if device == nil or cpd == nil then
    return false
  end
  local active = findRoute (device, "Route", nil, cpd)
  if active == nil or not headphones (active) then
    return false
  end
  local enum = findRoute (device, "EnumRoute", active.index, cpd)
  return enum ~= nil and enum.available == "no"
end

function rescan ()
  local source = Plugin.find ("standard-event-source")
  if source ~= nil then
    source:call ("schedule-rescan", "linking")
  end
end

function release (why)
  if hold_source ~= nil then
    hold_source:destroy ()
    hold_source = nil
  end
  held_device = nil
  log:info ("hold over: " .. why)
  if held_rescan then
    held_rescan = false
    rescan ()
  end
end

function hold (why, device_id)
  log:info ("holding rescans for " .. HOLD_MSEC .. " ms: " .. why)
  if hold_source ~= nil then
    hold_source:destroy ()
  end
  held_device = device_id
  hold_source = Core.timeout_add (HOLD_MSEC, function ()
    hold_source = nil
    release ("its time is up")
    return false
  end)
end

-- The default sink was removed.
SimpleEventHook {
  name = "strata/unplug-guard@sink-removed",
  before = "linking/linkable-removed",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "session-item-removed" },
      Constraint { "item.node.type", "=", "device" },
      Constraint { "item.node.direction", "=", "input" },
    },
  },
  execute = function (event)
    local props = event:get_subject ().properties
    local name = props ["node.name"]
    if not guarded (props) then
      return
    end
    if name == defaultSink () or name == last_default then
      hold ("the default sink " .. name .. " was removed", props ["device.id"])
    end
  end
}:register ()

-- A new sink of the device whose sink went: a profile switch, not an
-- unplug.
SimpleEventHook {
  name = "strata/unplug-guard@sink-added",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-added" },
      Constraint { "media.class", "=", "Audio/Sink" },
    },
  },
  execute = function (event)
    local props = event:get_subject ().properties
    if hold_source ~= nil and held_device ~= nil
        and props ["device.id"] == held_device and guarded (props) then
      release ("a new sink of the same device: " .. tostring (props ["node.name"]))
    end
  end
}:register ()

-- The default moved: off a sink that failed, or whose headphones were
-- pulled out, it is an unplug; off one that is fine, a pick by hand.
SimpleEventHook {
  name = "strata/unplug-guard@default-changed",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "metadata-changed" },
      Constraint { "metadata.name", "=", "default" },
      Constraint { "event.subject.key", "=", "default.audio.sink" },
    },
  },
  execute = function (event)
    local was = last_default
    last_default = defaultSink ()
    if was == nil or was == last_default then
      return
    end
    local node = sinkNode (was)
    if node == nil or not guarded (node.properties) then
      -- Gone: the removal already held, if it was a guarded sink.
      return
    end
    if states [was] == "error" then
      hold ("the default moved off " .. was .. ", which failed", nil)
    elseif jackUnplugged (node) then
      hold ("the default moved off " .. was .. ", whose headphones were pulled out", nil)
    end
  end
}:register ()

SimpleEventHook {
  name = "strata/unplug-guard@node-state",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-state-changed" },
      Constraint { "media.class", "=", "Audio/Sink" },
    },
  },
  execute = function (event)
    local name = event:get_subject ().properties ["node.name"]
    if name ~= nil then
      states [name] = event:get_properties () ["event.subject.new-state"]
    end
  end
}:register ()

SimpleEventHook {
  name = "strata/unplug-guard@node-removed",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-removed" },
      Constraint { "media.class", "=", "Audio/Sink" },
    },
  },
  execute = function (event)
    local name = event:get_subject ().properties ["node.name"]
    if name ~= nil then
      states [name] = nil
    end
  end
}:register ()

-- While held, no rescan: the streams of the sink that went stay unlinked.
SimpleEventHook {
  name = "strata/unplug-guard@hold-rescan",
  before = "linking/rescan",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "rescan-for-linking" },
    },
  },
  execute = function (event)
    if hold_source ~= nil then
      held_rescan = true
      event:stop_processing ()
    end
  end
}:register ()

function setMute (device, index, cpd, mute)
  device:set_param ("Route", Pod.Object {
    "Spa:Pod:Object:Param:Route", "Route",
    index = index,
    device = cpd,
    props = Pod.Object {
      "Spa:Pod:Object:Param:Props", "Route",
      mute = mute,
    },
    save = false,
  })
end

-- The jack: the default sink's route moves off unplugged headphones. Runs
-- once the stored props are in (device/apply-route-props), before they
-- are applied (device/apply-routes).
SimpleEventHook {
  name = "strata/unplug-guard@mute-jack",
  after = "device/apply-route-props",
  before = "device/apply-routes",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-routes" },
    },
  },
  execute = function (event)
    local device = event:get_subject ()
    local selected = event:get_data ("selected-routes")
    if selected == nil then
      return
    end
    local node = sinkNode (defaultSink ())
    if node == nil or not guarded (node.properties)
        or node.properties ["device.id"] ~= tostring (device ["bound-id"]) then
      return
    end
    local cpd = tonumber (node.properties ["card.profile.device"])
    if cpd == nil then
      return
    end
    local key = tostring (cpd)
    local json = selected [key]
    if json == nil then
      return
    end
    local ok, new = pcall (function () return Json.Raw (json):parse () end)
    if not ok or type (new) ~= "table" or new.index == nil then
      return
    end
    local old = findRoute (device, "Route", nil, cpd)
    if old == nil or old.index == new.index or not headphones (old) then
      return
    end
    local enum = findRoute (device, "EnumRoute", old.index, cpd)
    if enum == nil or enum.available ~= "no" then
      return
    end
    -- Stored muted: leave it, and never unmute it.
    if new.props ~= nil and new.props.mute == true then
      return
    end
    local muted, n = json:gsub ('"mute"%s*:%s*false', '"mute":true', 1)
    if n == 0 then
      muted, n = json:gsub ('"props"%s*:%s*{', '"props":{"mute":true,', 1)
    end
    if n == 0 then
      log:warning (device, "cannot mute the new route: " .. json)
      return
    end
    -- A props object that was empty is now `{"mute":true,}`.
    muted = muted:gsub (',%s*}', '}')
    selected [key] = muted
    event:set_data ("selected-routes", selected)
    log:info (device, string.format (
        "headphones (%s) unplugged: route %d applied muted for %d ms",
        tostring (old.name), new.index, HOLD_MSEC))

    local index = new.index
    local dev_id = device ["bound-id"]
    next_token = next_token + 1
    local token = next_token
    unmute_tokens [dev_id] = token
    Core.timeout_add (HOLD_MSEC, function ()
      if unmute_tokens [dev_id] ~= token then
        return false
      end
      unmute_tokens [dev_id] = nil
      local ok, err = pcall (function ()
        local now = findRoute (device, "Route", nil, cpd)
        -- Still the route muted, and still muted: unmuted by hand or
        -- switched since, it is left as it is.
        if now ~= nil and now.index == index and routeMuted (now) then
          setMute (device, index, cpd, false)
          log:info (device, string.format ("route %d unmuted", index))
        end
      end)
      if not ok then
        log:info ("route not unmuted (device gone?): " .. tostring (err))
      end
      return false
    end)
  end
}:register ()

last_default = defaultSink ()
