-- Puts captions on the timeline, as Text+ clips or as native subtitles.
--
-- Both ways use a track made for them and nothing else: no clip or track of the
-- user is moved, unlocked, turned off or deleted. What Resolve answers to an
-- insert is never taken as proof, since it reports success for clips it dropped.
-- The track is read again and compared with the plan, and when they differ
-- everything added here is removed.
--
-- Measured on 21.0.4.5:
--   * A clip over an occupied slot is not inserted, and the item returned for it
--     answers nil to everything.
--   * Titles have no MediaPoolItem, so clips are recognised by their unique id.
--   * GetInput on an input that is driven by another tool, like StyledText in the
--     animated caption, freezes Resolve for good. Never read those back.
--   * Subtitles from an SRT go to the highest enabled subtitle track and replace
--     what is there, and only when the user picks the command. AppendToTimeline
--     with a subtitle clip must not be used on 21.x: it can report success
--     without inserting, and has closed Resolve.
--
---@diagnostic disable: undefined-global
local env = SDV_require("resolve_env")
local files = SDV_require("files")
local timecode = SDV_require("timecode")
local caption_plan = SDV_require("caption_plan")
local caption_style = SDV_require("caption_style")
local caption_fit = SDV_require("caption_fit")
local font_fallback = SDV_require("font_fallback")
local speaker_list = SDV_require("speakers")
local call = env.call

local M = {}

M.TRACK_NAME = "SubtitulosDaVinci"
local CLIPS_PER_CALL = 100

local native_session = nil -- the SRT waiting for the user to insert it

local function fail(code, message, detail, extra)
    local err = extra or {}
    err.code, err.error, err.detail = code, message, tostring(detail or "")
    error(err, 0)
end

local function as_error(err)
    if type(err) == "table" then return err end
    return { code = "insert_failed", error = "Failed to add the captions to the timeline", detail = tostring(err) }
end

-- ---------------------------------------------------------------------------
-- Tracks
-- ---------------------------------------------------------------------------

local function read_track(timeline, kind, index)
    local items = {}
    for _, item in ipairs(call(timeline, "GetItemListInTrack", kind, index) or {}) do
        local start = call(item, "GetStart")
        if start ~= nil then
            items[#items + 1] = {
                start = start,
                duration = call(item, "GetDuration"),
                id = call(item, "GetUniqueId"),
                item = item,
            }
        end
    end
    return items
end

local function free_name(timeline, kind, base)
    local taken = {}
    for i = 1, call(timeline, "GetTrackCount", kind) or 0 do
        taken[tostring(call(timeline, "GetTrackName", kind, i))] = true
    end
    local name, n = base, 1
    while taken[name] do
        n = n + 1
        name = base .. " " .. n
    end
    return name
end

-- A new track above all others of its kind: { kind, index, name, ids }.
local function add_track(timeline, kind, base)
    local before = call(timeline, "GetTrackCount", kind) or 0
    local name = free_name(timeline, kind, base)
    call(timeline, "AddTrack", kind)
    local index = call(timeline, "GetTrackCount", kind) or 0
    if index ~= before + 1 then
        fail("locked_timeline", "Resolve did not add a track to the timeline",
            "AddTrack(" .. kind .. ") left " .. index .. " tracks. The timeline may be locked.")
    end
    call(timeline, "SetTrackName", kind, index, name)
    return { kind = kind, index = index, name = call(timeline, "GetTrackName", kind, index) or name, ids = {} }
end

-- Whether a track has the name of one made here.
local function has_name(timeline, track)
    for index = 1, call(timeline, "GetTrackCount", track.kind) or 0 do
        if call(timeline, "GetTrackName", track.kind, index) == track.name then return true end
    end
    return false
end

-- Where a track made here is now: the user may have added or removed others.
local function locate_track(timeline, track)
    local function matches(index)
        if call(timeline, "GetTrackName", track.kind, index) ~= track.name then return false end
        local items = read_track(timeline, track.kind, index)
        if #items == 0 then return true end
        for _, item in ipairs(items) do
            if track.ids[item.id] then return true end
        end
        return false
    end
    if matches(track.index) then return track.index end
    for index = call(timeline, "GetTrackCount", track.kind) or 0, 1, -1 do
        if matches(index) then return index end
    end
    return nil
end

local function remove_tracks(timeline, tracks)
    local clean = true
    for n = #tracks, 1, -1 do
        local track = tracks[n]
        local index = locate_track(timeline, track)
        -- Not ours to touch as far as we can tell, or the project was closed with it.
        if not index and (has_name(timeline, track) or not call(timeline, "GetTrackCount", track.kind)) then
            clean = false
        end
        if index then
            local ours, foreign = {}, 0
            for _, item in ipairs(read_track(timeline, track.kind, index)) do
                if track.ids[item.id] then ours[#ours + 1] = item.item else foreign = foreign + 1 end
            end
            local before = call(timeline, "GetTrackCount", track.kind)
            -- The track with its clips goes in one call; clip by clip takes Resolve
            -- a hundred times longer.
            if foreign == 0 then
                call(timeline, "DeleteTrack", track.kind, index)
            else
                call(timeline, "DeleteClips", ours, false)
            end
            local removed
            if foreign == 0 then
                removed = call(timeline, "GetTrackCount", track.kind) == before - 1
            else
                removed = #read_track(timeline, track.kind, index) == foreign
            end
            if not removed then
                clean = false
                print("[SubtitulosDaVinci] Could not empty the track '" .. track.name .. "'")
            end
        end
    end
    return clean
end

-- Remove the tracks made here. One where the user has put something meanwhile
-- only loses our clips. `playhead` is where it was, if it moved. Returns whether
-- everything of ours is gone.
local function roll_back(ctx, timeline, tracks, playhead)
    return env.on_timeline(ctx.project(), timeline, function()
        local clean = remove_tracks(timeline, tracks)
        if playhead then call(timeline, "SetCurrentTimecode", playhead) end
        return clean
    end)
end

-- ---------------------------------------------------------------------------
-- Shared by both modes
-- ---------------------------------------------------------------------------

-- `wanted_id` is the timeline the app showed when the user asked for this.
local function open_timeline(ctx, wanted_id)
    local project = ctx.project()
    if not project then fail("no_project", "No project is open in Resolve") end
    local timeline = call(project, "GetCurrentTimeline")
    if not timeline then fail("no_timeline", "No timeline is open in Resolve") end
    if wanted_id and wanted_id ~= call(timeline, "GetUniqueId") then
        fail("timeline_changed", "Another timeline is open in Resolve now", call(timeline, "GetName"))
    end
    local rate = timecode.rate_of(timeline)
    if not rate then fail("insert_failed", "Could not read the timeline's frame rate") end
    return timeline, rate
end

local function read_segments(request)
    local doc = request.subtitleData
    if type(doc) ~= "table" then
        fail("insert_failed", "Failed to load subtitle file", "the request has no subtitleData")
    end
    if type(doc.segments) ~= "table" or #doc.segments == 0 then
        fail("insert_failed", "There are no captions to add", "the transcript has no segments")
    end
    return doc, doc.segments
end

local function transcript_id(doc, request)
    return doc.transcriptId
        or (type(doc.metadata) == "table" and doc.metadata.transcriptId)
        or doc.filename
        or request.filePath
end
M.transcript_id = transcript_id

local function no_captions_fit(plan)
    local count = {}
    for _, cue in ipairs(plan.skipped) do count[cue.reason] = (count[cue.reason] or 0) + 1 end
    fail("insert_failed", "None of the captions can go on this timeline", string.format(
        "%d outside the timeline, %d without text, %d without valid times",
        count.outside or 0, count.empty or 0, count.times or 0))
end

local function describe_mismatches(mismatches)
    local lines = {}
    for n = 1, math.min(5, #mismatches) do
        local m = mismatches[n]
        lines[n] = m.gotStart and string.format("caption %d wanted frame %d for %d, got frame %d for %s",
                m.index, m.wantStart, m.wantDuration, m.gotStart, tostring(m.gotDuration))
            or string.format("caption %d is missing at frame %d", m.index, m.wantStart)
    end
    if #mismatches > 5 then lines[6] = "and " .. (#mismatches - 5) .. " more" end
    return table.concat(lines, "; ")
end

-- ---------------------------------------------------------------------------
-- Text+
-- ---------------------------------------------------------------------------

-- Tag a caption's tool so restyling can find it again. Fusion keeps this data in
-- the project; the user never sees it.
function M.tag(tool, id, index, speaker_id)
    tool:SetData("AutoSubsTranscriptId", tostring(id))
    tool:SetData("AutoSubsSegmentIndex", index)
    tool:SetData("AutoSubsSpeakerId", speaker_id ~= nil and tostring(speaker_id) or "")
end

-- The app lets each speaker have its own output track. The number only groups
-- them now: speakers with the same one share a new track, and "0" (new track)
-- gives a speaker one of their own.
local function lanes_by_speaker(segments, speakers)
    local index_by_id = speaker_list.index(segments, #speakers)
    local names = {}
    local function speaker_of(segment)
        return speaker_list.find(speakers, segment.speaker_id, index_by_id)
    end
    local function lane_of(segment)
        local speaker = speaker_of(segment)
        local track = speaker and speaker.track
        if track == nil or track == "" then return "" end
        local key = tostring(track)
        if key == "0" then
            for n, other in ipairs(speakers) do
                if other == speaker then key = "own:" .. n end
            end
        end
        names[key] = names[key] or (type(speaker.name) == "string" and speaker.name ~= "" and speaker.name) or nil
        return key
    end
    return lane_of, speaker_of, names
end

-- Append a lane's captions and read the track back. One more try per caption
-- that is missing, since one bad clip can make Resolve refuse a whole batch.
local function place_lane(ctx, timeline, lane, track, template, report)
    local pool = ctx.media_pool()
    local function append(cues)
        ctx.guard(timeline)
        local clips = {}
        for n, cue in ipairs(cues) do
            clips[n] = {
                mediaPoolItem = template,
                mediaType = 1,
                startFrame = 0,
                endFrame = cue.end_frame,
                recordFrame = cue.start,
                trackIndex = track.index,
            }
        end
        -- The answer doesn't prove that a clip is there, but it does tell which
        -- ones are ours to take away again.
        local made = env.append(pool, timeline, clips)
        for _, item in ipairs(type(made) == "table" and made or {}) do
            local id = call(item, "GetUniqueId")
            if id then track.ids[id] = true end
        end
        report(#cues)
    end

    local function read()
        local result = caption_plan.compare(lane.cues, read_track(timeline, "video", track.index))
        for cue, item in pairs(result.item_of) do
            if item.id and item.start == cue.start then track.ids[item.id] = true end
        end
        return result
    end

    local batch = {}
    for n, cue in ipairs(lane.cues) do
        batch[#batch + 1] = cue
        if #batch == CLIPS_PER_CALL or n == #lane.cues then
            append(batch)
            -- Read as we go: a failure in the next batch must know these.
            read()
            batch = {}
        end
    end

    local result = read()
    if #result.mismatches > 0 then
        for _, cue in ipairs(lane.cues) do
            if not result.item_of[cue] then append({ cue }) end
        end
        result = read()
    end
    return result
end

-- Write every caption's text and style. Returns the size and the place that fit the frame
-- when they aren't those of the style (see caption_fit), and how many captions are left
-- without the moment of each word.
local function style_captions(ctx, timeline, placed, style, report)
    local function write(entry, size, center)
        ctx.guard(timeline)
        local segment = entry.cue.segment
        local ok, err = pcall(function()
            local comp = entry.item:GetFusionCompByIndex(1)
            if not comp then error("the template has no Fusion composition") end
            entry.comp = comp
            entry.tool, entry.kind = caption_style.apply(comp, {
                templateName = style.template_name,
                text = segment.text,
                words = segment.words,
                to_frame = function(seconds) return style.to_frame(seconds) - entry.cue.start end,
                settings = style.settings,
                fonts = style.fonts,
                language = type(segment.asr) == "table" and segment.asr.language or nil,
                speaker = style.speaker_of(segment),
                size = size,
                center = center,
                cache = style.cache,
            })
        end)
        if not ok then
            fail("insert_failed", "Could not write the caption text into the template",
                "caption " .. entry.cue.index .. ": " .. tostring(err))
        end
    end

    local texts, captions = {}, {}
    for n, entry in ipairs(placed) do
        texts[n] = entry.cue.segment.text
        captions[n] = {
            text = texts[n],
            draw = function()
                write(entry)
                if entry.kind == "autosubs" then
                    caption_style.finish_timing(entry.comp, entry.tool, os.time() + 2)
                end
                return entry.comp, caption_style.text_tool(entry.comp)
            end,
        }
    end
    local fit = caption_fit.plan(texts, captions)

    for n, entry in ipairs(placed) do
        local size, center = fit and fit.size_of(texts[n]), fit and fit.center
        if not entry.tool then
            write(entry, size, center)
        elseif fit then
            caption_style.place(caption_style.text_tool(entry.comp), size, center)
        end
        M.tag(entry.tool, style.transcript_id, entry.cue.index, entry.cue.segment.speaker_id)
        entry.item:SetClipColor("Green")
        report(1)
    end

    -- Proof that the words appear when they are said, and not like the sample's.
    local untimed, deadline = 0, os.time() + 5
    for _, entry in ipairs(placed) do
        if entry.kind == "autosubs" then
            ctx.guard(timeline)
            local ok, why = caption_style.finish_timing(entry.comp, entry.tool, deadline)
            if not ok then
                untimed = untimed + 1
                if untimed == 1 then
                    print("[SubtitulosDaVinci] No word animation in caption " .. entry.cue.index .. ": " .. tostring(why))
                end
            end
        end
    end
    return fit, untimed
end

local function add_textplus(ctx, request)
    local timeline, rate = open_timeline(ctx, request.timelineId)
    local doc, segments = read_segments(request)
    local template = ctx.find_template(request.templateName, timeline)
    if not template.item then
        fail("template_missing", "Template not found", template.error)
    end
    local template_rate = timecode.rate(template.fps) or rate
    local speakers = type(doc.speakers) == "table" and doc.speakers or {}
    local lane_of, speaker_of, lane_names = lanes_by_speaker(segments, speakers)

    local first_frame = timeline:GetStartFrame()
    local plan = caption_plan.plan(segments, {
        rate = rate,
        start_frame = first_frame,
        end_frame = timeline:GetEndFrame(),
        min_duration = caption_plan.min_duration(rate, template_rate),
        lane_of = lane_of,
    })
    if plan.planned == 0 then no_captions_fit(plan) end

    -- A template slower than the timeline can't make every length. Those captions
    -- end up to a frame early instead of running into the next one.
    local adjusted = 0
    for _, lane in ipairs(plan.lanes) do
        for _, cue in ipairs(lane.cues) do
            local reached
            cue.end_frame, reached = caption_plan.source_range(cue.duration, rate, template_rate)
            if reached ~= cue.duration then
                adjusted, cue.duration = adjusted + 1, reached
            end
        end
    end

    local playhead = call(timeline, "GetCurrentTimecode")
    local tracks, placed, fit, untimed = {}, {}, nil, 0
    local count = 0
    local function report(stage, total)
        count = 0
        return function(n)
            count = count + n
            ctx.progress(stage, math.min(count, total), total)
        end
    end

    local fonts = font_fallback.plan(segments, request.presetSettings,
        doc.language, caption_style.is_autosubs_template(template.name))
    local ok, err = pcall(function()
        local tick = report("place", plan.planned)
        for _, lane in ipairs(plan.lanes) do
            local base = M.TRACK_NAME
            if lane_names[lane.key] then base = base .. " - " .. lane_names[lane.key] end
            local track = add_track(timeline, "video", base)
            tracks[#tracks + 1] = track
            local result = place_lane(ctx, timeline, lane, track, template.item, tick)
            if #result.mismatches > 0 or result.extra > 0 then
                fail("insert_mismatch", "Resolve did not place every caption where it belongs",
                    describe_mismatches(result.mismatches), { mismatches = result.mismatches })
            end
            track.cues = result.placed
            for _, cue in ipairs(lane.cues) do
                placed[#placed + 1] = { cue = cue, item = result.item_of[cue].item }
            end
        end
        fit, untimed = style_captions(ctx, timeline, placed, {
            template_name = template.name,
            settings = request.presetSettings,
            fonts = fonts,
            speaker_of = speaker_of,
            transcript_id = transcript_id(doc, request),
            to_frame = function(seconds) return first_frame + timecode.to_frames(seconds, rate) end,
            cache = {},
        }, report("text", #placed))

        -- Last look, now that nothing else changes.
        local lost = {}
        for n, lane in ipairs(plan.lanes) do
            local result = caption_plan.compare(lane.cues, read_track(timeline, "video", tracks[n].index))
            for _, m in ipairs(result.mismatches) do lost[#lost + 1] = m end
        end
        if #lost > 0 then
            fail("insert_mismatch", "The captions moved while they were being written",
                describe_mismatches(lost), { mismatches = lost })
        end
    end)
    if not ok then
        local reply = as_error(err)
        reply.requested, reply.placed = #segments, 0
        reply.rolledBack = roll_back(ctx, timeline, tracks, playhead)
        reply.mismatches = reply.mismatches or {}
        return reply
    end

    -- Show the first caption; the viewer doesn't redraw by itself.
    local first = placed[1].cue
    for _, entry in ipairs(placed) do
        if entry.cue.start < first.start then first = entry.cue end
    end
    call(timeline, "SetCurrentTimecode", timecode.to_timecode(first.start + 1, rate))

    local track_info = {}
    for n, track in ipairs(tracks) do
        track_info[n] = { index = track.index, name = track.name, captions = track.cues }
    end
    return {
        ok = true,
        mode = "textplus",
        templateName = template.name,
        trackIndex = tracks[1].index,
        trackName = tracks[1].name,
        tracks = track_info,
        requested = #segments,
        placed = plan.planned,
        mismatches = {},
        rolledBack = false,
        shortened = plan.shortened,
        together = plan.together,
        adjusted = adjusted,
        skippedCaptions = plan.skipped,
        fontSwap = fonts:swap(),
        textFit = caption_fit.report(fit),
        untimed = untimed,
    }
end

-- ---------------------------------------------------------------------------
-- Native subtitles
-- ---------------------------------------------------------------------------

local function one_line(text)
    return (tostring(text):gsub("%s+", " "))
end

-- Of the subtitles on a track, count as ours the ones that came from our file:
-- those that begin where it says or carry its text. A shifted one still has the
-- text, and what the user put there has neither.
local function adopt_inserted(session, items)
    local starts, texts, adopted = {}, {}, false
    for _, cue in ipairs(session.cues) do
        starts[cue.start] = true
        if cue.segment then texts[one_line(cue.segment.text)] = true end
    end
    for _, item in ipairs(items) do
        if item.id and (starts[item.start] or texts[one_line(call(item.item, "GetName"))]) then
            session.track.ids[item.id], adopted = true, true
        end
    end
    return adopted
end

-- The track made for an SRT, before or after the user inserted it.
local function find_native_track(timeline, session)
    local index = locate_track(timeline, session.track)
    if index then return index end
    for i = call(timeline, "GetTrackCount", "subtitle") or 0, 1, -1 do
        if call(timeline, "GetTrackName", "subtitle", i) == session.track.name
            and adopt_inserted(session, read_track(timeline, "subtitle", i)) then
            return i
        end
    end
    return nil
end

local function close_native_session(ctx, session, remove_track)
    local timeline = env.timeline_by_id(ctx.project(), session.timeline_id)
    local clean = true
    if remove_track then
        if timeline then find_native_track(timeline, session) end
        clean = timeline ~= nil and roll_back(ctx, timeline, { session.track })
    end
    if session.clip then call(ctx.media_pool(), "DeleteClips", { session.clip }) end
    if session.path then files.remove(session.path) end
    return clean
end

-- What was written to the SRT, whatever the line ends became: fu:OpenFile writes those
-- of Windows there.
local function is_saved(path, text)
    local saved = files.read(path)
    return type(saved) == "string" and saved:gsub("\r\n", "\n") == text
end

local function add_native(ctx, request)
    local timeline, rate = open_timeline(ctx, request.timelineId)
    local _, segments = read_segments(request)
    local plan = caption_plan.plan(segments, {
        rate = rate,
        start_frame = timeline:GetStartFrame(),
        end_frame = timeline:GetEndFrame(),
    })
    if plan.planned == 0 then no_captions_fit(plan) end
    local cues = plan.lanes[1].cues

    -- One SRT at a time. An unused one would only be another clip to pick from.
    if native_session then
        if native_session.timeline_id == call(timeline, "GetUniqueId") then
            local index = find_native_track(timeline, native_session)
            if index and #read_track(timeline, "subtitle", index) == 0 then
                close_native_session(ctx, native_session, true)
            end
        end
        native_session = nil
    end

    local session = { timeline_id = call(timeline, "GetUniqueId"), cues = cues }
    local dir = type(request.srtDir) == "string" and request.srtDir ~= "" and request.srtDir or ctx.mailbox
    local name = "SubtitulosDaVinci " .. os.date("%Y-%m-%d %H-%M-%S")
    session.path = ctx.join(dir, name .. ".srt")

    local ok, err = pcall(function()
        local text = caption_plan.srt(cues, rate)
        local wrote, write_err = files.write(session.path, text)
        if not wrote or not is_saved(session.path, text) then
            fail("insert_failed", "Could not save the subtitle file", write_err or session.path)
        end
        local pool = ctx.media_pool()
        local bin = ctx.autosubs_bin()
        if not bin then fail("insert_failed", "Could not open the AutoSubs bin in the media pool") end
        call(pool, "SetCurrentFolder", bin)
        local clips = call(pool, "ImportMedia", { session.path })
        session.clip = type(clips) == "table" and clips[1] or nil
        if not session.clip then
            fail("insert_failed", "Resolve did not import the subtitle file", session.path)
        end
        session.clip_name = call(session.clip, "GetName") or name
        -- Resolve writes into the highest track that is on, over what it holds,
        -- and inserts nothing at all when there is none.
        session.track = add_track(timeline, "subtitle", M.TRACK_NAME)
        call(timeline, "SetTrackEnable", "subtitle", session.track.index, true)
        if call(timeline, "GetIsTrackEnabled", "subtitle", session.track.index) ~= true then
            fail("track_toggle_failed", "Resolve did not turn on the new subtitle track",
                "subtitle track " .. session.track.index)
        end
        call(pool, "SetSelectedClip", session.clip)
    end)
    if not ok then
        local reply = as_error(err)
        reply.requested, reply.placed, reply.mismatches = #segments, 0, {}
        reply.rolledBack = close_native_session(ctx, session, session.track ~= nil)
        return reply
    end

    native_session = session
    local wanted = {}
    for n, cue in ipairs(cues) do
        wanted[n] = { index = cue.index, start = cue.start, duration = cue.duration }
    end
    return {
        ok = true,
        mode = "native",
        awaitingUser = true,
        clipName = session.clip_name,
        binName = caption_style.BIN_NAME,
        srtPath = session.path,
        timelineId = session.timeline_id,
        trackIndex = session.track.index,
        trackName = session.track.name,
        requested = #segments,
        cues = wanted,
        skippedCaptions = plan.skipped,
        shortened = plan.shortened,
        together = plan.together,
    }
end

-- AddSubtitles. `mode` is "textplus" (default) or "native".
function M.add(ctx, request)
    call(ctx.resolve, "OpenPage", "edit")
    local run = request.mode == "native" and add_native or add_textplus
    local ok, result = pcall(run, ctx, request)
    return ok and result or as_error(result)
end

-- Cues sent back by the app, checked before they are used.
local function requested_cues(request, session)
    if type(request.cues) == "table" and #request.cues > 0 then
        local cues = {}
        for n, cue in ipairs(request.cues) do
            if type(cue) ~= "table" or type(cue.start) ~= "number" or type(cue.duration) ~= "number" then
                fail("insert_failed", "The list of subtitles to check is not valid", "cue " .. n)
            end
            cues[n] = { index = tonumber(cue.index) or n, start = cue.start, duration = cue.duration }
        end
        return cues
    end
    return session and session.cues
end

-- A clip of the app's bin by name.
local function find_clip(ctx, name)
    for _, clip in ipairs(call(ctx.autosubs_bin(), "GetClipList") or {}) do
        if call(clip, "GetName") == name then return clip end
    end
end

-- The insert that waits. A script that was started again doesn't know it any more, but
-- the app sends back what it was told: { timelineId, trackIndex, trackName, clipName,
-- srtPath, cues }.
local function waiting_session(ctx, request)
    if native_session or type(request.trackName) ~= "string" or type(request.timelineId) ~= "string" then
        return native_session
    end
    local path = type(request.srtPath) == "string" and request.srtPath or ""
    native_session = {
        timeline_id = request.timelineId,
        cues = requested_cues(request) or {},
        -- Only a file with the name add_native gives them is ours to delete.
        path = path:match("[/\\]SubtitulosDaVinci %d+%-%d+%-%d+ %d+%-%d+%-%d+%.srt$") and path or nil,
        clip = find_clip(ctx, request.clipName),
        track = { kind = "subtitle", index = tonumber(request.trackIndex) or 0, name = request.trackName, ids = {} },
    }
    return native_session
end

-- Did the user insert the subtitles, and did they land where they belong?
function M.check_native(ctx, request)
    local ok, result = pcall(function()
        local timeline = open_timeline(ctx, request.timelineId)
        local session = waiting_session(ctx, request)
        if session and session.timeline_id ~= call(timeline, "GetUniqueId") then session = nil end
        local index = tonumber(request.trackIndex) or (session and session.track.index)
        local cues = requested_cues(request, session)
        if not index or not cues then
            fail("native_waiting", "There are no subtitles waiting to be inserted")
        end
        if session and session.track.index == index then
            index = find_native_track(timeline, session) or index
            session.track.index = index
        end
        local items = read_track(timeline, "subtitle", index)
        local reply = {
            mode = "native",
            trackIndex = index,
            trackName = call(timeline, "GetTrackName", "subtitle", index),
            requested = #cues,
        }
        if #items == 0 then
            reply.ok, reply.waiting, reply.code, reply.placed = false, true, "native_waiting", 0
            reply.mismatches = {}
            return reply
        end
        local compared = caption_plan.compare(cues, items)
        reply.placed, reply.mismatches, reply.extra = compared.placed, compared.mismatches, compared.extra
        reply.ok = #compared.mismatches == 0 and compared.extra == 0
        if session and session.track.index == index then adopt_inserted(session, items) end
        if not reply.ok then
            reply.code = "insert_mismatch"
            reply.detail = describe_mismatches(compared.mismatches)
        end
        return reply
    end)
    return ok and result or as_error(result)
end

-- Give up on, or undo, the last native insert: its track, its clip in the media
-- pool and its file.
function M.cancel_native(ctx, request)
    local ok, result = pcall(function()
        local session = waiting_session(ctx, request)
        if not session then return { ok = true, rolledBack = false } end
        native_session = nil
        return { ok = true, rolledBack = close_native_session(ctx, session, true) }
    end)
    return ok and result or as_error(result)
end

return M
