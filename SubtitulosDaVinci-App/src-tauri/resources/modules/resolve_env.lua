-- Shared access to the DaVinci Resolve / Fusion scripting environment.
--
-- When a script runs from Resolve's Workspace > Scripts menu, the embedded
-- LuaJIT injects `resolve` and `fusion` as lowercase globals. Run another way
-- (e.g. the standalone interpreter) those globals can be missing and we have to
-- ask for the objects explicitly. Reaching them is fiddly enough -- and easy to
-- get subtly wrong -- that every module should go through this one helper.
--
---@diagnostic disable: undefined-global
local M = {}

-- Read a global by name without tripping LuaJIT's strict-global checks.
local function global(name)
    return rawget(_G, name)
end

-- The running Resolve object, or nil if it can't be reached.
function M.get_resolve()
    local r = global("resolve")
    if r == nil and type(global("Resolve")) == "function" then
        r = Resolve()
    end
    return r
end

local cached_fusion

-- The Fusion object for the running Resolve instance, or nil if unavailable.
--
-- Tried in order of preference:
--   1. the `fusion`/`fu` global Resolve injects   (no side effects)
--   2. resolve:Fusion() on the running instance    (no side effects)
--   3. the bare Fusion() global                     (LAST resort)
--
-- Step 3 can spin up a *headless* Fusion instance, so it's only reached when
-- the first two fail. The result is cached so repeat callers don't re-probe;
-- a nil result is intentionally not cached so it can be retried once Fusion is
-- actually available.
function M.get_fusion()
    if cached_fusion ~= nil then
        return cached_fusion
    end

    local fu = global("fusion") or global("fu")

    if fu == nil then
        local r = M.get_resolve()
        if r and type(r.Fusion) == "function" then
            fu = r:Fusion()
        end
    end

    if fu == nil and type(global("Fusion")) == "function" then
        fu = Fusion()
    end

    cached_fusion = fu
    return fu
end

-- Resolve hands out folders, clips and timelines as tables or userdata depending
-- on the host version, so never test for "table" alone.
function M.is_object(obj)
    local t = type(obj)
    return t == "table" or t == "userdata"
end

-- Call a Resolve method that this version may not have, or that may throw while
-- a project is loading. nil in every such case.
function M.call(obj, method, ...)
    if not M.is_object(obj) then
        return nil
    end
    local found, fn = pcall(function() return obj[method] end)
    if not found or type(fn) ~= "function" then
        return nil
    end
    local ok, result = pcall(fn, obj, ...)
    if not ok then
        return nil
    end
    return result
end

-- Whether Resolve is still there. The script runs in a process of its own that
-- outlives Resolve, and from then on every method of every object is nil.
function M.is_connected(resolve)
    local found, method = pcall(function() return resolve.GetVersionString end)
    return found and method ~= nil
end

-- Turn tracks on or off and check that it happened: on the Deliver page Resolve says
-- yes and does nothing. `wanted` lists { kind, index, on }. Returns the ones that would
-- not change.
function M.set_tracks(resolve, timeline, wanted)
    local function wrong()
        local list = {}
        for _, track in ipairs(wanted) do
            if (M.call(timeline, "GetIsTrackEnabled", track.kind, track.index) == true) ~= track.on then
                list[#list + 1] = track
            end
        end
        return list
    end
    local pending = wrong()
    for attempt = 1, 3 do
        if #pending == 0 then break end
        if attempt > 1 then bmd.wait(0.2) end
        M.call(resolve, "OpenPage", "edit")
        for _, track in ipairs(pending) do
            M.call(timeline, "SetTrackEnable", track.kind, track.index, track.on)
        end
        pending = wrong()
    end
    return pending
end

-- The In and Out points of a timeline, for restore_marks. nil when they can't be read.
function M.read_marks(timeline)
    local marks = M.call(timeline, "GetMarkInOut")
    if type(marks) ~= "table" then return nil end
    local copy = {}
    for _, kind in ipairs({ "video", "audio" }) do
        local m = type(marks[kind]) == "table" and marks[kind] or {}
        copy[kind] = { ["in"] = m["in"], out = m["out"] }
    end
    return copy
end

-- Put the In and Out points back if they aren't there. Not on the Deliver page, which
-- loses the Out point. Returns whether they are as they were.
function M.restore_marks(timeline, marks)
    local function as_before()
        local now = M.read_marks(timeline)
        if not now then return false end
        for _, kind in ipairs({ "video", "audio" }) do
            if now[kind]["in"] ~= marks[kind]["in"] or now[kind].out ~= marks[kind].out then return false end
        end
        return true
    end
    if not marks or as_before() then return true end
    for _, kind in ipairs({ "video", "audio" }) do
        local m = marks[kind]
        M.call(timeline, "ClearMarkInOut", kind)
        -- The user may have set only one of the two; nil leaves the other out.
        if m["in"] ~= nil or m.out ~= nil then
            M.call(timeline, "SetMarkInOut", m["in"], m.out, kind)
        end
    end
    return as_before()
end

-- Put clips on the timeline that is open. Resolve clears its In and Out points when it
-- does (measured on 21.0.4.5), and those are the user's. The playhead ends up after the
-- last clip.
function M.append(pool, timeline, clips)
    local marks = M.read_marks(timeline)
    local items = M.call(pool, "AppendToTimeline", clips)
    if not M.restore_marks(timeline, marks) then
        print("[SubtitulosDaVinci] Could not put the In and Out points back")
    end
    return items
end

-- One of the project's timelines by unique id, or nil.
function M.timeline_by_id(project, id)
    for i = 1, id and M.call(project, "GetTimelineCount") or 0 do
        local timeline = M.call(project, "GetTimelineByIndex", i)
        if M.call(timeline, "GetUniqueId") == id then return timeline end
    end
    return nil
end

-- Run `work` with `timeline` open. Resolve changes tracks and clips only on the
-- timeline that is open, and the user may have opened another one since.
function M.on_timeline(project, timeline, work)
    local open = M.call(project, "GetCurrentTimeline")
    local id = M.call(timeline, "GetUniqueId")
    if id == nil or M.call(open, "GetUniqueId") == id then
        return work()
    end
    M.call(project, "SetCurrentTimeline", timeline)
    local ok, result = pcall(work)
    if open then M.call(project, "SetCurrentTimeline", open) end
    if not ok then error(result, 0) end
    return result
end

return M
