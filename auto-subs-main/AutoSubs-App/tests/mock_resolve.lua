-- A pretend DaVinci Resolve for the script tests. It answers the way 21.0.4.5 was
-- measured to answer (Resolve-Integration/diagnostics), including the parts that
-- surprise: calls that report success and do nothing, calls that open another
-- page, clips dropped without a word, and translated names.
--
-- A pass here proves the script against these rules, not against Resolve.

local M = {}

local real = {
    open = io.open, remove = os.remove, rename = os.rename, time = os.time, execute = os.execute,
    tmpname = os.tmpname, loadfile = loadfile,
}
M.real = real

local HERE = (arg and arg[0] and arg[0]:match("(.*/)")) or "./"
M.MODULES = HERE .. "../src-tauri/resources/modules"
M.TEMPLATE_VERSION = assert(real.loadfile(M.MODULES .. "/caption_template_version.lua"))()

function M.read_file(path)
    local file = real.open(path, "rb")
    if not file then return nil end
    local text = file:read("*a")
    file:close()
    return text
end

function M.write_file(path, text)
    local file = assert(real.open(path, "wb"))
    file:write(text)
    file:close()
end

-- How Resolve writes that a delivery is called like its timeline.
M.TIMELINE_NAME = "%{Timeline Name}"

local ids = 0
local function new_id(kind)
    ids = ids + 1
    return kind .. "-" .. ids
end

-- What Resolve returns for a clip it did not place: truthy, answers nil.
local function dead_handle()
    return setmetatable({}, { __index = function() return function() end end })
end

local RATES = { ["23.976"] = { 24000, 1001 }, ["29.97"] = { 30000, 1001 }, ["59.94"] = { 60000, 1001 } }
local function rate_of(fps)
    local r = RATES[tostring(fps)]
    if r then return r[1], r[2] end
    return tonumber(fps), 1
end

-- ---------------------------------------------------------------------------
-- Fusion compositions
-- ---------------------------------------------------------------------------

-- The bundled macro carries its helpers as Lua source. Its TextSize is the Size of the
-- Text+ tool inside. Measured: when an animation changes, Resolve now and then runs another
-- script at the same time, and this one fails halfway (`comp.interruptions`).
local SETTER = [[return function(comp, tool, settings)
    for k, v in pairs(settings) do
        tool.__inputs[k] = v
        tool.__written = (tool.__written or 0) + 1
    end
    if settings.TextSize then comp:FindTool("Template"):SetInput("Size", settings.TextSize) end
    if settings.TextPosition then comp:FindTool("Template"):SetInput("Center", settings.TextPosition) end
    local follower = comp:FindTool("Follower1")
    follower.driven = {}
    if tool.__inputs.PopInEnabled == 1 then
        local level = tool.__inputs.AnimationLevel == 1 and "Word" or "Line"
        follower.driven[level .. "SizeX"] = true
        if comp.interruptions > 0 then
            comp.interruptions = comp.interruptions - 1
            if comp.interruptions % 2 == 1 or comp.interruptions > 99 then error("attempt to index a nil value") end
            return
        end
        follower.driven[level .. "SizeY"] = true
    end
end]]
-- Measured: this one fails when the curve isn't called what the macro thinks, as in any
-- Resolve that isn't in English, and then the words keep the sample's rhythm.
M.UPDATE_TEXT = [[return function(comp, tool, text)
    local curve = assert(comp:FindTool(tool.__data.DelaySpline), "attempt to index local 'spline' (a nil value)")
    curve.moments = {}
    for n, word in ipairs(tool.__data.WordTiming or {}) do
        word.revealFrame = word.startFrame
        curve.moments[n] = word.startIndex .. "=" .. word.startFrame
    end
    tool.__highlight = tool.__inputs.HighlightEnabled == 1 and text or "none"
end]]
local WORD_CURVE = "Follower1Retrasarporposicióndelcarácter"
local GETTER = [[return function(tool)
    local out = { TextSize = tool.__text_tool.__inputs.Size, TextPosition = tool.__text_tool.__inputs.Center }
    for k, v in pairs(tool.__inputs) do if k ~= "TextSize" and k ~= "TextPosition" then out[k] = v end end
    return out
end]]

local function new_tool(world, inputs, connected)
    local tool = { __inputs = inputs or {}, __data = {}, __connected = connected or {} }
    local methods = {}
    function methods:SetInput(name, value) self.__inputs[name] = value end
    function methods:GetInput(name)
        -- Measured: reading an input another tool drives never returns.
        if self.__connected[name] then
            world.frozen = true
            error("Resolve froze reading " .. name)
        end
        return self.__inputs[name]
    end
    function methods:SetData(name, value) self.__data[name] = value end
    -- Measured: no value at all when there is none, which isn't the same as nil.
    function methods:GetData(name) if self.__data[name] ~= nil then return self.__data[name] end end
    return setmetatable(tool, { __index = function(self, name)
        if methods[name] then return methods[name] end
        if name == "Output" and self.__inputs.Size then return { GetValue = function() return M.draw(world, self) end } end
        if self.__inputs[name] == nil and not self.__connected[name] then return nil end
        return {
            GetConnectedOutput = function() if self.__connected[name] then return {} end end,
            GetExpression = function() end,
        }
    end })
end

-- A picture of centred text. As measured, its data window ends at the frame, however
-- much larger the text is. The frame is `world.frame`, or 1920x1080.
M.CHARACTER_WIDTH = 0.35 -- of the text size, so that 42 of them at 0.07 take 1.03 frames
M.LINE_HEIGHT = 0.8      -- of the text size, in frame widths
function M.draw(world, tool)
    world.drawings = (world.drawings or 0) + 1
    if world.no_pictures then return nil end
    local text, longest, lines = tool.__inputs.StyledText or tool.__inputs.Text or "", 0, 0
    for line in text:gmatch("[^\n]+") do longest, lines = math.max(longest, #line), lines + 1 end
    local width, height = unpack(world.frame or { 1920, 1080 })
    if longest == 0 then return { Width = width, Height = height } end
    local size, center = tool.__inputs.Size, tool.__inputs.Center
    local wide, high = longest * size * M.CHARACTER_WIDTH / 2, lines * size * M.LINE_HEIGHT * width / height / 2
    local function pixel(at, length) return math.floor(math.max(0, math.min(1, at)) * length + 0.5) end
    return { Width = width, Height = height, DataWindow = {
        pixel(center[1] - wide, width), pixel(center[2] - high, height),
        pixel(center[1] + wide, width), pixel(center[2] + high, height),
    } }
end

local function new_comp(world, template)
    local tools = {}
    local comp = { tools = tools, locks = 0, interruptions = 0 }
    if template.animated then
        tools.AutoSubs = new_tool(world, {
            Font = "Arial Rounded MT Bold", Style = "Regular", AnimationMode = 0, AnimationLength = 0.2,
            HighlightEnabled = 1,
        })
        tools.AutoSubs.__data = { SetInputValues = SETTER, GetInputValues = GETTER, UpdateTextContent = M.UPDATE_TEXT,
            DelaySpline = "Follower1DelaybyCharacterPosition" }
        tools[WORD_CURVE] = { Name = WORD_CURVE, moments = { "0=0", "8=10", "16=20" } }
        tools.Follower1 = { driven = {}, DelayByCharacterPosition = {
            GetConnectedOutput = function() return { GetTool = function() return tools[WORD_CURVE] end } end,
        } }
        for _, name in ipairs({ "LineSizeX", "LineSizeY", "WordSizeX", "WordSizeY" }) do
            tools.Follower1[name] = { GetConnectedOutput = function() return tools.Follower1.driven[name] and {} or nil end }
        end
        tools.Template = new_tool(world, { Text = "", Size = 0.08, Center = { 0.5, 0.15, 0 }, LayoutType = 0 },
            { StyledText = true })
        tools.AutoSubs.__text_tool = tools.Template
        tools.CharacterLevelStyling1 = new_tool(world, { Text = "" })
        -- Resolve runs the macro's script for Text some time after it is written.
        local set_input = tools.Template.SetInput
        rawset(tools.Template, "SetInput", function(self, name, value)
            set_input(self, name, value)
            if name == "Text" and not world.no_callbacks then
                world.callbacks[#world.callbacks + 1] = function()
                    pcall(function() loadstring(tools.AutoSubs.__data.UpdateTextContent)()(comp, tools.AutoSubs, value) end)
                end
            end
        end)
    elseif not template.no_text_tool then
        tools.Template = new_tool(world, {
            StyledText = "", Font = template.font or "Arial Rounded MT Bold", Style = "Regular",
            Size = template.size or 0.075, Center = { 0.5, 0.12, 0 }, LayoutType = template.wraps and 1 or 0,
        })
    end
    function comp:FindTool(name) return tools[name] end
    function comp:FindToolByID(id) return id == "TextPlus" and tools.Template or nil end
    function comp:GetPrefs(key)
        local width, height = unpack(world.frame or { 1920, 1080 })
        return ({ Rate = 24, Width = width, Height = height })[key:match("^Comp%.FrameFormat%.(%a+)$")]
    end
    function comp:GetAttrs() return { COMPN_RenderStart = 0, COMPN_RenderEnd = 47 } end
    function comp:Lock() self.locks = self.locks + 1 end
    function comp:Unlock() self.locks = self.locks - 1 end
    return comp
end

-- ---------------------------------------------------------------------------
-- Timeline
-- ---------------------------------------------------------------------------

local KIND_NAMES = { video = "Video ", audio = "Audio ", subtitle = "Subtítulo " }

function M.new_item(fields)
    local item = { id = new_id("item"), markers = {} }
    for k, v in pairs(fields) do item[k] = v end
    function item:GetStart() if not self.deleted then return self.start end end
    function item:GetEnd() if not self.deleted then return self.start + self.duration end end
    function item:GetDuration() if not self.deleted then return self.duration end end
    function item:GetUniqueId() return self.id end
    function item:GetName() return self.name end
    -- Titles made from a media pool template don't lead back to it.
    function item:GetMediaPoolItem() return nil end
    function item:GetFusionCompCount() return self.comp and 1 or 0 end
    function item:GetFusionCompByIndex(i) return i == 1 and self.comp or nil end
    function item:SetClipColor(color) self.color = color return true end
    function item:AddMarker(_, color, name, note, duration, data)
        self.markers[data] = { color = color, name = name, note = note, duration = duration, customData = data }
        return true
    end
    function item:GetMarkerByCustomData(data) return self.markers[data] end
    return item
end

function M.new_timeline(world, opts)
    opts = opts or {}
    local tl = {
        world = world,
        id = new_id("timeline"),
        name = opts.name or "Timeline 1",
        fps = opts.fps or 24,
        drop = opts.drop and "1" or "0",
        start_frame = opts.start_frame or 0,
        base_end = (opts.start_frame or 0) + (opts.length or 24 * 120),
        tracks = { video = {}, audio = {}, subtitle = {} },
        marks = { video = {}, audio = {} },
        timecode = opts.timecode or "00:00:00:00",
        locked = opts.locked,
        lock_calls = 0,
    }
    local function add(kind, fields)
        local track = { items = {}, enabled = true, name = KIND_NAMES[kind] .. (#tl.tracks[kind] + 1) }
        for k, v in pairs(fields or {}) do track[k] = v end
        table.insert(tl.tracks[kind], track)
        return track
    end
    for _, kind in ipairs({ "video", "audio", "subtitle" }) do
        local wanted = opts[kind]
        if wanted == nil and kind ~= "subtitle" then wanted = { {} } end
        for _, track in ipairs(wanted or {}) do add(kind, track) end
    end

    function tl:GetName() return self.name end
    function tl:GetUniqueId() return self.id end
    function tl:GetStartFrame() return self.start_frame end
    function tl:GetEndFrame()
        local last = self.base_end
        for _, tracks in pairs(self.tracks) do
            for _, track in ipairs(tracks) do
                for _, item in ipairs(track.items) do last = math.max(last, item.start + item.duration) end
            end
        end
        return last
    end
    function tl:GetStartTimecode() return "01:00:00:00" end
    function tl:GetSetting(key)
        if key == "timelineFrameRate" then return self.fps end
        if key == "timelineDropFrameTimecode" then return self.drop end
    end
    -- Fusion and Media have no timecode to read.
    function tl:GetCurrentTimecode()
        local page = self.world.page
        if page ~= "fusion" and page ~= "media" then return self.timecode end
    end
    function tl:SetCurrentTimecode(tc)
        self.timecode = tc
        if self.world.page == "deliver" then self.world.deliver_playhead = tc end
        return true
    end

    function tl:GetTrackCount(kind) return #self.tracks[kind] end
    -- Measured: only the timeline that is open changes.
    local function closed() return world.timeline ~= tl end
    function tl:AddTrack(kind)
        if self.locked or closed() then return false end
        -- The second and later subtitle tracks start turned off.
        add(kind, { enabled = kind ~= "subtitle" or #self.tracks.subtitle == 0 })
        return true
    end
    function tl:DeleteTrack(kind, i)
        if not self.tracks[kind][i] or self.locked or closed() then return false end
        table.remove(self.tracks[kind], i)
        return true
    end
    function tl:GetTrackName(kind, i) return self.tracks[kind][i] and self.tracks[kind][i].name end
    function tl:SetTrackName(kind, i, name) self.tracks[kind][i].name = name return true end
    function tl:GetIsTrackEnabled(kind, i) return self.tracks[kind][i] and self.tracks[kind][i].enabled end
    function tl:SetTrackEnable(kind, i, on)
        local track = self.tracks[kind][i]
        if not track then return false end
        -- Measured: on Deliver this returns true and does nothing.
        if self.world.page == "deliver" or track.stuck then return true end
        -- One that needs to be told more than once.
        if on and (track.deaf or 0) > 0 then track.deaf = track.deaf - 1 return true end
        track.enabled = on
        return true
    end
    function tl:GetIsTrackLocked(kind, i) return self.tracks[kind][i] and self.tracks[kind][i].lock == true end
    function tl:SetTrackLock() self.lock_calls = self.lock_calls + 1 return true end
    function tl:GetItemListInTrack(kind, i)
        local list = {}
        for n, item in ipairs(self.tracks[kind][i] and self.tracks[kind][i].items or {}) do list[n] = item end
        return list
    end
    function tl:DeleteClips(items)
        if closed() then return false end
        for _, gone in ipairs(items) do
            gone.deleted = true
            for _, tracks in pairs(self.tracks) do
                for _, track in ipairs(tracks) do
                    for n = #track.items, 1, -1 do
                        if track.items[n] == gone then table.remove(track.items, n) end
                    end
                end
            end
        end
        return true
    end

    function tl:GetMarkInOut()
        local out = {}
        for kind, m in pairs(self.marks) do out[kind] = { ["in"] = m["in"], out = m.out } end
        return out
    end
    function tl:SetMarkInOut(first, last, kind)
        -- Measured: on Deliver it returns false and loses the Out point.
        local whole = self.world.page ~= "deliver"
        for _, k in ipairs(kind and kind ~= "all" and { kind } or { "video", "audio" }) do
            self.marks[k] = { ["in"] = first, out = whole and last or nil }
        end
        return whole
    end
    function tl:ClearMarkInOut(kind)
        for _, k in ipairs(kind and kind ~= "all" and { kind } or { "video", "audio" }) do self.marks[k] = {} end
        return true
    end
    return tl
end

-- Put a clip of the user's on a track.
function M.occupy(tl, kind, track, first, stop, name)
    local item = M.new_item({ start = first, duration = stop - first, name = name or "footage" })
    table.insert(tl.tracks[kind][track].items, item)
    return item
end

-- Everything a test may compare to prove nothing of the user's changed.
function M.snapshot(tl)
    local out = {}
    for _, kind in ipairs({ "video", "audio", "subtitle" }) do
        for i, track in ipairs(tl.tracks[kind]) do
            local parts = {}
            for _, item in ipairs(track.items) do
                parts[#parts + 1] = item.id .. "@" .. item.start .. "+" .. item.duration
            end
            table.sort(parts)
            out[#out + 1] = kind .. i .. ":" .. track.name .. ":" .. tostring(track.enabled) .. ":"
                .. table.concat(parts, ",")
        end
        local m = tl.marks[kind] or {}
        out[#out + 1] = kind .. " marks " .. tostring(m["in"]) .. "-" .. tostring(m.out)
    end
    out[#out + 1] = tl.timecode
    return table.concat(out, "\n")
end

-- ---------------------------------------------------------------------------
-- Media pool
-- ---------------------------------------------------------------------------

local function new_clip(fields)
    local clip = { id = new_id("clip") }
    for k, v in pairs(fields) do clip[k] = v end
    function clip:GetUniqueId() return self.id end
    function clip:GetName() return self.name end
    function clip:GetClipProperty(key)
        local all = { ["Clip Name"] = self.name, Type = self.type, FPS = self.fps and tostring(self.fps) }
        if key == nil then return all end
        return all[key]
    end
    return clip
end

local function new_folder(name)
    local folder = { id = new_id("bin"), name = name, folders = {}, clips = {} }
    function folder:GetUniqueId() return self.id end
    function folder:GetName() return self.name end
    function folder:GetSubFolderList() return self.folders end
    function folder:GetClipList() return self.clips end
    return folder
end

local function template(fields)
    fields.type = "Título – Fusion"
    fields.is_title = true
    return new_clip(fields)
end
M.template = template

local function bundled_bin(world)
    local bin = new_folder("AutoSubs")
    table.insert(bin.clips, template({
        name = "AutoSubs Caption " .. M.TEMPLATE_VERSION, fps = world.bundle_fps or 60, animated = true,
    }))
    table.insert(bin.clips, template({ name = "Basic Template", fps = world.bundle_fps or 60 }))
    return bin
end

local function new_pool(world)
    local pool = { root = new_folder("Master"), imports = {}, appends = 0 }
    pool.current = pool.root
    local function each(folder, visit)
        for _, sub in ipairs(folder.folders) do each(sub, visit) end
        visit(folder)
    end
    function pool:GetRootFolder() return self.root end
    function pool:GetCurrentFolder() return self.current end
    function pool:SetCurrentFolder(folder) self.current = folder return true end
    function pool:AddSubFolder(parent, name)
        local folder = new_folder(name)
        table.insert(parent.folders, folder)
        return folder
    end
    function pool:ImportFolderFromFile(path)
        table.insert(self.imports, path)
        if world.import_fails then return false end
        table.insert(self.current.folders, bundled_bin(world))
        return true
    end
    function pool:DeleteClips(clips)
        for _, gone in ipairs(clips) do
            each(self.root, function(folder)
                for n = #folder.clips, 1, -1 do
                    if folder.clips[n] == gone then table.remove(folder.clips, n) end
                end
            end)
        end
        return true
    end
    function pool:MoveClips(clips, target)
        self:DeleteClips(clips)
        for _, clip in ipairs(clips) do table.insert(target.clips, clip) end
        return true
    end
    function pool:DeleteFolders(folders)
        for _, gone in ipairs(folders) do
            each(self.root, function(folder)
                for n = #folder.folders, 1, -1 do
                    if folder.folders[n] == gone then table.remove(folder.folders, n) end
                end
            end)
        end
        return true
    end
    function pool:ImportMedia(paths)
        local clips = {}
        for n, path in ipairs(paths) do
            if not M.read_file(path) or world.import_media_fails then return {} end
            clips[n] = new_clip({ name = path:match("([^/\\]+)%.srt$") or path, type = "Subtítulo", srt = path })
            table.insert(self.current.clips, clips[n])
        end
        return clips
    end
    -- Measured: on the edit page this also puts the clip in the viewer.
    function pool:SetSelectedClip(clip)
        self.selected = clip
        if world.page == "edit" then world.viewer = clip end
        return true
    end

    function pool:AppendToTimeline(clips)
        self.appends = self.appends + 1
        if world.before_append then world.before_append(self.appends) end
        if world.page == "cut" or world.page == "color" then world.page = "edit" end
        local tl, results = world.timeline, {}
        for n, info in ipairs(clips) do
            local clip = info.mediaPoolItem or info
            if clip.srt then
                -- 21.1.2 closes when a subtitle clip is appended with clipInfo.
                world.crashed = "AppendToTimeline with a subtitle clip"
                error(world.crashed)
            end
            local track = tl.tracks.video[info.trackIndex]
            local num, den = rate_of(tl.fps)
            local tnum, tden = rate_of(clip.fps)
            local duration = math.max(1,
                math.floor((info.endFrame - info.startFrame) * num * tden / (den * tnum) + 1e-9))
            local first = info.recordFrame + (world.append_shift or 0)
            local free = track ~= nil and not track.lock
            for _, item in ipairs(free and track.items or {}) do
                if first < item.start + item.duration and first + duration > item.start then free = false end
            end
            world.placed = (world.placed or 0) + 1
            if world.drop_append and world.drop_append(world.placed) then free = false end
            if free then
                local item = M.new_item({ start = first, duration = duration, name = clip.name,
                    comp = not clip.no_comp and new_comp(world, clip) or nil })
                table.insert(track.items, item)
                results[n] = item
            else
                results[n] = dead_handle()
            end
        end
        -- Measured: the In and Out points go, and the playhead ends up after the last clip.
        tl.marks, tl.timecode = { video = {}, audio = {} }, "after the last clip"
        return results
    end
    return pool
end

-- What the user does: right click the selected clip and choose Insert Selected
-- Subtitles to... > Timeline Using Timecode.
function M.insert_selected_srt(world)
    local tl, clip = world.timeline, world.pool.selected
    local target
    for i = #tl.tracks.subtitle, 1, -1 do
        if tl.tracks.subtitle[i].enabled and not tl.tracks.subtitle[i].lock then target = tl.tracks.subtitle[i] break end
    end
    if not target or not clip then return false end
    local num, den = rate_of(tl.fps)
    local function frame(h, m, s, ms)
        return math.floor((h * 3600 + m * 60 + s + ms / 1000) * num / den)
    end
    local text = assert(M.read_file(clip.srt)) .. "\n"
    for h1, m1, s1, x1, h2, m2, s2, x2, body in
        text:gmatch("(%d+):(%d+):(%d+),(%d+) %-%-> (%d+):(%d+):(%d+),(%d+)\n(.-)\n\n") do
        local first, stop = frame(h1, m1, s1, x1), frame(h2, m2, s2, x2)
        -- It replaces whatever the track had there.
        for n = #target.items, 1, -1 do
            local item = target.items[n]
            if first < item.start + item.duration and stop > item.start then table.remove(target.items, n) end
        end
        table.insert(target.items, M.new_item({ start = first, duration = stop - first, name = body }))
    end
    return true
end

-- ---------------------------------------------------------------------------
-- Project and render queue
-- ---------------------------------------------------------------------------

local function new_project(world)
    local project = { id = new_id("project"), name = "Test project" }
    -- `saved` are the presets of the user, and `chosen` the one of them that is chosen.
    local render = {
        format = "mov", codec = "ProRes422HQ", mode = 0,
        settings = { TargetDir = "/Users/me/películas & <más>", CustomName = M.TIMELINE_NAME },
        presets = { "H.264 Master", "Audio Only" }, saved = {}, jobs = {}, speed = 25,
    }
    world.render = render
    -- Presets don't keep the folder.
    local function without_folder(settings)
        local copy = {}
        for k, v in pairs(settings) do if k ~= "TargetDir" then copy[k] = v end end
        return copy
    end
    -- Every one of these opens the Deliver page.
    local function on_deliver() world.page = "deliver" end
    local function find(id)
        for n, job in ipairs(render.jobs) do if job.JobId == id then return job, n end end
    end

    function project:GetUniqueId() return self.id end
    function project:GetName() return self.name end
    function project:GetMediaPool() return world.pool end
    function project:GetCurrentTimeline() return world.timeline end
    function project:GetTimelineCount() return #world.timelines end
    function project:GetTimelineByIndex(i) return world.timelines[i] end
    function project:SetCurrentTimeline(tl) world.timeline = tl return true end

    function project:GetCurrentRenderFormatAndCodec()
        on_deliver()
        return { format = render.format, codec = render.codec }
    end
    function project:SetCurrentRenderFormatAndCodec(format, codec)
        on_deliver()
        -- WAV has no codec name the API takes.
        if format == "wav" then return false end
        render.format, render.codec = format, codec
        return true
    end
    function project:GetCurrentRenderMode() return render.mode end
    function project:SetCurrentRenderMode(mode) on_deliver() render.mode = mode return true end
    function project:GetRenderPresetList()
        on_deliver()
        local list = {}
        for n, name in ipairs(render.presets) do list[n] = name end
        return list
    end
    function project:SaveAsNewRenderPreset(name)
        on_deliver()
        if world.no_backup_preset then return false end
        render.saved[name] = { format = render.format, codec = render.codec, settings = without_folder(render.settings) }
        table.insert(render.presets, name)
        render.chosen = name
        return true
    end
    function project:LoadRenderPreset(name)
        on_deliver()
        local known = false
        for _, preset in ipairs(render.presets) do known = known or preset == name end
        if not known then return false end
        local saved = render.saved[name]
        render.chosen = saved and name
        if saved then
            local folder = render.settings.TargetDir
            render.format, render.codec, render.settings = saved.format, saved.codec, without_folder(saved.settings)
            render.settings.TargetDir = folder
        elseif name == "Audio Only" or name == world.other_wav_preset then
            -- The API has no name for WAV. This one leaves the file name alone.
            render.format, render.codec = "unknown", ""
        else
            render.format, render.codec = "mp4", "H264"
            render.settings.CustomName = M.TIMELINE_NAME
        end
        return true
    end
    function project:DeleteRenderPreset(name)
        on_deliver()
        for n = #render.presets, 1, -1 do
            if render.presets[n] == name then table.remove(render.presets, n) end
        end
        -- Whichever it was, none is chosen after it.
        render.saved[name], render.chosen = nil, nil
        return true
    end
    -- Each time Deliver closes, the name goes back to the preset's or the timeline's.
    function render:leave()
        local preset = self.saved[self.chosen]
        self.settings.CustomName = preset and preset.settings.CustomName or M.TIMELINE_NAME
    end
    function project:SetRenderSettings(settings)
        on_deliver()
        if world.settings_refused then return false end
        for k, v in pairs(settings) do render.settings[k] = v end
        if settings.MarkIn then
            -- Setting a range moves the marks of the timeline.
            local tl = world.timeline
            for _, kind in ipairs({ "video", "audio" }) do
                tl.marks[kind] = { ["in"] = settings.MarkIn - tl.start_frame,
                    out = settings.MarkOut < tl:GetEndFrame() - 1 and settings.MarkOut - tl.start_frame or nil }
            end
        end
        return true
    end
    function project:AddRenderJob()
        on_deliver()
        if world.job_refused then return "" end
        local s = render.settings
        if (s.TargetDir or "") == "" then
            world.crashed = "a job without a folder opens a dialog"
            error(world.crashed)
        end
        local enabled = {}
        for i, track in ipairs(world.timeline.tracks.audio) do if track.enabled then enabled[#enabled + 1] = i end end
        table.insert(render.jobs, {
            JobId = new_id("job"), TargetDir = s.TargetDir,
            OutputFilename = s.CustomName:gsub("%%{Timeline Name}", (world.timeline:GetName():gsub("[/%%]", "_")))
                .. (render.format == "unknown" and ".wav" or "." .. render.format),
            MarkIn = s.MarkIn, MarkOut = math.min(s.MarkOut or math.huge, world.timeline:GetEndFrame() - 1),
            pct = 0, status = "Listo", tracks = enabled, settings = { AudioBitDepth = s.AudioBitDepth,
                ExportVideo = s.ExportVideo, AudioSampleRate = s.AudioSampleRate },
        })
        return render.jobs[#render.jobs].JobId
    end
    -- `world.said_folder` is the folder that Resolve answers, which may not be spelled as asked.
    function project:GetRenderJobList()
        if not world.said_folder then return render.jobs end
        local jobs = {}
        for n, job in ipairs(render.jobs) do
            jobs[n] = setmetatable({ TargetDir = world.said_folder(job.TargetDir) }, { __index = job })
        end
        return jobs
    end
    function project:DeleteRenderJob(id)
        local _, n = find(id)
        if n then table.remove(render.jobs, n) end
        if render.running == id then render.running = nil end
        return n ~= nil
    end
    function project:StartRendering(id)
        render.starts = (render.starts or 0) + 1
        if (world.start_refusals or 0) > 0 then
            world.start_refusals = world.start_refusals - 1
            return false
        end
        -- Says yes and leaves the job waiting.
        if (world.silent_starts or 0) > 0 then
            world.silent_starts = world.silent_starts - 1
            return true
        end
        render.running = id
        local job = find(id)
        job.status = "Renderizando"
        world.exported_tracks, world.exported_video = table.concat(job.tracks, " "), job.settings.ExportVideo
        return true
    end
    function project:StopRendering()
        local job = find(render.running)
        if job then job.status = "Cancelado" end
        render.running = nil
        world.deliver_playhead = "rendered"
    end
    function project:IsRenderingInProgress() return render.running ~= nil end
    function project:GetRenderJobStatus(id)
        local job = find(id)
        if not job then return {} end
        return { JobStatus = job.status, CompletionPercentage = job.pct, Error = job.err }
    end
    function project:ExportCurrentFrameAsStill(path)
        -- Measured: exports what the viewer shows, and nothing when that has no picture.
        if world.viewer and not world.viewer.picture then return false end
        if world.viewer then M.write_file(path, "a clip of the media pool") return true end
        world.still = { timecode = world.timeline.timecode, page = world.page, tracks = M.snapshot(world.timeline) }
        M.write_file(path, "png")
        return true
    end

    -- Moves the running job on; called while the script waits.
    function render:advance()
        local job = find(self.running)
        if not job then return end
        job.pct = math.min(100, job.pct + self.speed)
        if world.render_error and job.pct >= 50 then
            job.err, job.status, self.running = world.render_error, "Error", nil
        elseif job.pct == 100 then
            job.status, self.running = "Finalizado", nil
            world.deliver_playhead = "rendered"
            if not world.no_output then M.write_file(job.TargetDir .. "/" .. job.OutputFilename, "RIFF") end
        end
    end
    return project
end

-- ---------------------------------------------------------------------------
-- The whole environment
-- ---------------------------------------------------------------------------

-- Names the 21.1 and 21.1.2 sandboxes took away.
local SANDBOXED = { "io", "require", "package", "ffi", "loadfile", "dofile" }

-- Install the globals a script sees. `opts.sandbox` hides what 21.1.2 hides.
function M.install(opts)
    opts = opts or {}
    local world = { page = opts.page or "edit", prefs = {}, clock = real.time(), waits = 0, dir = opts.dir, callbacks = {} }
    for k, v in pairs(opts.world or {}) do world[k] = v end

    world.project = new_project(world)
    world.pool = new_pool(world)
    world.timeline = M.new_timeline(world, opts.timeline)
    world.timelines = { world.timeline }
    if opts.no_timeline then world.timeline, world.timelines = nil, {} end

    local manager = { GetCurrentProject = function() return world.project end }
    local resolve_object = {}
    function resolve_object:GetProjectManager() return manager end
    -- No answer while something renders.
    function resolve_object:GetCurrentPage() if not world.render.running then return world.page end end
    function resolve_object:OpenPage(page)
        if world.page ~= page then world.viewer = nil end
        if world.page == "deliver" and page ~= "deliver" then world.render:leave() end
        world.page = page
        -- Deliver has a playhead of its own.
        if page == "deliver" and world.deliver_playhead then world.timeline.timecode = world.deliver_playhead end
        return true
    end
    function resolve_object:ExportRenderPreset(name, dir)
        local preset = world.render.saved[name]
        if world.export_preset_fails or not preset then return false end
        local function value(key, text)
            text = tostring(text):gsub("&", "&amp;"):gsub("<", "&lt;")
            return " " .. (text == "" and "<" .. key .. "/>" or "<" .. key .. ">" .. text .. "</" .. key .. ">")
        end
        local file_name = preset.settings.CustomName
        if file_name == M.TIMELINE_NAME then file_name = "Sin título" end
        -- How many values, and one more for a preset that began as one of Resolve's own.
        local values = preset.from_resolve
            and "0000000100000002" .. "0000001400500072006500730065007400540079007000650000000200000000120000"
            or "0000000100000001" .. "0000"
        local lines = { "<?xml version=\"1.0\"?>", "<SyRecordInfo DbId=\"" .. new_id("preset") .. "\">",
            " <FieldsBlob>" .. values .. "</FieldsBlob>", value("RecordPrefix", file_name),
            value("RecordTargetDir", preset.folder or world.render.settings.TargetDir or ""),
            value("RecordCodec", preset.format .. preset.codec), value("VideoQuality", preset.settings.VideoQuality or 0),
            "</SyRecordInfo>" }
        M.write_file(dir .. "/" .. name .. ".xml", table.concat(lines, "\n") .. "\n")
        return true
    end
    function resolve_object:GetVersionString() return "21.0.4.5" end
    function resolve_object:GetProductName() return opts.product or "DaVinci Resolve" end
    function resolve_object:Fusion() return _G.fusion end

    local fusion_methods = {}
    function fusion_methods:GetPrefs(key) return world.prefs[key] end
    function fusion_methods:SetPrefs(key, value) world.prefs[key] = value end
    function fusion_methods:SetData() world.flushed = (world.flushed or 0) + 1 end
    function fusion_methods:OpenFile(path, mode)
        if mode == 1 then
            local text = M.read_file(path)
            if not text then return nil end
            local at = 1
            return {
                -- At most 65535 bytes of a line, its ending included.
                ReadLine = function()
                    if at > #text then return nil end
                    local eol = text:find("\n", at, true) or #text
                    local piece = text:sub(at, math.min(eol, at + 65534))
                    at = at + #piece
                    return piece
                end,
                Close = function() end,
            }
        end
        if world.openfile_write_fails then return nil end
        local parts = {}
        return {
            -- A string is ignored here; only WriteLine takes one.
            Write = function() end,
            WriteLine = function(_, line) parts[#parts + 1] = line .. (world.crlf and "\r\n" or "\n") end,
            Close = function() M.write_file(path, table.concat(parts)) end,
        }
    end
    fusion_methods.FontManager = { GetFontList = function() return opts.fonts or {} end }
    _G.fusion = setmetatable({}, { __index = function(_, key)
        if key == "UIManager" then
            world.crashed = "fu.UIManager was looked up"
            error(world.crashed)
        end
        if key == "SavePrefs" and not opts.sandbox then return function() world.saved_prefs = true end end
        return fusion_methods[key]
    end })
    _G.fu = _G.fusion
    _G.resolve = resolve_object

    _G.bmd = {
        fileexists = function(path)
            local file = real.open(path, "rb")
            if file then file:close() end
            return file ~= nil
        end,
        direxists = function() return true end,
        wait = function(seconds)
            world.waits = world.waits + 1
            -- Not caught by the script's own protected calls for long: it fails on
            -- every later wait too.
            if world.waits > 60000 then error("the script waits forever") end
            world.clock = world.clock + (seconds or 0)
            world.render:advance()
            local due = world.callbacks
            world.callbacks = {}
            for _, callback in ipairs(due) do callback() end
            if world.on_wait then world.on_wait(seconds or 0) end
        end,
    }

    -- Measured: the script's process outlives Resolve, and every method is nil then.
    function world.disconnect()
        for _, object in ipairs({ resolve_object, fusion_methods, manager, world.project, world.pool, world.timeline }) do
            for name, value in pairs(object) do
                if type(value) == "function" then object[name] = nil end
            end
        end
    end

    -- Time passes only while the script waits, so tests don't.
    os.time = function(t) return t and real.time(t) or math.floor(world.clock) end
    if opts.sandbox then
        for _, name in ipairs(SANDBOXED) do _G[name] = nil end
        os.execute, os.remove, os.rename = nil, nil, nil
    end
    return world
end

local saved_globals = {}
for _, name in ipairs(SANDBOXED) do saved_globals[name] = rawget(_G, name) end

-- Give the test its own Lua back.
function M.uninstall()
    for name, value in pairs(saved_globals) do _G[name] = value end
    os.execute, os.remove, os.rename, os.time = real.execute, real.remove, real.rename, real.time
    for _, name in ipairs({ "AutoSubs_loaded", "AutoSubs_bundle", "AutoSubs_require", "AutoSubs_loadfile",
        "AutoSubs_read_text", "AutoSubs_base64", "AUTOSUBS_MAILBOX", "AUTOSUBS_LAST_REQUEST_ID",
        "AUTOSUBS_OWNER", "AUTOSUBS_PLATFORM", "AUTOSUBS_SEP", "resolve", "fusion", "fu", "bmd" }) do
        _G[name] = nil
    end
end

return M
