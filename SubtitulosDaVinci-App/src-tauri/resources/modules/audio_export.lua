-- Renders the timeline's audio to a WAV file and puts everything back.
--
-- Rendering is the one export that respects cuts, speed changes, effects and the
-- mix. To get only the dialogue tracks the others are turned off for a moment.
-- What the user had is saved first, also to a file in the mailbox folder, and
-- comes back after success, failure, cancellation or a restart of this script.
--
-- Measured on 21.0.4.5:
--   * On the Deliver page SetTrackEnable returns true and does nothing, and
--     SetMarkInOut loses the Out point. Both are used on Edit and read back.
--   * Every render setting call opens the Deliver page, and setting a range moves
--     the timeline's In/Out marks. That fixes the order for putting things back:
--     render settings, then on Edit the marks, tracks and playhead, then the page.
--   * Deliver keeps a playhead of its own, left at the last frame rendered.
--   * Fusion and Media have no timecode to read.
--   * WAV can only be chosen by loading a preset, and afterwards Resolve calls the
--     format "unknown". The name of the queued file is what tells.
--   * MarkIn and MarkOut are both rendered.
--   * Render presets leave out the target folder. It can be read from the file of
--     an exported preset, but not be emptied again. Never add a job to find it out:
--     without a folder Resolve opens a dialog and the script waits for the user.
--   * Each time the Deliver page closes, everything there goes back to the user's
--     preset that is chosen. When none is, only the file name goes back, to the
--     timeline's. Deleting any preset leaves none chosen.
--   * JobStatus is translated, so only Error and CompletionPercentage are read.
--
---@diagnostic disable: undefined-global
local env = SDV_require("resolve_env")
local files = SDV_require("files")
local timecode = SDV_require("timecode")
local call, read_marks = env.call, env.read_marks

local M = {}

M.FILE_PREFIX = "subtitulos-davinci-exported-audio-"
local BACKUP_PRESET_PREFIX = "SubtitulosDaVinci-Backup-"
local AUDIO_PRESET = "Audio Only"
local STATE_FILE = "export-state.json"

local SAMPLE_RATE = 48000
-- A WAV can't be larger than 4 GB, which 24-bit stereo reaches after 4 hours.
local MAX_24_BIT_SECONDS = 3.5 * 3600
-- How long the percentage may stand still. Resolve on Linux takes a job for a folder
-- outside its storage locations, never begins it and says nothing.
local STALL_SECONDS = 180

local running = nil  -- the export in progress
local last_result = nil -- how the last one ended, for the app's next question

-- Thrown inside the protected parts below and turned into the reply.
local function fail(code, message, detail)
    error({ code = code, message = message, detail = detail }, 0)
end

local function failure(err)
    if type(err) ~= "table" then
        err = { code = "render_failed", message = "Audio export failed in Resolve", detail = tostring(err) }
    end
    return {
        active = false,
        progress = 0,
        error = true,
        code = err.code,
        message = err.message,
        detail = tostring(err.detail or ""),
    }
end

-- ---------------------------------------------------------------------------
-- The user's state
-- ---------------------------------------------------------------------------

-- nil when this version can't tell: then tracks must not be touched either.
local function read_tracks(timeline)
    local tracks = {}
    for i = 1, call(timeline, "GetTrackCount", "audio") or 0 do
        local enabled = call(timeline, "GetIsTrackEnabled", "audio", i)
        if type(enabled) ~= "boolean" then return nil end
        tracks[i] = enabled
    end
    return tracks
end

-- Turn audio tracks on or off. Returns the numbers of those that would not change.
local function set_tracks(ctx, timeline, wanted)
    local tracks, stuck = {}, {}
    for i, on in ipairs(wanted) do tracks[i] = { kind = "audio", index = i, on = on } end
    for n, track in ipairs(env.set_tracks(ctx.resolve, timeline, tracks)) do stuck[n] = track.index end
    return stuck
end

local function return_to_page(ctx, page)
    if page and call(ctx.resolve, "GetCurrentPage") ~= page then
        call(ctx.resolve, "OpenPage", page)
    end
end

-- Read before anything about presets, since even asking for their list opens
-- Deliver, and not while something renders, when Resolve doesn't tell the page.
local function save_state(ctx, project, timeline)
    local page = call(ctx.resolve, "GetCurrentPage")
    local position = call(timeline, "GetCurrentTimecode")
    if not position then
        call(ctx.resolve, "OpenPage", "edit")
        position = call(timeline, "GetCurrentTimecode")
    end
    return {
        projectId = call(project, "GetUniqueId"),
        timelineId = call(timeline, "GetUniqueId"),
        page = page,
        timecode = position,
        marks = read_marks(timeline),
        tracks = read_tracks(timeline),
    }
end

local function restore_playhead(timeline, position)
    local now = call(timeline, "GetCurrentTimecode")
    if position and now and now ~= position then
        call(timeline, "SetCurrentTimecode", position)
    end
end

local XML_ENTITIES = { lt = "<", gt = ">", quot = '"', apos = "'", amp = "&" }

local function find_job(project, id)
    for _, entry in ipairs(call(project, "GetRenderJobList") or {}) do
        if entry.JobId == id or entry.Id == id then return entry end
    end
    return {}
end

local function is_backup(name)
    return name:sub(1, #BACKUP_PRESET_PREFIX) == BACKUP_PRESET_PREFIX
end

-- The names of the user's presets and of the ones that come with Resolve.
local function preset_names(project)
    local names = {}
    for _, name in pairs(call(project, "GetRenderPresetList") or {}) do
        if type(name) == "string" and not is_backup(name) then names[#names + 1] = name end
    end
    return names
end

-- A preset as Resolve writes it to a file; nil when it doesn't, as with its own ones.
local function read_preset(ctx, name)
    -- These can't be in the name of a file.
    if name:find('[/\\:*?"<>|]') then return nil end
    if not call(ctx.resolve, "ExportRenderPreset", name, ctx.mailbox) then return nil end
    local path = ctx.join(ctx.mailbox, name .. ".xml")
    local text = files.read(path)
    files.remove(path)
    return text
end

-- One value of it: "" when it is empty, nil when it isn't there.
local function preset_value(text, key)
    if text:find("<" .. key .. "/>", 1, true) then return "" end
    local value = text:match("<" .. key .. ">(.-)</" .. key .. ">")
    return value and (value:gsub("&(%a+);", XML_ENTITIES))
end

-- What is left to compare of a preset without its id, its folder, which loading it
-- doesn't bring back, and the mark of having begun as one of Resolve's own. That one
-- is in a list of values in hexadecimal: how many there are, and each with its name.
local PRESET_TYPE = "00000014" .. ("PresetType"):gsub(".", function(letter)
    return string.format("00%02x", letter:byte())
end) .. "0000000200" .. ("%x"):rep(8)
local function preset_settings(text)
    return (text:gsub('DbId="[^"]*"', "")
        :gsub("<RecordTargetDir>.-</RecordTargetDir>", "<RecordTargetDir/>")
        :gsub("(<FieldsBlob>" .. ("%x"):rep(8) .. ")" .. ("%x"):rep(8), "%1")
        :gsub(PRESET_TYPE, ""))
end

-- The preset of the user that is chosen on the Deliver page, which the API doesn't
-- tell: the one whose settings are all the ones there now.
local function chosen_preset(ctx, project, text)
    local now = preset_settings(text)
    for _, name in ipairs(preset_names(project)) do
        local preset = read_preset(ctx, name)
        if preset and preset_settings(preset) == now then return name end
    end
end

-- Returns what the backup says about the name of the file.
local function save_render_settings(ctx, project, state)
    local format = call(project, "GetCurrentRenderFormatAndCodec")
    if type(format) == "table" and format.format and format.codec then
        state.format, state.codec = format.format, format.codec
    end
    state.renderMode = call(project, "GetCurrentRenderMode")
    -- A preset holds what the API can't read back: folder, name, codec options.
    local name = BACKUP_PRESET_PREFIX .. os.date("!%Y%m%d-%H%M%S") .. "-" .. math.random(1000, 9999)
    if not call(project, "SaveAsNewRenderPreset", name) then return end
    state.preset = name
    local text = read_preset(ctx, name)
    if not text then return end
    state.targetDir = preset_value(text, "RecordTargetDir")
    state.chosen = chosen_preset(ctx, project, text)
    return preset_value(text, "RecordPrefix")
end

-- Whether the next delivery has a name of its own. The backup can't tell: without one it
-- says "Untitled", in the language of Resolve. A job does, but it needs a folder: ours.
local function has_own_file_name(project, timeline, folder)
    if not call(project, "LoadRenderPreset", AUDIO_PRESET) then return false end
    call(project, "SetCurrentRenderMode", 1)
    if not call(project, "SetRenderSettings", { TargetDir = folder }) then return false end
    local id = call(project, "AddRenderJob")
    if type(id) ~= "string" or id == "" then return false end
    local file = tostring(find_job(project, id).OutputFilename)
    call(project, "DeleteRenderJob", id)
    -- Resolve changes the signs that can't be in the name of a file.
    local function letters(text) return (text:gsub("[%p%s]", "")) end
    return letters((file:gsub("%.%w+$", ""))) ~= letters(tostring(call(timeline, "GetName")))
end

local function restore_render_settings(project, state)
    if state.preset then
        call(project, "LoadRenderPreset", state.preset)
        call(project, "DeleteRenderPreset", state.preset)
        -- Last, because taking a preset away leaves none chosen.
        if state.chosen and not call(project, "LoadRenderPreset", state.chosen) then state.chosen = nil end
    end
    local now = call(project, "GetCurrentRenderFormatAndCodec")
    if state.format and type(now) == "table" and (now.format ~= state.format or now.codec ~= state.codec) then
        call(project, "SetCurrentRenderFormatAndCodec", state.format, state.codec)
        now = call(project, "GetCurrentRenderFormatAndCodec")
    end
    if state.renderMode ~= nil and call(project, "GetCurrentRenderMode") ~= state.renderMode then
        call(project, "SetCurrentRenderMode", state.renderMode)
    end
    if not state.preset then
        -- Without the backup the export flags would stay on audio only.
        call(project, "SetRenderSettings", { SelectAllFrames = true, ExportVideo = true, ExportAudio = true })
    end
    -- A folder that was empty gets the user's own video folder, so that their next
    -- render doesn't end up among the app's files.
    local dir = state.targetDir ~= "" and state.targetDir or state.defaultDir
    if dir then call(project, "SetRenderSettings", { TargetDir = dir }) end
    return state.preset ~= nil and state.targetDir ~= nil and (not state.format
        or (type(now) == "table" and now.format == state.format and now.codec == state.codec))
end

-- Put back what save_state read, in the only order that works. Returns what could
-- not be restored, as a list, and apart the file name of the next delivery when the
-- user has to write it again.
local function restore_state(ctx, project, timeline, state)
    local problems = {}
    if state.format or state.preset then
        if not restore_render_settings(project, state) then
            problems[#problems + 1] = "the render settings on the Deliver page"
        end
    end
    local function restore_timeline()
        call(ctx.resolve, "OpenPage", "edit")
        if not env.restore_marks(timeline, state.marks) then
            problems[#problems + 1] = "the In and Out points"
        end
        local stuck = set_tracks(ctx, timeline, state.tracks)
        if #stuck > 0 then
            problems[#problems + 1] = "audio track " .. table.concat(stuck, ", ")
        end
        restore_playhead(timeline, state.timecode)
    end
    if timeline then env.on_timeline(project, timeline, restore_timeline) end
    return_to_page(ctx, state.page)
    -- Deliver has just moved it back to its own.
    if timeline and call(call(project, "GetCurrentTimeline"), "GetUniqueId") == call(timeline, "GetUniqueId") then
        restore_playhead(timeline, state.timecode)
    end
    -- A name that belongs to no preset lasts until the Deliver page closes.
    if state.fileName and not state.chosen then
        if state.page ~= "deliver" then return problems, state.fileName end
        call(project, "SetRenderSettings", { CustomName = state.fileName })
    end
    return problems
end

-- ---------------------------------------------------------------------------
-- State file, for a script or Resolve that stops half way
-- ---------------------------------------------------------------------------

local function state_path(ctx)
    return ctx.join(ctx.mailbox, STATE_FILE)
end

-- The states that wait, one per project. An export in another project must not
-- throw away what is still to be put back in the first one.
local function read_state_file(ctx)
    if not files.exists(state_path(ctx)) then return {} end
    local saved = ctx.json.decode(files.read(state_path(ctx)) or "", 1, nil)
    local projects = type(saved) == "table" and saved.projects
    return type(projects) == "table" and projects or {}
end

-- `state` is nil when nothing is left to put back. The sandbox may not let us delete
-- the file, and then it stays with an empty object.
local function write_state_file(ctx, project_id, state)
    local path, projects = state_path(ctx), read_state_file(ctx)
    projects[tostring(project_id)] = state
    if next(projects) == nil then
        if files.exists(path) and not files.remove(path) then files.write(path, "{}\n") end
        return
    end
    local ok, err = files.write(path, ctx.json.encode({ projects = projects }) .. "\n")
    if not ok then
        print("[SubtitulosDaVinci] Could not save the export state: " .. tostring(err))
    end
end

local function print_problems(problems, file_name)
    for _, problem in ipairs(problems) do
        print("[SubtitulosDaVinci] Could not restore " .. problem)
    end
    if file_name then
        print("[SubtitulosDaVinci] Could not restore the file name on the Deliver page: " .. file_name)
    end
end

-- Finish the restore an earlier run of this script could not do. Only for the
-- project that is open, and only when the audio tracks are still the same ones.
function M.recover(ctx)
    if running then return end
    local project = ctx.project()
    local project_id = call(project, "GetUniqueId")
    local state = read_state_file(ctx)[tostring(project_id)]
    if type(state) ~= "table" or type(state.tracks) ~= "table" then return end
    if call(project, "IsRenderingInProgress") then return end
    local timeline = env.timeline_by_id(project, state.timelineId)
    if timeline and (call(timeline, "GetTrackCount", "audio") or 0) ~= #state.tracks then
        timeline = nil
    end
    if type(state.marks) ~= "table" or not state.marks.video or not state.marks.audio then
        state.marks = nil
    end
    -- The user has moved on since, so only what the export changed comes back.
    state.page, state.timecode = call(ctx.resolve, "GetCurrentPage"), nil
    print("[SubtitulosDaVinci] Restoring the tracks and render settings of an interrupted export")
    print_problems(restore_state(ctx, project, timeline, state))
    write_state_file(ctx, project_id, nil)
end

-- ---------------------------------------------------------------------------
-- What to render
-- ---------------------------------------------------------------------------

-- First frame and the frame after the last one, absolute, plus whether the
-- requested In/Out range existed.
local function requested_range(timeline, which)
    local first, stop = timeline:GetStartFrame(), timeline:GetEndFrame()
    if which ~= "inout" then return first, stop, true end
    local marks = read_marks(timeline)
    -- Marks count from the start of the timeline, clips and renders don't. The
    -- Out frame belongs to the range.
    local mark_in = marks and (marks.audio["in"] or marks.video["in"])
    local mark_out = marks and (marks.audio.out or marks.video.out)
    return mark_in and first + mark_in or first,
        mark_out and first + mark_out + 1 or stop,
        mark_in ~= nil or mark_out ~= nil
end

-- Leave out the silence before the first and after the last clip of the chosen
-- tracks. nil when they have no clips in the range.
local function trim_to_clips(timeline, selected, first, stop)
    local from, to
    for i in pairs(selected) do
        for _, clip in ipairs(call(timeline, "GetItemListInTrack", "audio", i) or {}) do
            local clip_start, clip_end = clip:GetStart(), clip:GetEnd()
            if clip_start and clip_end and clip_end > first and clip_start < stop then
                from = math.min(from or math.huge, math.max(clip_start, first))
                to = math.max(to or 0, math.min(clip_end, stop))
            end
        end
    end
    if not from or to <= from then return nil end
    return math.floor(from), math.ceil(to)
end

-- ---------------------------------------------------------------------------
-- Render queue
-- ---------------------------------------------------------------------------

local function job_percentage(project, id)
    local status = call(project, "GetRenderJobStatus", id)
    return type(status) == "table" and tonumber(status.CompletionPercentage) or nil
end

-- A job of ours that was queued but never ran keeps IsRenderingInProgress() true
-- and blocks every later export. While something renders, only a job whose
-- percentage stands still goes: another export may really be running.
local function remove_stale_jobs(project, rendering)
    for _, entry in ipairs(call(project, "GetRenderJobList") or {}) do
        local name = tostring(entry.OutputFilename or entry.CustomName or "")
        local id = entry.JobId or entry.Id
        if id and name:sub(1, #M.FILE_PREFIX) == M.FILE_PREFIX then
            local stale = true
            if rendering then
                local before = job_percentage(project, id)
                bmd.wait(0.3)
                stale = before ~= nil and before == job_percentage(project, id)
            end
            if stale then
                print("[SubtitulosDaVinci] Removing stale render job " .. name)
                call(project, "DeleteRenderJob", id)
            end
        end
    end
end

-- Presets a crashed export left behind.
local function remove_stale_presets(project)
    for _, name in pairs(call(project, "GetRenderPresetList") or {}) do
        if type(name) == "string" and is_backup(name) then call(project, "DeleteRenderPreset", name) end
    end
end

-- Queue the export with the preset that is loaded. Returns the job's id and its
-- entry in the queue; or nil, the reason, and whether another preset could help.
local function queue_wav(job, settings, name)
    local project = job.project
    -- 1 is "Single clip"; "Individual clips" would write one file per clip.
    call(project, "SetCurrentRenderMode", 1)
    if not call(project, "SetRenderSettings", settings) then
        return nil, "SetRenderSettings returned false for the folder " .. settings.TargetDir, false
    end
    if not call(project, "SetRenderSettings", { CustomName = name }) then
        return nil, "SetRenderSettings returned false for the name " .. name, false
    end
    -- Not every version knows these two; the engine reads any sample rate.
    call(project, "SetRenderSettings", { AudioSampleRate = SAMPLE_RATE })
    local seconds = timecode.to_seconds(job.stop - job.first, job.rate)
    call(project, "SetRenderSettings", { AudioBitDepth = seconds > MAX_24_BIT_SECONDS and 16 or 24 })

    local id = call(project, "AddRenderJob")
    if type(id) ~= "string" or id == "" then
        return nil, "AddRenderJob gave no job. Resolve may not be able to write to " .. settings.TargetDir, false
    end
    local entry = find_job(project, id)
    if tostring(entry.OutputFilename):lower():match("%.wav$") then return id, entry end
    call(project, "DeleteRenderJob", id)
    return nil, "it would write " .. tostring(entry.OutputFilename) .. " instead of a WAV file", true
end

-- "Audio Only" ships with Resolve, and its English name also works in other
-- languages. If it was removed or changed, any preset that writes WAV will do.
local function queue_audio(job, settings, name)
    local presets = { AUDIO_PRESET }
    for _, preset in ipairs(preset_names(job.project)) do
        if preset ~= AUDIO_PRESET then presets[#presets + 1] = preset end
    end
    for _, preset in ipairs(presets) do
        if call(job.project, "LoadRenderPreset", preset) then
            local id, found, other_preset = queue_wav(job, settings, name)
            if id then return id, found end
            if preset == AUDIO_PRESET and not other_preset then
                fail("render_failed", "Resolve did not accept the audio export", found)
            end
        end
    end
    fail("render_failed", "Resolve has no render preset for WAV audio",
        "The '" .. AUDIO_PRESET .. "' preset is missing. On the Deliver page save a preset that exports "
        .. "Wave audio without video, and try again.")
end

local function stop_render(project)
    call(project, "StopRendering")
    for _ = 1, 50 do
        if not call(project, "IsRenderingInProgress") then break end
        bmd.wait(0.1)
    end
end

-- Where the render goes: the folder as the app wrote it, unless Resolve chose another
-- one. On Windows its answer may have the letters outside ASCII in the system's own code.
local function render_folder(asked, answered)
    local function plain(path) return (path:gsub("[^A-Za-z0-9]", "")) end
    if type(answered) == "string" and plain(answered) ~= plain(asked) then return answered end
    return asked
end

local function start_render(ctx, job, request, name)
    local project, timeline, rate = job.project, job.timeline, job.rate
    local id, entry = queue_audio(job, {
        TargetDir = request.outputDir,
        ExportVideo = false,
        ExportAudio = true,
        MarkIn = job.first,
        MarkOut = job.stop - 1,
    }, name)
    job.id, job.started = id, os.time()

    -- What Resolve will really render decides the offset, not what was asked.
    local first = tonumber(entry.MarkIn) or job.first
    local last = tonumber(entry.MarkOut) or (job.stop - 1)
    job.audio = {
        path = ctx.join(render_folder(request.outputDir, entry.TargetDir), entry.OutputFilename or (name .. ".wav")),
        markIn = first,
        markOut = last,
        offset = timecode.to_seconds(first - timeline:GetStartFrame(), rate),
        duration = timecode.to_seconds(last + 1 - first, rate),
        frameRate = { num = rate.num, den = rate.den, dropFrame = rate.drop },
        tracks = job.selected,
        wholeTimeline = job.whole,
    }

    -- Resolve can refuse while the Deliver page is still settling.
    for attempt = 1, 3 do
        if project:StartRendering(id) then return end
        if attempt < 3 then bmd.wait(0.5) end
    end
    fail("render_failed", "Resolve did not start the audio export", "StartRendering returned false")
end

-- ---------------------------------------------------------------------------
-- Life of an export
-- ---------------------------------------------------------------------------

-- Take the job off the queue and give the user their timeline back. The result says
-- whether everything is as it was.
local function close(ctx, job, result)
    if job.id then call(job.project, "DeleteRenderJob", job.id) end
    local problems, file_name = restore_state(ctx, job.project, job.timeline, job.state)
    print_problems(problems, file_name)
    write_state_file(ctx, job.state.projectId, nil)
    running = nil
    result.restored = #problems == 0 and not file_name
    if #problems > 0 then result.notRestored = problems end
    result.lostFileName = file_name
    return result
end

--[[
    Start an export. Returns at once; ask with M.progress.

    request: { outputDir, inputTracks = { "1", ... }, exportRange = "entire" | "inout",
               defaultRenderDir = where the user keeps videos,
               timelineId = the timeline the tracks were chosen on }
]]
function M.start(ctx, request)
    if running then
        return failure({ code = "render_busy", message = "Another export is already in progress" })
    end
    M.recover(ctx)
    last_result = nil

    local project = ctx.project()
    local timeline = call(project, "GetCurrentTimeline")
    if not timeline then
        return failure({ code = "no_timeline", message = "No timeline is open in Resolve" })
    end
    if request.timelineId and request.timelineId ~= call(timeline, "GetUniqueId") then
        return failure({ code = "timeline_changed", message = "Another timeline is open in Resolve now",
            detail = tostring(call(timeline, "GetName")) })
    end

    local job = { project = project, timeline = timeline }
    local prepared, err = pcall(function()
        if type(request.outputDir) ~= "string" or request.outputDir == "" then
            fail("render_failed", "The app did not say where to save the audio")
        end
        job.rate = timecode.rate_of(timeline)
            or fail("render_failed", "Could not read the timeline's frame rate")

        local count = timeline:GetTrackCount("audio") or 0
        local selected = {}
        for _, value in ipairs(type(request.inputTracks) == "table" and request.inputTracks or {}) do
            local n = tonumber(value)
            if n and n == math.floor(n) and n >= 1 and n <= count then selected[n] = true end
        end
        if next(selected) == nil then
            fail("no_audio_track", "None of the selected audio tracks is on this timeline")
        end
        job.selected = {}
        for n in pairs(selected) do table.insert(job.selected, n) end
        table.sort(job.selected)

        local first, stop, marked = requested_range(timeline, request.exportRange)
        job.whole = request.exportRange ~= "inout" or not marked
        job.first, job.stop = trim_to_clips(timeline, selected, first, stop)
        if not job.first then
            fail("no_audio_track", "The selected audio tracks have no clips in this range",
                "tracks " .. table.concat(job.selected, ", "))
        end

        if project:IsRenderingInProgress() then
            remove_stale_jobs(project, true)
            bmd.wait(0.2)
            if project:IsRenderingInProgress() then
                fail("render_busy", "Resolve is already rendering",
                    "Wait for it to finish or stop it on the Deliver page, then try again.")
            end
        end
        job.state = save_state(ctx, project, timeline)
        if not job.state.tracks then
            fail("track_toggle_failed", "This version of Resolve doesn't report which audio tracks are on",
                "GetIsTrackEnabled is not available")
        end
        remove_stale_jobs(project, false)
        remove_stale_presets(project)
    end)
    if not prepared then
        if job.state then return_to_page(ctx, job.state.page) end
        return failure(err)
    end

    -- From here on things change, so every way out goes through close().
    running = job
    write_state_file(ctx, job.state.projectId, job.state)
    local ok, start_err = pcall(function()
        job.state.defaultDir = type(request.defaultRenderDir) == "string" and request.defaultRenderDir ~= ""
            and request.defaultRenderDir or nil
        local function save_delivery()
            call(ctx.resolve, "OpenPage", "deliver")
            local file_name = save_render_settings(ctx, project, job.state)
            write_state_file(ctx, job.state.projectId, job.state)
            if file_name and not job.state.chosen and has_own_file_name(project, timeline, request.outputDir) then
                job.state.fileName = file_name
                write_state_file(ctx, job.state.projectId, job.state)
            end
        end
        -- A file name written on Deliver is gone once that page closes, as the tracks need.
        local on_deliver = job.state.page == "deliver"
        if on_deliver then save_delivery() end

        local wanted = {}
        for i = 1, #job.state.tracks do wanted[i] = false end
        for _, n in ipairs(job.selected) do wanted[n] = true end
        local stuck = set_tracks(ctx, timeline, wanted)
        if #stuck > 0 then
            fail("track_toggle_failed", "Resolve did not turn the audio tracks on or off",
                "audio track " .. table.concat(stuck, ", ") .. " did not change")
        end
        if not on_deliver then save_delivery() end
        call(ctx.resolve, "OpenPage", "deliver")
        local name = M.FILE_PREFIX .. os.date("!%Y%m%d-%H%M%S") .. "-" .. tostring(ctx.request_id or math.random(100000, 999999))
        start_render(ctx, job, request, name)
        if ctx.cancelled() then
            stop_render(project)
            fail("render_cancelled", "Export cancelled", "the app stopped waiting for it")
        end
    end)
    if not ok then
        local result = close(ctx, job, failure(start_err))
        -- The render may have written something before it was stopped.
        result.path = job.audio and job.audio.path
        print("[SubtitulosDaVinci] Audio export did not start: " .. result.message .. " " .. result.detail)
        return result
    end

    print("[SubtitulosDaVinci] Exporting audio to " .. job.audio.path)
    return {
        started = true,
        message = "Export started",
        pid = job.id,
        audioInfo = job.audio,
    }
end

local function stalled(job, detail)
    return failure({
        code = "render_stalled",
        message = "Resolve did not go on with the audio export",
        detail = detail .. ". It may have no access to the folder of " .. job.audio.path,
    })
end

-- Look at the render once. nil while it runs, else how it ended.
local function outcome(job)
    if job.project:IsRenderingInProgress() then
        local percentage, now = job_percentage(job.project, job.id) or 0, os.time()
        if percentage > (job.progress or 0) then job.progress, job.moved = percentage, now end
        -- One percent of a very long timeline takes its time, too.
        local patience = math.max(STALL_SECONDS, 0.02 * job.audio.duration)
        if now - (job.moved or job.started) <= patience then return nil end
        stop_render(job.project)
        return stalled(job, string.format("the render stood at %d%% for %d seconds", percentage, patience))
    end
    -- No longer rendering doesn't mean it worked: a full disk or a refused folder
    -- ends the job too.
    local status = call(job.project, "GetRenderJobStatus", job.id)
    status = type(status) == "table" and status or {}
    local percentage = tonumber(status.CompletionPercentage)
    local detail = tostring(status.Error or "")

    if detail == "" and (percentage or 0) == 0 then
        -- It may not have begun yet. Queued but never picked up gets one more try
        -- before calling it a failure.
        if os.time() - job.started < 3 then return nil end
        if not job.restarted then
            job.restarted, job.started = true, os.time()
            if call(job.project, "StartRendering", job.id) then return nil end
        end
        return stalled(job, "the render never began (" .. tostring(status.JobStatus) .. ")")
    end
    if detail == "" and percentage and percentage < 100 then
        detail = string.format("the render stopped at %d%% (%s)", percentage, tostring(status.JobStatus))
    elseif detail == "" and not files.exists(job.audio.path) then
        detail = "Resolve reported no error, but there is no file at " .. job.audio.path
    end
    if detail ~= "" then
        return failure({ code = "render_failed", message = "Audio export failed in Resolve", detail = detail })
    end
    return {
        active = false,
        progress = 100,
        completed = true,
        message = "Export completed",
        audioInfo = job.audio,
    }
end

-- Called often by the server loop, so the timeline is given back as soon as the
-- render ends, even if the app went away meanwhile.
function M.tick(ctx)
    local job = running
    if not job then return end
    local ok, result = pcall(outcome, job)
    if not ok then
        -- One failed look isn't the end of a render; ten in a row are.
        job.errors = (job.errors or 0) + 1
        if job.errors < 10 then return end
        result = failure(result)
    end
    if ok then job.errors = 0 end
    if result then
        if result.error then result.progress = job.progress or 0 end
        last_result = close(ctx, job, result)
        last_result.path = job.audio.path
    end
end

function M.progress(ctx)
    M.tick(ctx)
    if running then
        return {
            active = true,
            progress = math.floor(running.progress or 0),
            message = "Export in progress...",
            pid = running.id,
        }
    end
    -- The app only asks about an export it started, so this script is not the one that
    -- was asked for it: somebody started it again meanwhile.
    return last_result or failure({
        code = "export_interrupted",
        message = "The audio export was interrupted",
        detail = "the SubtitulosDaVinci script was started again in Resolve",
    })
end

-- Stop the render and restore. `path` is the partial file, for the app to
-- delete.
function M.cancel(ctx)
    local job = running
    if not job then
        return { success = false, message = "No export in progress to cancel" }
    end
    stop_render(job.project)
    last_result = close(ctx, job, {
        success = true,
        active = false,
        cancelled = true,
        code = "render_cancelled",
        progress = job.progress or 0,
        message = "Export cancelled",
        path = job.audio.path,
    })
    return last_result
end

function M.is_running()
    return running ~= nil
end

return M
