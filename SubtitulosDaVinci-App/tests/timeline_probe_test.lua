-- Runs Resolve-Integration/diagnostics/timeline_probe.lua against a fake Resolve.
--
--   luajit tests/timeline_probe_test.lua     (from SubtitulosDaVinci-App; `npm test` runs it too)
--
-- The fake models what was measured in Resolve 21.0.4: WAV codecs are refused,
-- a render preset does not hold the location, the name or the range, no render
-- job can be added without a location, the render range and the timeline's In/Out
-- marks are one and the same, render calls open the Deliver page, where tracks
-- can't be changed, and a timeline only takes a fractional rate from its project.

local HERE = arg and arg[0] and arg[0]:match("(.*/)") or "./"
local PROBE = HERE .. "../../Resolve-Integration/diagnostics/timeline_probe.lua"
local load_text = loadstring or load

local passed, failed = 0, 0
local function check(name, ok, detail)
    if ok then
        passed = passed + 1
    else
        failed = failed + 1
        print("  FAIL " .. name .. (detail and (" :: " .. tostring(detail)) or ""))
    end
end

local function read_all(path)
    local file = io.open(path, "rb")
    if not file then return nil end
    local text = file:read("*a")
    file:close()
    return text
end

local probe_source = assert(read_all(PROBE), "cannot read " .. PROBE)

---------------------------------------------------------------------------
-- Pure helpers
---------------------------------------------------------------------------

AUTOSUBS_PROBE_TEST_MODE = true
local H = assert(load_text(probe_source, "@timeline_probe.lua"))()
AUTOSUBS_PROBE_TEST_MODE = nil

local function rate(text)
    local fps = H.parse_fps(text)
    return fps and (fps.num .. "/" .. fps.den) or "nil"
end
check("23.976 is 24000/1001", rate("23.976") == "24000/1001")
check("29.97 DF is 30000/1001", rate("29.97 DF") == "30000/1001")
check("59.94 is 60000/1001", rate("59.94") == "60000/1001")
check("25 is 25/1", rate(25) == "25/1")
check("30 is not taken for 29.97", rate("30") == "30/1")
check("garbage has no rate", rate("abc") == "nil")
check("DF: one hour is 107892 frames", H.timecode_to_frame("01:00:00;00", 30, true) == 107892)
check("DF: labels 0 and 1 are skipped at minute 1", H.frame_to_timecode(1800, 30, true) == "00:01:00;02")
check("DF: nothing is skipped at minute 10", H.frame_to_timecode(17982, 30, true) == "00:10:00;00")
check("DF 59.94: four labels are skipped", H.frame_to_timecode(3600, 60, true) == "00:01:00;04")
for _, case in ipairs({ { 30, true }, { 60, true }, { 24, false }, { 25, false } }) do
    local bad
    for frame = 0, 215784, 997 do
        if H.timecode_to_frame(H.frame_to_timecode(frame, case[1], case[2]), case[1], case[2]) ~= frame then
            bad = frame
            break
        end
    end
    check("timecode round trip at " .. case[1] .. (case[2] and " DF" or ""), bad == nil, bad)
end
local sixty, slow = { num = 60, den = 1 }, { num = 24, den = 1 }
for _, fps in ipairs({ "23.976", "24", "25", "29.97", "30", "50", "59.94", "60" }) do
    local tl, wrong = H.parse_fps(fps), nil
    for want = 1, 2000 do
        local got = H.duration_rules(H.end_frame_for(want, tl, sixty), tl, sixty).scaled_floor
        if got ~= want then wrong = want .. " gives " .. got break end
    end
    check("a 60 fps template reaches every duration at " .. fps, wrong == nil, wrong)
end
check("a slower template stays below the duration it can't reach",
    H.duration_rules(H.end_frame_for(48, sixty, slow), sixty, slow).scaled_floor == 47)
check("json escapes quotes, line breaks and keeps UTF-8", H.json({ a = 'x"\n\195\177' }) == '{"a":"x\\"\\u000a\195\177"}')
check("json writes lists and nulls", H.json({ 1, 2.5, false }) == "[1,2.5,false]" and H.json(0 / 0) == "null")

---------------------------------------------------------------------------
-- Fake Resolve
---------------------------------------------------------------------------

local WORK = os.tmpname()
os.remove(WORK)
WORK = WORK .. " \195\177 probe"
for _, dir in ipairs({ "fixtures", "out/render", "out/" .. H.RENDER_SPECIAL_DIR, "out/user_render", "out/srt",
    "out/stills", "paths/" .. H.SPECIAL_DIRS[1], "paths/" .. H.SPECIAL_DIRS[2] }) do
    os.execute('mkdir -p "' .. WORK .. "/" .. dir .. '"')
end
local function write_all(path, text)
    local file = assert(io.open(path, "wb"))
    file:write(text)
    file:close()
end
write_all(WORK .. "/fixtures/external_utf8.txt", H.EXTERNAL_TEXT)

local calls, violations, written

-- An API object: every method call is logged, unknown methods are nil.
local function object(kind, methods, fields)
    local self = fields or {}
    return setmetatable(self, { __index = function(_, name)
        local fn = methods[name]
        if fn == nil then return nil end
        return function(obj, ...)
            calls[#calls + 1] = kind .. ":" .. name
            return fn(obj, ...)
        end
    end })
end

local next_id = 0
local function new_id()
    next_id = next_id + 1
    return "id-" .. next_id
end

-- endFrame counts template frames when `append_rule` is "template".
local function new_world(project_name, append_rule, template_fps)
    template_fps = template_fps or "60"
    local world = { rate = "24", drop = false, page = "edit", jobs = {}, presets = { "H.264 Master", "Audio Only" }, timelines = {},
        deliver = { format = "mov", codec = "H264", mode = 1, TargetDir = "", CustomName = nil,
            ExportVideo = true, ExportAudio = true } }

    local function copy(t)
        local out = {}
        for k, v in pairs(t) do out[k] = v end
        return out
    end

    local function item_of(track, first, last, name, extra)
        local item
        item = object("TimelineItem", {
            GetStart = function() if item.alive then return first end end,
            GetEnd = function() if item.alive then return last end end,
            GetDuration = function() if item.alive then return last - first end end,
            GetName = function() return name end,
            GetUniqueId = function() return item.id end,
            GetSourceStartFrame = function() return 0 end,
            GetSourceStartTime = function() return 0 end,
            GetFusionCompCount = function() return extra and 1 or 0 end,
            GetFusionCompByIndex = function() return extra end,
        }, { id = new_id(), alive = true, first = first, last = last })
        track.items[#track.items + 1] = item
        return item
    end

    local function comp_of(macro)
        local function tool(name)
            local inputs = { Font = "Open Sans", Style = "Bold" }
            return object(name, {
                SetInput = function(_, key, value) inputs[key] = value end,
                GetInput = function(_, key) return inputs[key] end,
                SetData = function() end,
            })
        end
        local tools = { Template = tool("TextPlus"), AutoSubs = macro and tool("Macro") or nil }
        return object("Comp", {
            FindTool = function(_, name) return tools[name] end,
            FindToolByID = function(_, id) return id == "TextPlus" and tools.Template or nil end,
            GetPrefs = function() return 24 end,
        })
    end

    local function clip_of(name, props, extra)
        local clip = object("MediaPoolItem", {
            GetName = function() return name end,
            GetUniqueId = function(self) return self.id end,
            GetClipProperty = function(_, key) if key then return props[key] end return copy(props) end,
        }, { id = new_id(), props = props })
        for k, v in pairs(extra or {}) do rawset(clip, k, v) end
        return clip
    end

    local function folder_of(name)
        local folder
        folder = object("Folder", {
            GetName = function() return name end,
            GetUniqueId = function() return folder.id end,
            GetSubFolderList = function() return folder.folders end,
            GetClipList = function() return folder.clips end,
        }, { id = new_id(), folders = {}, clips = {} })
        return folder
    end

    local root = folder_of("Master")
    local current_folder, current_timeline, project

    local function timeline_of(name)
        local tl
        local function start_frame()
            return H.timecode_to_frame(tl.start_tc, H.parse_fps(tl.rate).nominal, tl.drop)
        end
        local function end_frame()
            local last = start_frame()
            for _, kind in ipairs({ "video", "audio", "subtitle" }) do
                for _, track in ipairs(tl.tracks[kind]) do
                    for _, item in ipairs(track.items) do last = math.max(last, item.last) end
                end
            end
            return last
        end
        local function track_at(kind, i) return tl.tracks[kind][i] end
        tl = object("Timeline", {
            GetName = function() return name end,
            GetUniqueId = function() return tl.id end,
            GetStartFrame = function() return start_frame() end,
            GetEndFrame = function() return end_frame() end,
            GetStartTimecode = function() return tl.start_tc end,
            SetStartTimecode = function(_, tc) tl.start_tc = tc return true end,
            GetCurrentTimecode = function() return tl.playhead end,
            SetCurrentTimecode = function(_, tc) tl.playhead = tc return true end,
            GetSetting = function(_, key)
                if key == nil then return { timelineFrameRate = tl.rate } end
                if key == "timelineFrameRate" then return tl.rate end
                if key == "timelineDropFrameTimecode" then return tl.drop and "1" or "0" end
                return ""
            end,
            SetSetting = function(_, key, value)
                if key ~= "timelineFrameRate" then return true end
                if H.parse_fps(value).den ~= 1 then return false end
                tl.rate, tl.drop = value, false
                return true
            end,
            GetTrackCount = function(_, kind) return #tl.tracks[kind] end,
            GetTrackName = function(_, kind, i) return track_at(kind, i).name end,
            SetTrackName = function(_, kind, i, value) track_at(kind, i).name = value return true end,
            GetTrackSubType = function() return "stereo" end,
            GetIsTrackEnabled = function(_, kind, i) return track_at(kind, i).enabled end,
            SetTrackEnable = function(_, kind, i, on)
                if world.page ~= "deliver" then track_at(kind, i).enabled = on end
                return true
            end,
            GetIsTrackLocked = function(_, kind, i) return track_at(kind, i).locked end,
            SetTrackLock = function(_, kind, i, on) track_at(kind, i).locked = on return true end,
            AddTrack = function(_, kind)
                table.insert(tl.tracks[kind], { name = kind .. " " .. (#tl.tracks[kind] + 1), enabled = true, locked = false, items = {} })
                return true
            end,
            DeleteTrack = function(_, kind, i) table.remove(tl.tracks[kind], i) return true end,
            GetItemListInTrack = function(_, kind, i)
                local out = {}
                for _, item in ipairs(track_at(kind, i) and track_at(kind, i).items or {}) do out[#out + 1] = item end
                return out
            end,
            DeleteClips = function(_, doomed)
                for _, item in ipairs(doomed) do
                    item.alive = false
                    for _, tracks in pairs(tl.tracks) do
                        for _, track in ipairs(tracks) do
                            for k = #track.items, 1, -1 do
                                if track.items[k] == item then table.remove(track.items, k) end
                            end
                        end
                    end
                end
                return true
            end,
            GetMarkInOut = function()
                local m = tl.marks
                return { video = { ["in"] = m[1], out = m[2] }, audio = { ["in"] = m[1], out = m[2] } }
            end,
            SetMarkInOut = function(_, a, b)
                tl.marks = { a, world.page ~= "deliver" and b or nil }
                return true
            end,
            ClearMarkInOut = function() tl.marks = {} return true end,
        }, { id = new_id(), rate = world.rate, drop = world.drop, start_tc = world.drop and "01:00:00;00" or "01:00:00:00",
            playhead = "01:00:00:00", marks = {},
            tracks = { video = { { name = "Video 1", enabled = true, locked = false, items = {} } },
                audio = { { name = "Audio 1", enabled = true, locked = false, items = {} } }, subtitle = {} } })
        tl.start_of, tl.end_of = start_frame, end_frame
        return tl
    end

    local function append(infos)
        local out = {}
        for i, info in ipairs(infos) do
            local clip = info.mediaPoolItem or info
            if clip.subtitle then
                violations[#violations + 1] = "AppendToTimeline with a subtitle clip"
                error("Resolve would crash here")
            end
            local tl = current_timeline
            local fps = H.parse_fps(tl.rate)
            local first, frames, kind, index
            if info.mediaPoolItem then
                kind, index = info.mediaType == 2 and "audio" or "video", info.trackIndex
                first, frames = info.recordFrame, info.endFrame - info.startFrame
                if clip.comp and append_rule == "template" then
                    local tpl = H.parse_fps(clip.props.FPS)
                    frames = math.max(1, math.floor(frames * fps.num * tpl.den / (fps.den * tpl.num)))
                end
            else
                kind, index, first = "audio", 1, tl.end_of()
                frames = math.floor(12 * fps.num / fps.den)
            end
            local track = tl.tracks[kind][index]
            local blocked = false
            for _, item in ipairs(track.items) do
                if first < item.last and item.first < first + frames then blocked = true end
            end
            if blocked then
                out[i] = object("DeadItem", {})
            else
                out[i] = item_of(track, first, first + frames, clip:GetName(), clip.comp and comp_of(clip.macro))
            end
        end
        return out
    end

    local media_pool = object("MediaPool", {
        GetRootFolder = function() return root end,
        SetCurrentFolder = function(_, folder) current_folder = folder return true end,
        GetCurrentFolder = function() return current_folder end,
        AddSubFolder = function(_, parent, name)
            local folder = folder_of(name)
            parent.folders[#parent.folders + 1] = folder
            return folder
        end,
        ImportMedia = function(_, paths)
            local name = paths[1]:match("([^/]+)$")
            local is_srt = name:match("%.srt$") ~= nil
            if not is_srt then
                check("imported media exists in the work folder: " .. name, paths[1]:sub(1, #WORK) == WORK)
            end
            local clip = clip_of(name, { ["Clip Name"] = name, ["File Path"] = paths[1], Type = is_srt and "Subtitle" or "Audio",
                Frames = is_srt and "" or "288", FPS = is_srt and "" or "24" }, { subtitle = is_srt or nil })
            current_folder.clips[#current_folder.clips + 1] = clip
            return { clip }
        end,
        ImportFolderFromFile = function(_, path)
            if not path:match("caption%-bin%.drb$") then return false end
            local bin = folder_of("AutoSubs")
            bin.clips = {
                clip_of("Basic Template", { FPS = template_fps, Type = "T\195\173tulo \226\128\147 Fusion", Frames = "120" }, { comp = true }),
                clip_of("AutoSubs Caption 2026-09-16", { FPS = template_fps, Type = "T\195\173tulo \226\128\147 Fusion", Frames = "120" },
                    { comp = true, macro = true }),
            }
            root.folders[#root.folders + 1] = bin
            return true
        end,
        CreateEmptyTimeline = function(_, name)
            local tl = timeline_of(name)
            world.timelines[#world.timelines + 1] = tl
            current_timeline = tl
            return tl
        end,
        AppendToTimeline = function(_, infos) return append(infos) end,
    })

    -- The Deliver range as frames; also what a render job reports.
    local function job_info(id)
        local d, tl = world.deliver, current_timeline
        local whole_in, whole_out = tl.start_of(), tl.end_of() - 1
        return { JobId = id, TargetDir = d.TargetDir, OutputFilename = (d.CustomName or tl:GetName()) .. "." .. (d.wav and "wav" or "mov"),
            TimelineName = tl:GetName(), MarkIn = tl.marks[1] and tl.start_of() + tl.marks[1] or whole_in,
            MarkOut = tl.marks[2] and tl.start_of() + tl.marks[2] or whole_out, IsExportVideo = d.ExportVideo, IsExportAudio = d.ExportAudio }
    end

    project = object("Project", {
        GetName = function() return project_name end,
        GetUniqueId = function() return "project-1" end,
        GetMediaPool = function() return media_pool end,
        GetCurrentTimeline = function() return current_timeline end,
        SetCurrentTimeline = function(_, tl) current_timeline = tl return true end,
        GetTimelineCount = function() return #world.timelines end,
        GetTimelineByIndex = function(_, i) return world.timelines[i] end,
        GetSetting = function(_, key)
            if key == "timelineFrameRate" then return world.rate end
            if key == "timelineDropFrameTimecode" then return world.drop and "1" or "0" end
            return { timelineFrameRate = world.rate }
        end,
        SetSetting = function(_, key, value)
            if #world.timelines > 0 then return false end
            if key == "timelineFrameRate" then world.rate = value end
            if key == "timelineDropFrameTimecode" then world.drop = value == "1" end
            return true
        end,
        GetRenderFormats = function() return { QuickTime = "mov", Wave = "wav" } end,
        GetRenderCodecs = function(_, format) return format == "mov" and { ["H.264"] = "H264" } or {} end,
        GetCurrentRenderFormatAndCodec = function() return { format = world.deliver.format, codec = world.deliver.codec } end,
        SetCurrentRenderFormatAndCodec = function(_, format, codec)
            if format ~= "mov" then return false end
            world.deliver.format, world.deliver.codec, world.deliver.wav = format, codec, nil
            return true
        end,
        GetCurrentRenderMode = function() return world.deliver.mode end,
        SetCurrentRenderMode = function(_, mode) world.deliver.mode = mode return true end,
        GetRenderPresetList = function()
            world.page = "deliver"
            local out = {}
            for i, preset in ipairs(world.presets) do out[i] = type(preset) == "table" and preset.name or preset end
            return out
        end,
        SaveAsNewRenderPreset = function(_, name)
            world.page = "deliver"
            table.insert(world.presets, { name = name, saved = copy(world.deliver) })
            return true
        end,
        LoadRenderPreset = function(_, name)
            local d = world.deliver
            world.page = "deliver"
            for _, preset in ipairs(world.presets) do
                if preset == name then
                    d.format, d.codec, d.wav, d.ExportVideo, d.ExportAudio = "unknown", "", true, false, true
                    return true
                elseif type(preset) == "table" and preset.name == name then
                    for _, key in ipairs({ "format", "codec", "wav", "ExportVideo", "ExportAudio" }) do d[key] = preset.saved[key] end
                    return true
                end
            end
            return false
        end,
        DeleteRenderPreset = function(_, name)
            for i, preset in ipairs(world.presets) do
                if type(preset) == "table" and preset.name == name then table.remove(world.presets, i) return true end
            end
            return false
        end,
        SetRenderSettings = function(_, settings)
            if settings.TargetDir == "" then return false end
            world.page = "deliver"
            for _, key in ipairs({ "TargetDir", "CustomName", "ExportVideo", "ExportAudio" }) do
                if settings[key] ~= nil then world.deliver[key] = settings[key] end
            end
            if settings.SelectAllFrames then
                current_timeline.marks = {}
            elseif settings.MarkIn then
                current_timeline.marks = { settings.MarkIn - current_timeline.start_of(), settings.MarkOut - current_timeline.start_of() }
            end
            return true
        end,
        AddRenderJob = function()
            world.page = "deliver"
            if world.deliver.TargetDir == "" then
                violations[#violations + 1] = "a render job without a location, which opens a dialog"
                return ""
            end
            local id = new_id()
            world.jobs[#world.jobs + 1] = job_info(id)
            return id
        end,
        GetRenderJobList = function()
            local out = {}
            for i, job in ipairs(world.jobs) do out[i] = job end
            return out
        end,
        DeleteRenderJob = function(_, id)
            for i, job in ipairs(world.jobs) do
                if job.JobId == id then table.remove(world.jobs, i) return true end
            end
            return false
        end,
        StartRendering = function(_, id)
            for _, job in ipairs(world.jobs) do
                if job.JobId == id then
                    write_all(job.TargetDir .. "/" .. job.OutputFilename, "RIFF")
                    local off = current_timeline.tracks.audio[2] and not current_timeline.tracks.audio[2].enabled
                    if job.TargetDir:find("out/render", 1, true) then world.rendered_without_second = off end
                    return true
                end
            end
            return false
        end,
        -- Resolve translates JobStatus.
        GetRenderJobStatus = function() return { JobStatus = "Finalizado", CompletionPercentage = 100 } end,
        IsRenderingInProgress = function() return false end,
        ExportCurrentFrameAsStill = function(_, path) write_all(path, "PNG") return true end,
    })

    if project_name == "Client project" then
        current_timeline = timeline_of("Timeline 1")
        world.timelines[1] = current_timeline
        item_of(current_timeline.tracks.video[1], current_timeline.start_of(), current_timeline.start_of() + 500, "clip.mov")
    end

    local manager = object("ProjectManager", {
        GetCurrentProject = function() return project end,
        SaveProject = function() return true end,
    })
    world.resolve = object("Resolve", {
        GetProjectManager = function() return manager end,
        GetProductName = function() return "DaVinci Resolve" end,
        GetVersion = function() return { 21, 0, 4, 5, "" } end,
        GetVersionString = function() return "21.0.4.5" end,
        GetCurrentPage = function() return world.page end,
        OpenPage = function(_, page) world.page = page return true end,
    })
    -- What the user does by hand between the two runs.
    function world.insert_srt(timeline_name, srt_path, rule, track_index)
        local tl
        for _, candidate in ipairs(world.timelines) do
            if candidate:GetName() == timeline_name then tl = candidate end
        end
        while #tl.tracks.subtitle < track_index do tl:AddTrack("subtitle") end
        local fps, drop = H.parse_fps(tl.rate), tl.drop
        local function ms(h, m, s, f) return ((h * 60 + m) * 60 + s) * 1000 + f end
        for a, b, c, d, e, f, g, h, text in read_all(srt_path):gmatch(
            "(%d+):(%d+):(%d+),(%d+) %-%-> (%d+):(%d+):(%d+),(%d+)\n([^\n]+)") do
            local first = H.predict_cue_frame(ms(a, b, c, d), fps, tl.start_of(), drop)[rule]
            local last = H.predict_cue_frame(ms(e, f, g, h), fps, tl.start_of(), drop)[rule]
            item_of(tl.tracks.subtitle[track_index], first, last, text)
        end
    end
    return world
end

---------------------------------------------------------------------------
-- Host globals and the run itself
---------------------------------------------------------------------------

local function run_probe(world)
    calls, violations, written = {}, {}, {}
    fu = setmetatable({}, { __index = function(_, name)
        if name == "UIManager" then
            violations[#violations + 1] = "fu.UIManager looked up"
            return nil
        elseif name == "Execute" then
            return function() violations[#violations + 1] = "fusion:Execute called" end
        elseif name == "MapPath" then
            return function(_, path) return "/mapped/" .. path end
        elseif name == "FontManager" then
            return { GetFontList = function() return { ["Hiragino Sans"] = { W3 = true, W6 = true }, ["Geeza Pro"] = { "Regular" } } end }
        elseif name == "OpenFile" then
            return function(_, path, mode)
                if mode == 2 then written[#written + 1] = path end
                local file = io.open(path, mode == 2 and "wb" or "rb")
                if not file then return nil end
                return {
                    WriteLine = function(_, text) file:write(text, "\n") end,
                    ReadLine = function()
                        local line = file:read("*l")
                        return line and (line .. "\n") or nil
                    end,
                    GetFileSize = function() return file:seek("end") end,
                    Close = function() file:close() end,
                }
            end
        end
        return nil
    end })
    bmd = {
        wait = function() end,
        fileexists = function(path)
            local file = io.open(path, "rb")
            if file then file:close() end
            return file ~= nil
        end,
        direxists = function(path) return path:sub(1, #WORK) == WORK and (os.rename(path, path) and true or false) end,
    }
    resolve = world.resolve
    local real_print, lines = print, {}
    print = function(text) lines[#lines + 1] = tostring(text) end
    local source = probe_source:gsub("__TIMELINE_PROBE_WORK_DIR__", function() return WORK end, 1)
    local ok, err = pcall(assert(load_text(source, "@timeline_probe.lua")))
    print = real_print
    fu, bmd, resolve = nil, nil, nil
    return ok, err, table.concat(lines, "\n")
end

local function no_script_errors(label, ok, err, output)
    check(label .. " finishes", ok, err)
    check(label .. " has no script errors", not output:find("script error", 1, true), output:match("[^\n]*script error[^\n]*"))
    check(label .. " breaks no rule", #violations == 0, table.concat(violations, "; "))
    for _, path in ipairs(written) do
        if path:sub(1, #WORK) ~= WORK then check(label .. " writes only in its work folder", false, path) end
    end
end

-- 1. The user's own project: nothing may change.
do
    local world = new_world("Client project", "template")
    local ok, err, output = run_probe(world)
    no_script_errors("user project", ok, err, output)
    local changing = {}
    for _, name in ipairs(calls) do
        local method = name:match(":(.+)$")
        if not (method:match("^Get") or method:match("^Is")) then changing[#changing + 1] = name end
    end
    check("user project: only Get/Is calls reach Resolve", #changing == 0, table.concat(changing, ", "))
    check("user project: says why it stopped", output:find("Timeline tests skipped", 1, true) ~= nil)
end

-- 2. A throwaway project with a whole rate, for both possible meanings of endFrame.
local function timeline_named(world, prefix)
    for _, tl in ipairs(world.timelines) do
        if tl:GetName():sub(1, #prefix) == prefix then return tl end
    end
end

local function first_run(label, world)
    os.execute('rm -f "' .. WORK .. '"/out/done_* "' .. WORK .. '"/out/results_*')
    local ok, err, output = run_probe(world)
    no_script_errors(label .. ", run 1", ok, err, output)
    for line in output:gmatch("[^\n]+") do
        if line:find("^  %[FAIL%]") then check(label .. ", run 1 has no FAIL", false, line) end
        if line:find("^  %[WARN%][^\n]*%.config") then check(label .. ", run 1 has every rate", false, line) end
    end
    check(label .. ": the template is imported once", select(2, output:gsub("%[PASS%] template.import_drb", "")) == 1)
    check(label .. ": render state comes back", select(2, output:gsub("%[PASS%] render%.R%d%.state_restored", "")) == 3)
    local audio = timeline_named(world, "Probe TA")
    check(label .. ": the user's In/Out marks are back", audio.marks[1] == 100 and audio.marks[2] == 300)
    check(label .. ": the second track was off in the export and is back", world.rendered_without_second == true
        and audio.tracks.audio[2].enabled == true)
    check(label .. ": no render job or preset is left", #world.jobs == 0 and #world.presets == 2)
    check(label .. ": the user's location and name are back", world.deliver.TargetDir == WORK .. "/out/user_render"
        and world.deliver.CustomName == "user_custom_name")
    return output
end

local function steps(output)
    return select(2, output:gsub("\n%s+EN: ", ""))
end

for _, case in ipairs({ { "template", "60" }, { "template", "24" }, { "timeline", "60" } }) do
    local append_rule, template_fps = case[1], case[2]
    local label = "probe project (" .. append_rule .. " frames, " .. template_fps .. " fps template)"
    local world = new_world("AUTOSUBS PROBE", append_rule, template_fps)
    local output = first_run(label, world)
    check(label .. ": builds only the whole rates", #world.timelines == 7 and output:find("T1.config", 1, true) == nil)
    local pass = append_rule == "template" and "P2" or "P1"
    for _, id in ipairs(template_fps == "60" and { "T4", "T5", "T6", "T7", "T9", "TT" } or { "T5" }) do
        check(label .. ": " .. id .. " finds the right endFrame rule",
            output:find("[PASS] textplus." .. id .. "." .. pass .. " ::", 1, true) ~= nil)
    end
    if template_fps == "24" then
        -- A 24 fps template cannot express every duration on a faster timeline.
        for id, frames in pairs({ T7 = "2.083", T9 = "2.500" }) do
            check(label .. ": " .. id .. " reports how coarse endFrame is", output:find("textplus%." .. id
                .. "%.P2 ::[^\n]*one endFrame step is " .. frames:gsub("%.", "%%.") .. " timeline frames") ~= nil)
        end
    end
    check(label .. ": T4 locks its first subtitle track", timeline_named(world, "Probe T4").tracks.subtitle[1].locked == true)
    check(label .. ": asks for one insertion and the other rates", steps(output) == 2
        and output:find("Insertar subtítulos seleccionados en…", 1, true) and output:find("AUTOSUBS PROBE 23.976", 1, true) ~= nil)

    world.insert_srt("Probe T4 25 00h", WORK .. "/out/srt/probe_T4.srt", "label_floor", 2)
    local timelines = #world.timelines
    local ok, err
    ok, err, output = run_probe(world)
    no_script_errors(label .. ", run 2", ok, err, output)
    check(label .. ": run 2 creates no timeline", #world.timelines == timelines)
    check(label .. ": run 2 skips what is measured", output:find("render: measured in an earlier run", 1, true) ~= nil
        and output:find("textplus: measured in an earlier run", 1, true) ~= nil)
    check(label .. ": T4 truncation is recognised", output:find("srt%.T4%.calibration :: 7/7[^\n]*best start rule%(s%) [%w_=]*label_floor") ~= nil,
        output:match("[^\n]*srt.T4.calibration[^\n]*"))
    check(label .. ": run 2 asks for nothing else", output:find("Manual steps", 1, true) == nil)
end

-- 3. One project per fractional rate, which takes the rate from its name.
for name, case in pairs({
    ["AUTOSUBS PROBE 23.976"] = { "T1", "23.976 NDF 01h", "real_round", 1 },
    ["AUTOSUBS PROBE 29.97 DF"] = { "T2", "29.97 DF 01h", "label_round", 1 },
    ["AUTOSUBS PROBE 29.97 NDF"] = { "T3" },
    ["AUTOSUBS PROBE 59.94 DF"] = { "T8" },
    ["AUTOSUBS PROBE 59.94"] = { "T10" },
}) do
    local id, title, rule, track = case[1], case[2], case[3], case[4]
    local world = new_world(name, "template")
    local output = first_run(name, world)
    check(name .. ": has its rate", output:find("[PASS] " .. id .. ".config", 1, true) and #world.timelines == 2)
    check(name .. ": exports audio at that rate", output:find("[PASS] TA.config", 1, true) ~= nil)
    check(name .. ": places captions", output:find("[PASS] textplus." .. id .. ".P2 ::", 1, true) ~= nil)
    check(name .. ": asks for its insertion", steps(output) == (rule and 1 or 0))
    if rule then
        world.insert_srt("Probe " .. id .. " " .. title, WORK .. "/out/srt/probe_" .. id .. ".srt", rule, track)
        local ok, err
        ok, err, output = run_probe(world)
        no_script_errors(name .. ", run 2", ok, err, output)
        check(name .. ": recognises how times are read", output:find("srt%." .. id
            .. "%.calibration :: 7/7[^\n]*best start rule%(s%) [%w_=]*" .. rule) ~= nil,
            output:match("[^\n]*srt." .. id .. ".calibration[^\n]*"))
    end
end

os.execute('rm -rf "' .. WORK .. '"')
print(string.format("%d passed, %d failed", passed, failed))
os.exit(failed == 0 and 0 or 1)
