---These are global variables given to us by the Resolve embedded LuaJIT environment
---I disable the undefined global warnings for them to stop my editor from complaining
---@diagnostic disable: undefined-global, deprecated
--
-- Resolve 21.1 sandboxes the Lua state that runs Workspace > Scripts scripts:
-- io, ffi, package, require, os.execute and bmd.readdir are all nil here, and
-- 21.1.2 also removed loadfile, fu:SavePrefs and fu:LoadPrefs. Modules are
-- loaded via SDV_require (see bootstrap.lua) and the bridge to the desktop
-- app is a file mailbox (see mailbox.lua).
--
-- This file finds caption templates, restyles and previews captions, edits
-- presets and runs the server loop. Exporting audio lives in audio_export.lua
-- and adding captions in caption_insert.lua.

-- Shared access to the Resolve / Fusion scripting environment (see resolve_env.lua).
local resolve_env = SDV_require("resolve_env")

-- resolve is provided implicitly by the Resolve environment - no need to call Resolve() unless running in terminal
local resolve = resolve_env.get_resolve()
local fusion = resolve_env.get_fusion()

local DEV_MODE = false

-- App version reported by the GetVersion endpoint; used to detect stale servers.
local VERSION = SDV_require("version")

local function join_path(dir, filename)
    local sep = SDV_SEP or "/"
    -- Remove trailing separator from dir, if any
    if dir:sub(-1) == sep then
        return dir .. filename
    else
        return dir .. sep .. filename
    end
end

local json = SDV_require("dkjson")
local timecode = SDV_require("timecode")
local mailbox = SDV_require("mailbox")
local font_fallback = SDV_require("font_fallback")
local caption_fit = SDV_require("caption_fit")
local speaker_list = SDV_require("speakers")
local audio_export = SDV_require("audio_export")
local caption_insert = SDV_require("caption_insert")

local call_api, is_api_object = resolve_env.call, resolve_env.is_object

-- OS SPECIFIC CONFIGURATION
local resources_path
local main_app
-- The open mailbox and the id of the request being handled (see StartServer).
local box
local current_request_id

-- Load Resolve objects. The menu is there a moment before the project is.
local projectManager, project, mediaPool
for _ = 1, 40 do
    projectManager = call_api(resolve, "GetProjectManager")
    project = call_api(projectManager, "GetCurrentProject")
    mediaPool = call_api(project, "GetMediaPool")
    if mediaPool then break end
    bmd.wait(0.25)
end
if not mediaPool then
    error("Open a project in DaVinci Resolve, then run SubtitulosDaVinci from Workspace > Scripts again.")
end

local CAPTION_TEMPLATE_VERSION = SDV_require("caption_template_version")
local caption_style = SDV_require("caption_style")
local ANIMATED_CAPTION_DISPLAY_NAME = caption_style.DISPLAY_NAME
local ANIMATED_CAPTION = caption_style.versioned_name(CAPTION_TEMPLATE_VERSION)
local AUTOSUBS_BIN = caption_style.BIN_NAME
local MEDIA_POOL_UNAVAILABLE = "Resolve media pool is not available"
local defaultTemplateImportAttempted = false
local lastProjectId = project:GetUniqueId()
-- Result of the last full media pool template scan (see get_templates):
-- valid only while the pool fingerprint below still matches.
local templatesCache = { fingerprint = nil, list = nil }

-- Refresh the cached project / mediaPool references and detect project
-- switches. When the user opens a different Resolve project the old
-- mediaPool no longer contains the AutoSubs Caption template, so we
-- must reset the one-shot import guard so get_templates() will try
-- the import again. The template list cache is per project too.
local function refresh_project()
    local current = call_api(projectManager, "GetCurrentProject")
    if not current then
        error({ code = "no_project", error = "No project is open in DaVinci Resolve" }, 0)
    end
    project = current
    mediaPool = project:GetMediaPool()
    local currentId = project:GetUniqueId()
    if currentId ~= lastProjectId then
        defaultTemplateImportAttempted = false
        templatesCache.fingerprint = nil
        templatesCache.list = nil
        lastProjectId = currentId
    end
end


-- Assigned further down.
local find_template
local autosubs_bin
local take_up_preset_edit

-- What GetTimelineInfo said right before the running export changed things.
local info_before_export

-- Global state for an active caption-preset edit session.
-- Populated by OpenPresetEdit, consumed/cleared by SavePresetEdit or
-- CancelPresetEdit. Holds just enough Resolve handles to read the tool's input
-- values and tear the temporary clip down again.
local presetEditSession = nil
-- Name given to the temporary track, so teardown can find it again by identity.
local PRESET_EDIT_TRACK_NAME = "SubtitulosDaVinci Preview"

-- A failure as the app expects it: a short reason, Resolve's own error, and a
-- code the frontend maps to a translated message.
local function make_error(short, detail, code)
    return { error = short, detail = tostring(detail or ""), code = code }
end

-- Whether the app gave up on the request that is running.
local function is_cancelled()
    return current_request_id ~= nil and box:cancelled(current_request_id)
end

-- Tell the app that the request goes on.
local function report_progress(stage, done, total)
    if current_request_id then box:progress(current_request_id, stage, done, total) end
end

-- What the export and insertion modules need from this file.
local function context()
    return {
        resolve = resolve,
        json = json,
        mailbox = SDV_MAILBOX,
        join = join_path,
        request_id = current_request_id,
        project = function() return project end,
        media_pool = function() return mediaPool end,
        find_template = find_template,
        autosubs_bin = autosubs_bin,
        progress = report_progress,
        cancelled = is_cancelled,
        guard = function(timeline)
            if is_cancelled() then
                error(make_error("Adding the captions was cancelled", nil, "insert_cancelled"), 0)
            end
            local open = call_api(projectManager:GetCurrentProject(), "GetCurrentTimeline")
            if call_api(open, "GetUniqueId") ~= call_api(timeline, "GetUniqueId") then
                error(make_error("Another timeline was opened while the captions were being added", nil,
                    "timeline_changed"), 0)
            end
        end,
    }
end

-- While audio is being exported some tracks are off and the Deliver page belongs
-- to the render, so nothing else may touch the timeline.
local function while_exporting(short)
    if audio_export.is_running() then
        return make_error(short, "An audio export is still running", "render_busy")
    end
end

-- The pages whose viewer and playhead are the timeline's. On Fusion and Media the
-- playhead can't be read, and Deliver has one of its own and ignores changes to tracks.
local TIMELINE_PAGES = { edit = true, cut = true, color = true }

-- Go to the edit page unless the timeline is in view. Returns the page it was on.
local function show_timeline()
    local page = call_api(resolve, "GetCurrentPage")
    if not TIMELINE_PAGES[page] then call_api(resolve, "OpenPage", "edit") end
    return page
end

-- Do some work with the timeline in view, then put the page back. Placing a clip opens
-- the edit page by itself on Cut and Color.
local function with_timeline_shown(work)
    local page = show_timeline()
    local ok, result = pcall(work)
    if page and call_api(resolve, "GetCurrentPage") ~= page then call_api(resolve, "OpenPage", page) end
    if not ok then error(result, 0) end
    return result
end

-- input of time in seconds
function JumpToTime(seconds)
    local timeline = project:GetCurrentTimeline()
    local rate = timecode.rate_of(timeline)
    local frame = timeline:GetStartFrame() + timecode.to_frames(seconds, rate) + 1
    timeline:SetCurrentTimecode(timecode.to_timecode(frame, rate))
end

-- List of title strings to search for
local titleStrings = {
    "Título – Fusion", -- Spanish
    "Título Fusion", -- Portuguese
    "Generator", -- English (older versions)
    "Fusion Title", -- English
    "Titre Fusion", -- French
    "Титры на стр. Fusion", -- Russian
    "Fusion Titel", -- German
    "Titolo Fusion", -- Italian
    "Fusionタイトル", -- Japanese
    "Fusion标题", -- Chinese
    "퓨전 타이틀", -- Korean (some Resolve versions)
    "Fusion 타이틀", -- Korean (Resolve 21)
    "Tiêu đề Fusion", -- Vietnamese
    "Fusion Titles" -- Thai
}

-- Helper function to check if a string is in the titleStrings list
-- Build quick lookup set for titleStrings for O(1) membership checks
local titleSet = {}
for _, t in ipairs(titleStrings) do
    titleSet[t] = true
end

local function is_matching_title(title)
    return titleSet[title] == true
end

-- Resolve can return nil instead of an empty list from GetSubFolderList /
-- GetClipList (e.g. while a project is still loading), which crashes ipairs().
local function safe_list(list)
    if type(list) == "table" then
        return list
    end
    return {}
end

-- GetClipProperty(key) can fail on clips that Resolve has not fully resolved
-- yet. Always query a single key: the no-argument form builds a full property
-- dict per clip, which is what made media pool scans expensive.
local function clip_property(clip, key)
    return call_api(clip, "GetClipProperty", key)
end

local function walk_media_pool(folder, onClip)
    if not is_api_object(folder) then
        return
    end

    -- Recurse into subfolders first
    for _, subfolder in ipairs(safe_list(call_api(folder, "GetSubFolderList"))) do
        local stop = walk_media_pool(subfolder, onClip)
        if stop then return true end
    end

    -- Visit all clips in this folder
    for _, clip in ipairs(safe_list(call_api(folder, "GetClipList"))) do
        local stop = onClip(clip, folder)
        if stop then return true end
    end
end

local function resolve_template_name(templateName)
    if templateName == ANIMATED_CAPTION_DISPLAY_NAME then
        return ANIMATED_CAPTION
    end
    return templateName
end

local function get_root_subfolder(rootFolder, folderName)
    for _, subfolder in ipairs(safe_list(call_api(rootFolder, "GetSubFolderList"))) do
        if call_api(subfolder, "GetName") == folderName then
            return subfolder
        end
    end
    return nil
end

-- Find a template by its clip name, plus the bin it is in. The bundled animated
-- caption is versioned ("AutoSubs Caption <date>"): the version this build ships
-- wins and any other one is a stand-in. The AutoSubs bin is looked at first,
-- since every clip costs a call and pools can hold thousands.
local function find_template_item(folder, templateName)
    templateName = resolve_template_name(templateName)
    local wantsAnimated = caption_style.is_autosubs_template(templateName)
    local template, bin, older, olderBin
    local function visit(clip, clipFolder)
        local clipName = clip_property(clip, "Clip Name")
        if clipName == templateName then
            template, bin = clip, clipFolder
            return true
        end
        if wantsAnimated and not older and caption_style.is_autosubs_template(clipName) then
            older, olderBin = clip, clipFolder
        end
    end

    local ownBin = get_root_subfolder(folder, AUTOSUBS_BIN)
    for _, clip in ipairs(safe_list(call_api(ownBin, "GetClipList"))) do
        if visit(clip, ownBin) then return template, bin end
    end
    walk_media_pool(folder, visit)
    return template or older, bin or olderBin
end

-- Move what an imported bin holds into the AutoSubs bin the project already had.
-- A template the user keeps there under the same name stays as it is.
local function merge_template_bin(sourceBin, targetBin)
    local taken = {}
    for _, clip in ipairs(safe_list(call_api(targetBin, "GetClipList"))) do
        taken[tostring(clip_property(clip, "Clip Name"))] = true
    end
    local move, spare = {}, {}
    for _, clip in ipairs(safe_list(call_api(sourceBin, "GetClipList"))) do
        table.insert(taken[tostring(clip_property(clip, "Clip Name"))] and spare or move, clip)
    end
    if #move > 0 and not call_api(mediaPool, "MoveClips", move, targetBin) then
        print("[SubtitulosDaVinci] Could not move the caption templates into the AutoSubs bin")
        return
    end
    if #spare > 0 then call_api(mediaPool, "DeleteClips", spare) end
    if #safe_list(call_api(sourceBin, "GetClipList")) == 0 then
        call_api(mediaPool, "DeleteFolders", { sourceBin })
    end
end

-- The animated caption template of this version, imported when the project doesn't
-- have it. An older version is returned when the import fails. Older ones stay in the
-- bin: the user may have changed one, and nothing tells it from the original.
local function ensure_default_template(rootFolder)
    local function is_current(clip)
        return clip ~= nil and clip_property(clip, "Clip Name") == ANIMATED_CAPTION
    end
    local template = find_template_item(rootFolder, ANIMATED_CAPTION)
    if is_current(template) or defaultTemplateImportAttempted then
        return template
    end
    defaultTemplateImportAttempted = true

    print("[SubtitulosDaVinci] Importing the caption templates")
    local targetBin = get_root_subfolder(rootFolder, AUTOSUBS_BIN)
    local previousFolder = call_api(mediaPool, "GetCurrentFolder")
    call_api(mediaPool, "SetCurrentFolder", rootFolder)
    call_api(mediaPool, "ImportFolderFromFile", join_path(resources_path, "caption-bin.drb"))
    if previousFolder then call_api(mediaPool, "SetCurrentFolder", previousFolder) end

    local imported, sourceBin = find_template_item(rootFolder, ANIMATED_CAPTION)
    if not is_current(imported) then
        print("[SubtitulosDaVinci] Resolve did not import '" .. ANIMATED_CAPTION .. "'")
        return template
    end
    if targetBin and call_api(sourceBin, "GetUniqueId") ~= call_api(targetBin, "GetUniqueId") then
        merge_template_bin(sourceBin, targetBin)
    end
    return imported
end

-- The bin the app keeps its templates and subtitle files in.
autosubs_bin = function()
    local rootFolder = call_api(mediaPool, "GetRootFolder")
    return get_root_subfolder(rootFolder, AUTOSUBS_BIN)
        or call_api(mediaPool, "AddSubFolder", rootFolder, AUTOSUBS_BIN)
end

-- Cheap structural fingerprint of the media pool: one API call per folder
-- (subfolder list + clip list) rather than one per clip. Used to skip the
-- expensive template scan when nothing moved. It can't see same-count
-- edits (a renamed or swapped title), which is why callers may force a
-- rescan.
local function media_pool_fingerprint(rootFolder)
    local parts = {}
    local function visit(folder)
        for _, subfolder in ipairs(safe_list(call_api(folder, "GetSubFolderList"))) do
            visit(subfolder)
        end
        parts[#parts + 1] = tostring(call_api(folder, "GetName"))
            .. "#" .. tostring(#safe_list(call_api(folder, "GetClipList")))
    end
    if is_api_object(rootFolder) then
        visit(rootFolder)
    end
    return table.concat(parts, "|")
end

-- Get a list of all Text+ templates in the media pool. The scan costs one
-- marshaled Resolve API call per media pool clip, which stalls the mailbox
-- loop for a long time on large pools (the app's template dropdown used to
-- time out waiting for it), so the result is cached per project and only
-- re-scanned when the fingerprint above changes or `force` is set.
local function get_templates(force)
    local rootFolder = call_api(mediaPool, "GetRootFolder")
    if not force and templatesCache.list ~= nil
        and media_pool_fingerprint(rootFolder) == templatesCache.fingerprint then
        return templatesCache.list
    end

    local t = {}
    local seen = {}
    local hasAnimated = ensure_default_template(rootFolder) ~= nil

    walk_media_pool(rootFolder, function(clip)
        -- Filter on Type first: a single-key lookup per clip instead of a
        -- full GetClipProperty() dict for every clip in the pool.
        if not is_matching_title(clip_property(clip, "Type")) then
            return
        end
        local clipName = clip_property(clip, "Clip Name")
        if clipName == nil then
            return
        end
        -- Any versioned "AutoSubs Caption <version>" clip (and legacy
        -- unversioned copies) collapse into a single user-facing entry.
        if caption_style.is_autosubs_template(clipName) then
            hasAnimated = true
        elseif not seen[clipName] then
            seen[clipName] = true
            table.insert(t, { label = clipName, value = clipName })
        end
    end)

    if hasAnimated then
        table.insert(t, 1, { label = ANIMATED_CAPTION_DISPLAY_NAME, value = ANIMATED_CAPTION_DISPLAY_NAME })
    end

    -- Fingerprint after the scan: ensure_default_template may have imported,
    -- moved or deleted clips, so the stored value reflects the final state.
    templatesCache.fingerprint = media_pool_fingerprint(rootFolder)
    templatesCache.list = t
    return t
end

-- The template to make captions from: { item, fps, name } or { error }. `name`
-- is the clip that was really found, since a missing template falls back to the
-- bundled animated one.
find_template = function(templateName)
    local rootFolder = call_api(mediaPool, "GetRootFolder")
    if not rootFolder then return { error = MEDIA_POOL_UNAVAILABLE } end
    local wanted = resolve_template_name(templateName)
    if type(wanted) ~= "string" or wanted == "" then wanted = ANIMATED_CAPTION end

    -- Also replaces a bundled template of an older version.
    local bundled
    if caption_style.is_autosubs_template(wanted) then bundled = ensure_default_template(rootFolder) end
    local item = bundled or find_template_item(rootFolder, wanted)
    if not item then
        bundled = ensure_default_template(rootFolder)
        item = find_template_item(rootFolder, wanted)
            or find_template_item(rootFolder, "Default Template")
            or bundled
    end
    if not item then
        return { error = "Could not find the template '" .. wanted .. "' or '" .. ANIMATED_CAPTION
            .. "' in the media pool" }
    end
    return { item = item, fps = clip_property(item, "FPS"), name = clip_property(item, "Clip Name") or wanted }
end

-- Tracks of one kind, as the app lists them.
local function list_tracks(timeline, kind)
    local tracks = {}
    for i = 1, call_api(timeline, "GetTrackCount", kind) or 0 do
        tracks[i] = {
            value = tostring(i),
            label = call_api(timeline, "GetTrackName", kind, i) or tostring(i),
            enabled = call_api(timeline, "GetIsTrackEnabled", kind, i),
        }
    end
    return tracks
end

-- The In and Out points as absolute frames, Out included. nil when not set.
local function absolute_marks(timeline, start_frame)
    local marks = call_api(timeline, "GetMarkInOut")
    if type(marks) ~= "table" then return nil, nil end
    local audio, video = marks.audio or {}, marks.video or {}
    local mark_in, mark_out = audio["in"] or video["in"], audio.out or video.out
    return mark_in and start_frame + mark_in, mark_out and start_frame + mark_out
end

function GetTimelineInfo()
    refresh_project()
    -- An export moves the marks and turns tracks off until it ends. The app must
    -- not take that for the user's choice.
    if audio_export.is_running() and info_before_export then return info_before_export end
    audio_export.recover(context())

    local info = {
        timelineId = "",
        name = "No timeline selected",
        projectName = call_api(project, "GetName") or "",
        -- Two projects can share a name, so anything caching per project needs
        -- the id. Older Resolve builds have none.
        projectId = call_api(project, "GetUniqueId") or "",
        resolveVersion = call_api(resolve, "GetVersionString"),
        isStudio = tostring(call_api(resolve, "GetProductName")):find("Studio", 1, true) ~= nil,
    }
    local timeline = call_api(project, "GetCurrentTimeline")
    local rate = timeline and timecode.rate_of(timeline)
    if not rate then
        info.code = "no_timeline"
        return info
    end

    local start_frame = timeline:GetStartFrame()
    info.name = timeline:GetName()
    info.timelineId = timeline:GetUniqueId()
    info.timelineStart = timecode.to_seconds(start_frame, rate)
    info.frameRate = { num = rate.num, den = rate.den, dropFrame = rate.drop }
    info.startFrame = start_frame
    info.endFrame = timeline:GetEndFrame()
    info.startTimecode = call_api(timeline, "GetStartTimecode") or timecode.to_timecode(start_frame, rate)
    info.markIn, info.markOut = absolute_marks(timeline, start_frame)
    info.inputTracks = list_tracks(timeline, "audio")
    info.subtitleTracks = call_api(timeline, "GetTrackCount", "subtitle") or 0
    info.outputTracks = list_tracks(timeline, "video")
    for _, track in ipairs(info.outputTracks) do
        if track.label == PRESET_EDIT_TRACK_NAME then take_up_preset_edit() end
    end
    info.isEditingStyle = presetEditSession ~= nil
    table.insert(info.outputTracks, 1, { value = "0", label = "Add to New Track" })
    return info
end

function GetTemplates(force)
    refresh_project()
    return get_templates(force)
end

function GetVersion()
    return { version = VERSION, captionTemplateVersion = CAPTION_TEMPLATE_VERSION }
end

-- Exporting audio: see audio_export.lua.
function ExportAudio(req)
    refresh_project()
    info_before_export = GetTimelineInfo()
    return audio_export.start(context(), req)
end

-- Adding captions: see caption_insert.lua.
function AddSubtitles(req)
    refresh_project()
    return while_exporting("Failed to add subtitles") or caption_insert.add(context(), req)
end

-- Restyling takes Resolve up to a second and a half per caption, so the app hears that
-- it goes on. When it stopped waiting it has reported a failure, and then it ends.
local function keep_restyling(stage, done, total)
    report_progress(stage, done, total)
    if is_cancelled() then
        error(make_error("Changing the caption style was stopped", nil, "restyle_cancelled"), 0)
    end
end

local function find_subtitle_clips(timeline, transcriptId, subtitles, targetSpeakerId)
    local matches = {}
    local stats = { scanned = 0, failed = 0, migrated = 0 }
    local expectedByFrame = {}
    local timelineStart = timeline:GetStartFrame()
    local rate = timecode.rate_of(timeline)

    -- Legacy animated captions do not have hidden tags. Index the current
    -- transcript by start frame so matching clips can be tagged on first use.
    if rate then
        for index, subtitle in ipairs(subtitles or {}) do
            if type(subtitle.start) == "number" then
                local frame = timelineStart + timecode.to_frames(subtitle.start, rate)
                expectedByFrame[frame] = { index = index, subtitle = subtitle }
            end
        end
    end

    local wantedTranscript = tostring(transcriptId)
    local wantedSpeaker = targetSpeakerId ~= nil and tostring(targetSpeakerId) or nil
    local trackCount = timeline:GetTrackCount("video")

    for trackIndex = 1, trackCount do
        local items = timeline:GetItemListInTrack("video", trackIndex) or {}
        for _, timelineItem in ipairs(items) do
            stats.scanned = stats.scanned + 1
            keep_restyling("find", stats.scanned)
            local ok, err = pcall(function()
                local compCount = timelineItem:GetFusionCompCount()
                if not compCount or compCount < 1 then return end

                local comp = timelineItem:GetFusionCompByIndex(1)
                if not comp then return end

                local autosubsTool = comp:FindTool("AutoSubs")
                local template = comp:FindTool("Template") or comp:FindToolByID("TextPlus")
                local styleTool = autosubsTool or template
                if not styleTool then return end

                local taggedTranscript = styleTool:GetData("AutoSubsTranscriptId")
                -- GetData gives no value at all for a title that isn't ours, and
                -- tonumber() takes that as an error.
                local segmentIndex = styleTool:GetData("AutoSubsSegmentIndex")
                segmentIndex = tonumber(segmentIndex)
                local speakerId = styleTool:GetData("AutoSubsSpeakerId")

                -- Migrate legacy AutoSubs Caption clips conservatively: require
                -- the named macro, matching start frame, and matching text.
                if (taggedTranscript == nil or taggedTranscript == "") and autosubsTool and template then
                    local itemFrame = math.floor(tonumber(timelineItem:GetStart()) + 0.5)
                    local expected = expectedByFrame[itemFrame]
                        or expectedByFrame[itemFrame - 1]
                        or expectedByFrame[itemFrame + 1]
                    if expected then
                        local currentText = template:GetInput("Text")
                        if tostring(currentText) == tostring(expected.subtitle.text) then
                            segmentIndex = expected.index
                            speakerId = expected.subtitle.speaker_id
                            caption_insert.tag(styleTool, transcriptId, segmentIndex, speakerId)
                            taggedTranscript = wantedTranscript
                            stats.migrated = stats.migrated + 1
                        end
                    end
                end

                if tostring(taggedTranscript) ~= wantedTranscript then return end
                if wantedSpeaker and tostring(speakerId) ~= wantedSpeaker then return end

                table.insert(matches, {
                    timelineItem = timelineItem,
                    comp = comp,
                    styleTool = styleTool,
                    template = template,
                    isAnimated = autosubsTool ~= nil,
                    segmentIndex = segmentIndex,
                    speakerId = speakerId,
                    trackIndex = trackIndex
                })
            end)
            if not ok then
                stats.failed = stats.failed + 1
                print("[SubtitulosDaVinci] Failed to inspect timeline clip for batch styling: " .. tostring(err))
            end
        end
    end

    stats.matched = #matches
    return matches, stats
end

-- AppendToTimeline does not report a blocked append: it returns truthy "dead"
-- item handles whose methods all return nothing (so they later surface as
-- GetFusionCompCount() == nil and look like a version-incompatible template).
-- Probing a cheap getter tells a placed clip from a dead handle.
local function is_live_item(item)
    return call_api(item, "GetStart") ~= nil
end

function BatchApplyStyle(req)
    local targetSpeakerId, presetSettings = req.targetSpeakerId, req.presetSettings
    refresh_project()
    local busy = while_exporting("Failed to apply caption styles")
    if busy then return busy end

    local data = req.subtitleData
    if type(data) ~= "table" then
        return make_error("Failed to load subtitle file", "request did not include subtitleData")
    end

    local timeline = project:GetCurrentTimeline()
    if not timeline then
        return make_error("Failed to apply caption styles", "No active timeline in Resolve", "no_timeline")
    end

    local subtitles = data["segments"] or {}
    if #subtitles == 0 then
        return make_error("Failed to apply caption styles", "Transcript has no segments")
    end

    local speakers = data["speakers"] or {}
    local speakerIndexById = speaker_list.index(subtitles, #speakers)
    local transcriptId = caption_insert.transcript_id(data, req)
    local matches, discovery = find_subtitle_clips(
        timeline,
        transcriptId,
        subtitles,
        targetSpeakerId
    )

    local restyles = type(presetSettings) == "table" and next(presetSettings) ~= nil
    local fonts = font_fallback.plan(subtitles, presetSettings, data["language"], true)
    local function settings_of(match)
        local subtitle = subtitles[match.segmentIndex]
        if not restyles or not subtitle then return presetSettings end
        match.settings = match.settings or fonts:settings_for(subtitle.text,
            type(subtitle.asr) == "table" and subtitle.asr.language or nil)
        return match.settings
    end

    -- The preset brings its own text size and position, which may not fit these captions.
    local fit
    if restyles then
        local texts, captions = {}, {}
        for n, subtitle in ipairs(subtitles) do texts[n] = subtitle.text end
        for _, match in ipairs(matches) do
            local subtitle = subtitles[match.segmentIndex]
            if match.isAnimated and match.template and subtitle then
                -- The transcript may have changed since the caption was added.
                match.text = caption_style.read_plain(match.template, "Text") or subtitle.text
                captions[#captions + 1] = {
                    text = match.text,
                    draw = function()
                        caption_style.restyle(match.comp, match.styleTool, settings_of(match))
                        return match.comp, match.template
                    end,
                }
            end
        end
        local ok, result = pcall(caption_fit.plan, texts, captions)
        if ok then fit = result else print("[SubtitulosDaVinci] Could not size the captions: " .. tostring(result)) end
    end

    local updated = 0
    local skipped = 0
    local failed = 0
    local firstError = nil

    for n, match in ipairs(matches) do
        keep_restyling("style", n, #matches)
        local ok, err = pcall(function()
            local didUpdate = false

            local speaker = speaker_list.find(speakers, match.speakerId, speakerIndexById)

            if match.isAnimated then
                local size = fit and match.text and fit.size_of(match.text)
                local clipSettings = caption_style.with_speaker(
                    caption_style.with_fit(settings_of(match), size, fit and fit.center), speaker)
                if next(clipSettings) ~= nil then
                    caption_style.restyle(match.comp, match.styleTool, clipSettings)
                    -- Captions from versions that didn't know the name of the curve.
                    caption_style.finish_timing(match.comp, match.styleTool, os.time())
                    didUpdate = true
                end
            else
                didUpdate = caption_style.apply_speaker_to_textplus(match.styleTool, speaker)
            end

            if didUpdate then
                updated = updated + 1
            else
                skipped = skipped + 1
            end
        end)

        if not ok then
            failed = failed + 1
            if firstError == nil then firstError = tostring(err) end
        end
    end

    if #matches > 0 and failed == #matches then
        return {
            error = "Failed to apply caption styles",
            detail = firstError,
            matched = #matches,
            failed = failed
        }
    end

    return {
        ok = true,
        matched = #matches,
        updated = updated,
        skipped = skipped,
        failed = failed,
        scanned = discovery.scanned,
        inspectionFailed = discovery.failed,
        migrated = discovery.migrated,
        warning = failed > 0 and ("Failed to update " .. failed .. " caption clips") or nil,
        detail = firstError,
        fontSwap = fonts:swap(),
        textFit = caption_fit.report(fit)
    }
end

-- Which video track holds this item. Resolve hands back a fresh proxy on each
-- call, so items are compared by id.
local function track_index_of_item(timeline, target)
    local targetId = call_api(target, "GetUniqueId")
    for index = call_api(timeline, "GetTrackCount", "video") or 0, 1, -1 do
        for _, item in ipairs(safe_list(call_api(timeline, "GetItemListInTrack", "video", index))) do
            if item == target or (targetId and call_api(item, "GetUniqueId") == targetId) then
                return index
            end
        end
    end
    return nil
end

-- A new video track above the others, or nil when Resolve refuses, as it does on a
-- locked timeline. Without this check the clip would go to the user's top track.
local function add_video_track(timeline)
    local before = call_api(timeline, "GetTrackCount", "video") or 0
    call_api(timeline, "AddTrack", "video")
    local count = call_api(timeline, "GetTrackCount", "video") or 0
    return count == before + 1 and count or nil
end

-- Put a five second caption at the start of a new track. Returns the item, or nil
-- plus the reason, without leaving a track behind.
local function place_sample_clip(timeline, template)
    local trackIndex = add_video_track(timeline)
    if not trackIndex then return nil, "Resolve did not add a video track. The timeline may be locked." end
    local rate = timecode.rate_of(timeline)
    local fps = timecode.rate(template.fps) or rate
    local items = resolve_env.append(mediaPool, timeline, { {
        mediaPoolItem = template.item,
        mediaType = 1,
        startFrame = 0,
        endFrame = timecode.to_frames(5, fps),
        recordFrame = timeline:GetStartFrame(),
        trackIndex = trackIndex,
    } })
    local item = type(items) == "table" and items[1] or nil
    if not is_live_item(item) then
        if #safe_list(call_api(timeline, "GetItemListInTrack", "video", trackIndex)) == 0 then
            call_api(timeline, "DeleteTrack", "video", trackIndex)
        end
        return nil, "AppendToTimeline did not place the clip"
    end
    return item
end

-- Timecode of the middle of a clip, where the word animation has settled.
local function middle_timecode(timeline, item)
    local first, stop = item:GetStart(), item:GetEnd()
    return timecode.to_timecode(math.floor((first + stop) / 2), timecode.rate_of(timeline))
end

-- Export the caption under the playhead to a PNG in `exportDir` via Resolve's own
-- still export. Returns its path, or nil plus the reason and its code. This deliberately stays
-- on the Resolve API: on Resolve 21.1 every route that renders through the Fusion
-- comp from a script state (Composition:Render, RunScript, Execute) either does
-- nothing or crashes Resolve.
local function export_still(timeline, timelineItem, exportDir)
    local outputPath = join_path(exportDir, "subtitle-preview-"
        .. tostring(current_request_id or os.time()) .. ".png")

    local function describe(tracks)
        local names = {}
        for n, track in ipairs(tracks) do names[n] = track.kind .. " " .. track.index end
        return table.concat(names, ", ")
    end

    -- Every other track is hidden so the still is the caption on black.
    local hidden = {}
    local ok, err = pcall(function()
        local previewTrack = track_index_of_item(timeline, timelineItem)
        if not previewTrack then
            error("could not locate the preview clip's track", 0)
        end
        for _, kind in ipairs({ "video", "subtitle" }) do
            for index = 1, call_api(timeline, "GetTrackCount", kind) or 0 do
                if not (kind == "video" and index == previewTrack)
                    and call_api(timeline, "GetIsTrackEnabled", kind, index) then
                    hidden[#hidden + 1] = { kind = kind, index = index, on = false }
                end
            end
        end
        local visible = resolve_env.set_tracks(resolve, timeline, hidden)
        if #visible > 0 then error("could not turn off track(s) " .. describe(visible), 0) end

        -- What gets exported is what the viewer shows, and on the edit page that is the
        -- clip last clicked in the media pool, if any. The viewer of the color page only
        -- shows the timeline.
        call_api(resolve, "OpenPage", "color")
        if not timeline:SetCurrentTimecode(middle_timecode(timeline, timelineItem)) then
            error("could not move the playhead to the preview clip", 0)
        end
        -- Give the viewer a moment to draw the frame, more if the page is slow to open.
        local exported
        for _ = 1, 6 do
            bmd.wait(0.5)
            exported = project:ExportCurrentFrameAsStill(outputPath)
            if exported == true then break end
        end
        if exported ~= true then
            error("ExportCurrentFrameAsStill returned " .. tostring(exported), 0)
        end
        local deadline = os.time() + 10
        while not bmd.fileexists(outputPath) and os.time() < deadline do
            bmd.wait(0.1)
        end
        if not bmd.fileexists(outputPath) then
            error("still export produced no image at " .. outputPath, 0)
        end
    end)

    -- Say which tracks would not come back: a preview that quietly leaves the
    -- user's footage hidden is worse than no preview.
    for _, track in ipairs(hidden) do track.on = true end
    local stuck = resolve_env.set_tracks(resolve, timeline, hidden)
    if #stuck > 0 then
        return nil, (ok and "" or tostring(err) .. "; ") .. "could not turn track(s) "
            .. describe(stuck) .. " back on", "tracks_left_off"
    end
    if not ok then return nil, tostring(err) end
    return outputPath
end

-- A still frame cannot show the animation, so the preview text is given word
-- timings that put it mid-reveal rather than blank.
local PREVIEW_TEXT = "Subtitle Example Text"
local PREVIEW_WORDS = {
    { word = "Subtitle", start = 0.0, ["end"] = 0.7 },
    { word = " Example", start = 0.8, ["end"] = 1.5 },
    { word = " Text",    start = 1.6, ["end"] = 2.3 },
}

-- Place an example caption, export a frame of it and take it away again.
function GeneratePreview(req)
    local FAILED = "Failed to generate preview"
    refresh_project()
    local busy = while_exporting(FAILED)
    if busy then return busy end
    local timeline = project:GetCurrentTimeline()
    if not timeline then
        return make_error(FAILED, "No active timeline in Resolve", "no_timeline")
    end
    local template = find_template(req.templateName)
    if not template.item then
        return make_error(FAILED, template.error, "template_missing")
    end

    return with_timeline_shown(function()
        local savedTimecode = call_api(timeline, "GetCurrentTimecode")
        local timelineItem, placeErr = place_sample_clip(timeline, template)
        if not timelineItem then return make_error(FAILED, placeErr) end

        local fonts = font_fallback.plan({ { text = PREVIEW_TEXT } }, req.presetSettings, req.language,
            caption_style.is_autosubs_template(template.name))
        local ok, path, err, code = pcall(function()
            local comp = call_api(timelineItem, "GetFusionCompByIndex", 1)
            if not comp then error("Template has no Fusion composition to render from", 0) end
            local tool, kind = caption_style.apply(comp, {
                templateName = template.name,
                text = PREVIEW_TEXT,
                words = PREVIEW_WORDS,
                settings = req.presetSettings,
                fonts = fonts,
                speaker = req.speaker,
            })
            if kind == "autosubs" then caption_style.finish_timing(comp, tool, os.time() + 2) end
            return export_still(timeline, timelineItem, req.exportDir)
        end)

        -- Always clean up, so the user isn't left with a stray track.
        local trackIndex = track_index_of_item(timeline, timelineItem)
        call_api(timeline, "DeleteClips", { timelineItem })
        if trackIndex and #safe_list(call_api(timeline, "GetItemListInTrack", "video", trackIndex)) == 0 then
            call_api(timeline, "DeleteTrack", "video", trackIndex)
        end
        if savedTimecode then call_api(timeline, "SetCurrentTimecode", savedTimecode) end

        if not ok then return make_error(FAILED, path) end
        if not path then return make_error(FAILED, err, code) end
        return { path = path, fontSwap = fonts:swap() }
    end)
end

-- ---------------------------------------------------------------------------
-- Caption-preset editing
--
-- The AutoSubs animated caption macro exposes two helper scripts via
-- `tool:GetData("GetInputValues")` and `tool:GetData("SetInputValues")`. We
-- use these to let the user tweak preset parameters in Resolve's Fusion
-- inspector and round-trip those values back into a JSON preset we store in
-- the app.
--
-- The three endpoints below are one per user action:
--   OpenPresetEdit   -> drops a caption clip on a temp track, parks on it.
--   SavePresetEdit   -> reads tool inputs, renders the thumbnail, closes.
--   CancelPresetEdit -> closes without reading.
--
-- The clip stays on the timeline for the whole session so the user can tweak
-- its controls and watch the animation play, and so saving is read-plus-render
-- rather than append-render-delete. The page is left alone: the Inspector
-- exposes the macro's controls on the edit page, so there is no need to drag
-- the user over to Fusion. The session remembers the user's playhead position
-- and restores it when the clip comes off the timeline.
--
-- This script or the app can be closed with a style open. The clip carries what is
-- needed to go on, so a script that starts takes the session up again, and
-- GetTimelineInfo tells the app, which closes the ones it has no editor for.
-- ---------------------------------------------------------------------------

-- Stamped on the preview clip as a marker. The track name on its own is not
-- proof of ownership -- a user is free to have a track called "AutoSubs
-- Preview" -- and cleanup deletes whole tracks, so every clip has to say it is
-- ours before anything is removed.
local PRESET_EDIT_MARKER = "AutoSubsPresetEdit"

-- The note keeps where the user's playhead was.
local function mark_preset_edit_item(timelineItem, playhead)
    call_api(timelineItem, "AddMarker", 0, "Blue", PRESET_EDIT_TRACK_NAME,
        "Temporary AutoSubs clip. The playhead was at " .. tostring(playhead), 1, PRESET_EDIT_MARKER)
end

local function preset_edit_marker(item)
    local marker = call_api(item, "GetMarkerByCustomData", PRESET_EDIT_MARKER)
    return type(marker) == "table" and next(marker) ~= nil and marker or nil
end

-- A track is ours only if everything on it is a clip we stamped. An empty
-- track cannot prove anything, so it counts as the user's.
local function preset_edit_track_is_ours(timeline, index)
    local ok, items = pcall(timeline.GetItemListInTrack, timeline, "video", index)
    if not ok or type(items) ~= "table" or #items == 0 then return false end
    for _, item in ipairs(items) do
        if not preset_edit_marker(item) then return false end
    end
    return true
end

-- Find the preview track by name and ownership. A stored index goes stale the
-- moment the user adds or removes a video track mid session, and deleting by a
-- stale index would delete one of their tracks. A same-named track of theirs is
-- left alone, as is an empty one: a stray empty track beats deleting their work.
local function find_preset_edit_track(timeline)
    if not timeline then return nil end
    local ok, count = pcall(timeline.GetTrackCount, timeline, "video")
    if not ok or type(count) ~= "number" then return nil end
    for index = count, 1, -1 do
        local named, name = pcall(timeline.GetTrackName, timeline, "video", index)
        if named and name == PRESET_EDIT_TRACK_NAME and preset_edit_track_is_ours(timeline, index) then
            return index
        end
    end
    return nil
end

-- Remove the temp clip + track, if any. Safe to call without an active session.
local function teardown_preset_edit_session()
    local session = presetEditSession
    presetEditSession = nil
    -- Deliver ignores changes to tracks.
    local page = show_timeline()

    -- Only ever touch the timeline the clip was added to: the user may have
    -- opened another one since, or closed it. Without an id, or without a
    -- session, that is the one that is open.
    local timeline
    if session and session.timelineId then
        timeline = resolve_env.timeline_by_id(project, session.timelineId)
    else
        timeline = call_api(project, "GetCurrentTimeline")
    end

    if timeline then
        resolve_env.on_timeline(project, timeline, function()
            -- The track has to be identified before the clip goes: once it is empty
            -- nothing on it can show it was ours.
            local trackIndex
            if session then
                trackIndex = track_index_of_item(timeline, session.timelineItem)
                -- Only the track our preview clip has to itself. The user may have
                -- dropped clips of their own on it mid session.
                if trackIndex and not preset_edit_track_is_ours(timeline, trackIndex) then
                    trackIndex = nil
                end
                call_api(timeline, "DeleteClips", { session.timelineItem })
            else
                trackIndex = find_preset_edit_track(timeline)
            end
            if trackIndex then call_api(timeline, "DeleteTrack", "video", trackIndex) end
            if session and session.timecode then
                call_api(timeline, "SetCurrentTimecode", session.timecode)
            end
        end)
    end

    -- Back to where the user was, but not to Fusion, which had the clip open.
    if page and page ~= "fusion" and call_api(resolve, "GetCurrentPage") ~= page then
        call_api(resolve, "OpenPage", page)
    end
end

-- Take up the session of a script that was closed with a style open. Only a track
-- with nothing but our own stamped clips counts.
take_up_preset_edit = function()
    if presetEditSession ~= nil then return end
    local timeline = call_api(project, "GetCurrentTimeline")
    local trackIndex = find_preset_edit_track(timeline)
    if not trackIndex then return end
    local item = safe_list(call_api(timeline, "GetItemListInTrack", "video", trackIndex))[1]
    local comp = call_api(item, "GetFusionCompByIndex", 1)
    print("[SubtitulosDaVinci] Going on with the caption style on the timeline")
    presetEditSession = {
        timelineId = call_api(timeline, "GetUniqueId"),
        timelineItem = item,
        comp = comp,
        tool = call_api(comp, "FindTool", "AutoSubs"),
        timecode = tostring(preset_edit_marker(item).note):match("%d+:%d+:%d+[:;]%d+"),
    }
end

function OpenPresetEdit(req)
    local initialSettings = req and req.initialSettings

    refresh_project()
    local busy = while_exporting("Could not open the caption for editing")
    if busy then return busy end
    local timeline = project:GetCurrentTimeline()
    if not timeline then
        return { error = "No active timeline", code = "no_timeline" }
    end

    -- One that nobody saved or cancelled. The app has a single editor, so it is not
    -- open there any more.
    take_up_preset_edit()
    if presetEditSession then teardown_preset_edit_session() end

    local template = find_template(ANIMATED_CAPTION)
    if not template.item or not caption_style.is_autosubs_template(template.name) then
        return { error = template.error or ("Could not find '" .. ANIMATED_CAPTION .. "' template in media pool"),
            code = "template_missing" }
    end

    -- The Inspector, where the user edits the caption, needs the timeline in view.
    show_timeline()

    -- Read before the protected block so the failure path below can restore
    -- it even when setup throws before the session exists.
    local originalTimecode = nil
    pcall(function() originalTimecode = timeline:GetCurrentTimecode() end)

    local ok, err = pcall(function()
        local timelineItem, placeErr = place_sample_clip(timeline, template)
        if not timelineItem then error(placeErr, 0) end
        call_api(timeline, "SetTrackName", "video", track_index_of_item(timeline, timelineItem),
            PRESET_EDIT_TRACK_NAME)

        -- Stamp it before anything else can go wrong: cleanup will not remove a
        -- track it cannot see an owned clip on.
        mark_preset_edit_item(timelineItem, originalTimecode)

        -- Park the playhead at the middle of the preview clip: the animation
        -- has settled by then, so the caption reads as it will on export, and
        -- the clip's controls are what the Inspector shows.
        if not timeline:SetCurrentTimecode(middle_timecode(timeline, timelineItem)) then
            timeline:SetCurrentTimecode(timeline:GetStartTimecode())
        end

        local comp = timelineItem:GetFusionCompByIndex(1)
        local tool = comp and comp:FindTool("AutoSubs")

        -- Seed with the preset's current look so editing starts from it
        -- rather than from the macro defaults. caption_style owns reading and
        -- writing the macro's inputs, here as everywhere else.
        if tool then caption_style.restyle(comp, tool, initialSettings) end

        presetEditSession = {
            timelineId = timeline:GetUniqueId(),
            timelineItem = timelineItem,
            comp = comp,
            tool = tool,
            timecode = originalTimecode,
        }
    end)

    if not ok then
        -- Best-effort cleanup so we do not leave an orphan track. Without a
        -- session teardown does not know where the playhead was, so put it back
        -- here.
        teardown_preset_edit_session()
        if originalTimecode then
            pcall(function() timeline:SetCurrentTimecode(originalTimecode) end)
        end
        return { error = "Failed to open the caption for editing: " .. tostring(err) }
    end

    return { ok = true }
end

function SavePresetEdit(req)
    local exportDir = req and req.exportDir

    refresh_project()
    local busy = while_exporting("Could not save the caption style")
    if busy then return busy end
    take_up_preset_edit()
    if presetEditSession == nil then
        return make_error("No caption is open for editing", nil, "style_not_open")
    end

    local tool = presetEditSession.tool
    if not tool then
        teardown_preset_edit_session()
        return { error = "AutoSubs tool not found in the preview composition" }
    end

    local settings = nil
    local ok, err = pcall(function()
        settings = caption_style.capture(presetEditSession.comp, tool)
    end)

    -- Always close, even on failure, so the user is never left with a stray
    -- preview clip. The thumbnail is rendered afterwards from a fresh clip so
    -- the still shows the saved settings on their own, with the session clip
    -- and the user's other tracks out of the picture.
    teardown_preset_edit_session()

    if not ok then
        return { error = "Failed to read the caption settings: " .. tostring(err) }
    end

    -- Render the thumbnail from the captured settings, the same path the
    -- gallery's re-render uses. Once per save, not once per tweak.
    local previewPath, previewError, previewCode
    if type(exportDir) == "string" and exportDir ~= "" then
        local previewOk, result = pcall(GeneratePreview, {
            templateName = ANIMATED_CAPTION,
            presetSettings = settings,
            exportDir = exportDir,
        })
        if previewOk and type(result) == "table" and result.path then
            previewPath = result.path
        elseif previewOk and type(result) == "table" then
            previewCode = result.code
            previewError = (result.detail and result.detail ~= "" and result.detail)
                or result.error
                or "Preset preview render produced no image"
        else
            previewError = tostring(result)
        end
        if previewError then
            print("[SubtitulosDaVinci] Preset preview render failed: " .. tostring(previewError))
        end
    end

    return { settings = settings or {}, previewPath = previewPath, previewError = previewError,
        previewCode = previewCode }
end

function CancelPresetEdit()
    refresh_project()
    -- The app asks again when the export has ended.
    local busy = while_exporting("Could not take the caption off the timeline")
    if busy then return busy end
    take_up_preset_edit()
    if presetEditSession then teardown_preset_edit_session() end
    return { ok = true }
end

-- ---------------------------------------------------------------------------
-- Request handlers
--
-- One entry per exposed function. Each takes the decoded request table and
-- returns the response value; a handler that stops or reloads the server
-- returns a control table as its second result. Adding a function means adding
-- an entry here and a wrapper in `src/api/resolve-api.ts`, and nothing else.
-- ---------------------------------------------------------------------------
local handlers = {
    GetTimelineInfo = function() return GetTimelineInfo() end,
    GetTemplates = function(req) return GetTemplates(req.force) end,
    GetVersion = function() return GetVersion() end,
    ExportAudio = function(req) return ExportAudio(req) end,
    GetExportProgress = function() return audio_export.progress(context()) end,
    CancelExport = function() return audio_export.cancel(context()) end,
    BatchApplyStyle = function(req) return BatchApplyStyle(req) end,
    GeneratePreview = function(req) return GeneratePreview(req) end,
    OpenPresetEdit = function(req) return OpenPresetEdit(req) end,
    SavePresetEdit = function(req) return SavePresetEdit(req) end,
    CancelPresetEdit = function() return CancelPresetEdit() end,

    JumpToTime = function(req)
        JumpToTime(req.seconds)
        return { message = "Jumped to time" }
    end,

    AddSubtitles = function(req) return AddSubtitles(req) end,

    CheckNativeSubtitles = function(req)
        refresh_project()
        return caption_insert.check_native(context(), req)
    end,

    CancelNativeSubtitles = function(req)
        refresh_project()
        return caption_insert.cancel_native(context(), req)
    end,

    Ping = function() return { message = "Pong" } end,

    ReloadServer = function()
        return { message = "Reloading server" }, { quit = true, reload = true }
    end,

    Exit = function()
        return { message = "Server shutting down" }, { quit = true }
    end,
}

-- ---------------------------------------------------------------------------
-- Server loop
-- ---------------------------------------------------------------------------

-- The bridge coordinates its loops through in-memory Fusion prefs (see
-- bootstrap.lua). nil when a value is missing or not a string.
local function get_bridge_pref(name)
    local value = call_api(fusion, "GetPrefs", "Global.SubtitulosDaVinciBridge." .. name)
    return type(value) == "string" and value or nil
end

local function set_bridge_pref(name, value)
    call_api(fusion, "SetPrefs", "Global.SubtitulosDaVinciBridge." .. name, value)
end

local function unique_token()
    return tostring(os.time()) .. " " .. tostring({})
end

-- Claim a request so only one loop handles it. A raced takeover or double launch
-- can briefly leave two loops polling the same mailbox; the claim lives in shared
-- (in-memory) prefs and is decided last-writer-wins after a settle window.
local function claim_request(id, instance_id)
    if not fusion then return true end
    local mine = instance_id .. ":" .. id
    local claim = get_bridge_pref("Claim")
    if claim and claim ~= mine and claim:sub(-(#id + 1)) == ":" .. id then
        return false -- another loop already claimed this request
    end
    set_bridge_pref("Claim", mine)
    bmd.wait(0.15)
    return get_bridge_pref("Claim") == mine
end

-- Handle one request and answer it. Returns the control table of a handler that
-- stops or reloads the server.
local function serve(request, instance_id)
    local id, data = request.id, request.data
    -- An ack from a script Resolve left behind would keep the app waiting for an
    -- answer that can't come.
    if not resolve_env.is_connected(resolve) then return { gone = true } end
    -- Ack before claiming: the ack is the app's only liveness signal on a short
    -- deadline, while the claim costs several marshaled prefs round trips plus a
    -- settle wait, so answering "seen" first keeps a congested Resolve UI queue
    -- from looking like a dead bridge.
    box:ack(id)
    if not claim_request(id, instance_id) then return nil end

    local ok, result, control
    local handler = data and handlers[data.func]
    if box:cancelled(id) then
        -- The app gave up on it before we got to it, and has said so.
        ok, result = false, { code = "request_cancelled", message = "The app stopped waiting for this request" }
    elseif request.error then
        ok, result = false, request.error
    elseif not handler then
        ok, result = false, {
            code = "unknown_function",
            message = "The SubtitulosDaVinci script in Resolve doesn't know this request",
            detail = data.func,
        }
    else
        print("[SubtitulosDaVinci Server] " .. data.func)
        current_request_id = id
        ok, result, control = pcall(handler, data)
        current_request_id = nil
        if not ok then
            local err = type(result) == "table" and result or { detail = tostring(result) }
            result = {
                code = err.code or "handler_failed",
                message = err.error or "Server handler failed",
                detail = err.detail,
            }
            print("[SubtitulosDaVinci Server] " .. data.func .. ": " .. tostring(result.detail or result.message))
        end
    end

    local encoded, body = pcall(json.encode, result == nil and { message = "OK" } or result)
    if not encoded then
        ok, body = false, json.encode({ code = "handler_failed", message = "Server handler failed",
            detail = tostring(body) })
    end
    box:respond(id, ok, body)
    return control
end

local StartServer

-- Load subtitulos_davinci_core again from the resources directory this server was started
-- with, so a caller cannot ask us to execute Lua from an arbitrary path.
local function reload_server()
    print("[SubtitulosDaVinci Server] Hot-reloading subtitulos_davinci_core...")

    -- Clear cached modules BEFORE running the new chunk so it re-requires fresh
    -- copies instead of binding the old cached modules. The running server keeps
    -- its own locals, so the fallback below still works. The launcher's bundle
    -- holds the code being replaced, so it goes too and comes back if the update
    -- can't be loaded.
    local bundle, loaded = rawget(_G, "SDV_bundle"), {}
    _G.SDV_bundle = nil
    for name, module in pairs(SDV_loaded) do loaded[name] = module end
    for name in pairs(loaded) do SDV_loaded[name] = nil end

    local ok, err = pcall(function()
        local core = SDV_require("subtitulos_davinci_core")
        if type(core) ~= "table" or type(core.Init) ~= "function" then
            error("subtitulos_davinci_core.lua did not return an AutoSubs table", 0)
        end
        -- Runs the new server's loop; when it returns we are done.
        core:Init(main_app, resources_path, DEV_MODE)
    end)
    if not ok then
        print("[SubtitulosDaVinci Server] The new version could not start: " .. tostring(err))
        print("[SubtitulosDaVinci Server] Restarting previous server...")
        _G.SDV_bundle = bundle
        for name in pairs(SDV_loaded) do SDV_loaded[name] = nil end
        for name, module in pairs(loaded) do SDV_loaded[name] = module end
        return StartServer()
    end
end

-- File-mailbox loop: the desktop app drops a request in the shared mailbox
-- directory; we ack it, run the handler, and write the response (see mailbox.lua
-- and resolve_bridge.rs for the other side).
StartServer = function()
    -- Handshake identity (see bootstrap.lua): a loop exits when the Stop pref
    -- changes from the value it saw at startup, so a Stop aimed at a previous
    -- loop (or a stale one persisted to disk) never kills a fresh loop. The same
    -- goes for Probe, which must not be answered on behalf of a launcher that
    -- asked ages ago.
    local stop_snapshot = get_bridge_pref("Stop") or ""
    local last_probe = get_bridge_pref("Probe") or ""
    local instance_id = rawget(_G, "SDV_OWNER") or tostring({})

    -- A foreign token means a launch claimed the bridge, now or while we were
    -- busy or reloading. Bow out instead of running a second loop.
    local function lost_ownership()
        local owner = get_bridge_pref("Owner")
        return owner ~= nil and owner ~= "" and owner ~= instance_id
    end
    if lost_ownership() then return end

    -- An export this script could not finish, because it or Resolve was closed.
    if pcall(refresh_project) then audio_export.recover(context()) end

    local control = nil
    local tick = 0
    while not control do
        -- Every bound fusion: call is marshaled through Resolve's UI event queue,
        -- and a queued prefs event landing during Resolve's shutdown teardown has
        -- crashed the app, so the idle loop touches prefs only ~2x/sec (10 ticks
        -- of the 50 ms wait) and writes nothing at all unless probed. In-memory
        -- prefs only, so this never touches disk.
        tick = tick + 1
        if tick >= 10 then
            tick = 0
            -- Resolve was closed: leave without a word, the next one has its own
            -- script.
            if not resolve_env.is_connected(resolve) then return end
            audio_export.tick(context())
            local stop = get_bridge_pref("Stop") or ""
            if (stop ~= "" and stop ~= stop_snapshot) or lost_ownership() then
                control = { quit = true }
            end
            local probe = get_bridge_pref("Probe") or ""
            if probe ~= "" and probe ~= last_probe then
                last_probe = probe
                set_bridge_pref("ProbeAck", probe)
            end
        end

        local taken, request = pcall(box.take, box)
        if not taken then
            print("[SubtitulosDaVinci Server] Could not read the mailbox: " .. tostring(request))
            bmd.wait(1)
        elseif request then
            local asked = serve(request, instance_id)
            if asked and asked.gone then return end
            if asked and asked.quit then
                control = asked
                -- Wind down a raced duplicate too: it would otherwise outlive an
                -- Exit.
                set_bridge_pref("Stop", unique_token())
            end
        end
        if not control then bmd.wait(0.05) end
    end

    -- Nobody is left to finish a running export, so give the timeline back now.
    if audio_export.is_running() then audio_export.cancel(context()) end

    -- Clear the handshake keys so a waiting manual launch can proceed and nothing
    -- sees a stale heartbeat, but only while we still own the bridge, or a busy
    -- loop that lost a takeover would erase the winner's heartbeat on its way out.
    -- A reload keeps ownership: the new incarnation is the same owner, and clearing
    -- it would let a launch mid-reload claim the bridge and double the loops.
    if not lost_ownership() then
        set_bridge_pref("Stop", "")
        set_bridge_pref("Probe", "")
        set_bridge_pref("ProbeAck", "")
        if not control.reload then
            set_bridge_pref("Heartbeat", "0")
            set_bridge_pref("Owner", "")
        end
    end

    if control.reload then return reload_server() end
    print("[SubtitulosDaVinci Server] Server shut down.")
end

local SDV = {
    Init = function(_, executable_path, resources_folder, dev_mode)
        DEV_MODE = dev_mode
        main_app = executable_path
        resources_path = resources_folder
        box = mailbox.open(SDV_MAILBOX, json, fusion)
        return StartServer()
    end
}

return SDV
