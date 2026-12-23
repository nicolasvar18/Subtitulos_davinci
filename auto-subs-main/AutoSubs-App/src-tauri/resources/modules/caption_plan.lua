-- Where each caption goes, worked out before anything touches the timeline.
--
-- Pure functions, no Resolve calls: they turn transcript times into absolute
-- frames, see that nothing overlaps on a track, build the SRT for Resolve's timecode
-- import, and compare what ended up on a track with the plan.
--
---@diagnostic disable: undefined-global
local timecode = AutoSubs_require("timecode")

local M = {}

local function is_time(value)
    return type(value) == "number" and value == value and math.abs(value) < math.huge
end

local function is_blank(text)
    return type(text) ~= "string" or text:match("^%s*$") ~= nil
end

-- Nobody reads a caption in less than this many seconds.
local SHORTEST_READ = 0.5
-- An overlap of so many frames is only rounding.
local ROUNDING = 2

-- Two captions as one, the second below the first.
local function joined(a, b)
    local words
    if type(a.words) == "table" and type(b.words) == "table" then
        words = {}
        for _, list in ipairs({ a.words, b.words }) do
            for _, word in ipairs(list) do words[#words + 1] = word end
        end
    end
    return { text = a.text .. "\n" .. b.text, words = words, speaker_id = a.speaker_id, asr = a.asr }
end

-- The captions of one track with no overlaps: Resolve drops a clip whose slot is taken
-- without saying so. An overlap ends the earlier caption where the next one starts. When
-- that leaves no time to read it, as with two people who speak at once, both are shown
-- together. Returns the captions, how many were cut and how many joined the one before.
local function without_overlaps(cues, min_duration, readable)
    table.sort(cues, function(a, b)
        if a.start ~= b.start then return a.start < b.start end
        return a.index < b.index
    end)
    local kept, shortened, together = {}, 0, 0
    for _, cue in ipairs(cues) do
        local last = kept[#kept]
        local over = last and last.start + last.duration - cue.start or 0
        local left = last and cue.start - last.start
        if over <= 0 then
            kept[#kept + 1] = cue
        elseif left >= min_duration and (left >= readable or over <= ROUNDING) then
            last.duration = left
            if over > ROUNDING then shortened = shortened + 1 end
            kept[#kept + 1] = cue
        else
            last.duration = math.max(last.duration, left + cue.duration)
            last.segment = joined(last.segment, cue.segment)
            together = together + 1
        end
    end
    return kept, shortened, together
end

--[[
    Plan every caption of a transcript.

    opts:
      rate         - timecode.rate of the timeline
      start_frame  - the timeline's first frame (absolute)
      end_frame    - the frame after its last one; captions are cut there
      min_duration - shortest duration the caption clip can have, in frames
      lane_of      - optional function(segment) naming the track a caption
                     belongs to; captions with the same name share one

    Returns { lanes, planned, shortened, together, skipped }:
      lanes     - in order of first use, each { key, cues } where a cue is
                  { index, start, duration, segment } in absolute frames
      planned   - captions of the transcript that are in them
      shortened - captions that end earlier because the next one starts
      together  - captions shown with the one before
      skipped   - { index, reason }, reason "times" | "empty" | "outside"
]]
function M.plan(segments, opts)
    local rate, first, stop = opts.rate, opts.start_frame, opts.end_frame
    local min_duration = math.max(1, opts.min_duration or 1)
    local order, by_key, skipped = {}, {}, {}
    local planned, shortened, together = 0, 0, 0

    for index, segment in ipairs(segments) do
        local from, to = segment["start"], segment["end"]
        local reason
        if not is_time(from) or not is_time(to) then
            reason = "times"
        elseif is_blank(segment.text) then
            reason = "empty"
        else
            local start_frame = first + timecode.to_frames(from, rate)
            local end_frame = math.max(first + timecode.to_frames(to, rate), start_frame + min_duration)
            if end_frame <= first or (stop and start_frame >= stop) then
                reason = "outside"
            else
                start_frame = math.max(start_frame, first)
                if stop then end_frame = math.min(end_frame, stop) end
                local key = opts.lane_of and opts.lane_of(segment) or ""
                if not by_key[key] then
                    by_key[key] = {}
                    order[#order + 1] = key
                end
                table.insert(by_key[key], {
                    index = index,
                    start = start_frame,
                    duration = math.max(end_frame - start_frame, min_duration),
                    segment = segment,
                })
                planned = planned + 1
            end
        end
        if reason then
            skipped[#skipped + 1] = { index = index, reason = reason }
        end
    end

    local readable = timecode.to_frames(SHORTEST_READ, rate)
    local lanes = {}
    for n, key in ipairs(order) do
        local kept, cut, with_others = without_overlaps(by_key[key], min_duration, readable)
        lanes[n] = { key = key, cues = kept }
        shortened, together = shortened + cut, together + with_others
    end
    return { lanes = lanes, planned = planned, shortened = shortened, together = together, skipped = skipped }
end

-- ---------------------------------------------------------------------------
-- Text+ clips: source frames of the template
-- ---------------------------------------------------------------------------

-- A title keeps the frame rate it was made at. Resolve turns the source range
-- [0, endFrame) into floor(endFrame * timeline / template) timeline frames.
local function ceil_div(a, b)
    return math.ceil(a / b - 1e-9)
end

-- The endFrame that gives `duration` timeline frames, and the duration it really
-- gives. Several values work when the template is faster than the timeline; the
-- middle one is furthest from a rounding edge. A slower template can't reach
-- every duration, and then the longest shorter one is used so that the clip
-- never runs into the next.
function M.source_range(duration, timeline_rate, template_rate)
    local a = template_rate.num * timeline_rate.den
    local b = template_rate.den * timeline_rate.num
    local low = ceil_div(duration * a, b)
    local high = ceil_div((duration + 1) * a, b) - 1
    if low <= high then
        return math.floor((low + high) / 2), duration
    end
    local end_frame = math.max(1, high)
    return end_frame, math.floor(end_frame * b / a + 1e-9)
end

-- Shortest clip the template can make on this timeline.
function M.min_duration(timeline_rate, template_rate)
    local _, reached = M.source_range(1, timeline_rate, template_rate)
    return math.max(1, reached)
end

-- ---------------------------------------------------------------------------
-- SRT for "Insert Selected Subtitles to... > Timeline Using Timecode"
-- ---------------------------------------------------------------------------

-- Resolve reads SRT times as real time from 00:00:00:00, drop frame or not, and
-- keeps the frame they fall in. Aiming 0.3 frames into the frame survives the
-- rounding to milliseconds at every rate.
function M.srt_ms(frame, rate)
    return math.floor((frame + 0.3) * 1000 * rate.den / rate.num + 0.5)
end

function M.srt_time(ms)
    local s = math.floor(ms / 1000)
    return string.format("%02d:%02d:%02d,%03d", math.floor(s / 3600), math.floor(s / 60) % 60, s % 60, ms % 1000)
end

-- A blank line ends an SRT block and "-->" marks its times, so neither may come
-- from the text.
local function srt_text(text)
    local lines = {}
    for line in (text:gsub("\r\n?", "\n") .. "\n"):gmatch("(.-)\n") do
        line = line:gsub("%-%->", "->"):match("^%s*(.-)%s*$")
        if line ~= "" then lines[#lines + 1] = line end
    end
    return table.concat(lines, "\n")
end

function M.srt(cues, rate)
    local blocks = {}
    for n, cue in ipairs(cues) do
        blocks[n] = table.concat({
            tostring(n),
            M.srt_time(M.srt_ms(cue.start, rate)) .. " --> "
                .. M.srt_time(M.srt_ms(cue.start + cue.duration, rate)),
            srt_text(cue.segment.text),
        }, "\n") .. "\n"
    end
    return table.concat(blocks, "\n")
end

-- ---------------------------------------------------------------------------
-- Read-back
-- ---------------------------------------------------------------------------

--[[
    Compare planned cues with what a track holds.

    `items` are { start, duration, ... } as read from the timeline. Returns:
      placed     - cues with an item on their exact frame and duration
      mismatches - { index, wantStart, gotStart, wantDuration, gotDuration };
                   the got fields are missing when the caption isn't there
      item_of    - cue -> its item, exact or not
      extra      - items no cue asked for
]]
function M.compare(cues, items)
    local by_start = {}
    for _, item in ipairs(items) do
        by_start[item.start] = by_start[item.start] or {}
        table.insert(by_start[item.start], item)
    end

    local item_of, lost, placed = {}, {}, 0
    for _, cue in ipairs(cues) do
        local there = by_start[cue.start]
        if there and #there > 0 then
            item_of[cue] = table.remove(there, 1)
        else
            lost[#lost + 1] = cue
        end
    end

    -- Pair what is left in order, so a shifted caption is reported with the
    -- frame it did land on.
    local left = {}
    for _, item in ipairs(items) do
        local there = by_start[item.start]
        for n = #there, 1, -1 do
            if there[n] == item then
                left[#left + 1] = item
                table.remove(there, n)
                break
            end
        end
    end
    table.sort(left, function(x, y) return x.start < y.start end)
    for n, cue in ipairs(lost) do
        item_of[cue] = left[n]
    end

    local mismatches = {}
    for _, cue in ipairs(cues) do
        local item = item_of[cue]
        if item and item.start == cue.start and item.duration == cue.duration then
            placed = placed + 1
        else
            mismatches[#mismatches + 1] = {
                index = cue.index,
                wantStart = cue.start,
                gotStart = item and item.start or nil,
                wantDuration = cue.duration,
                gotDuration = item and item.duration or nil,
            }
        end
    end
    return {
        placed = placed,
        mismatches = mismatches,
        item_of = item_of,
        extra = math.max(0, #left - #lost),
    }
end

return M
