--[[
AutoSubs timeline probe: measures how the running Resolve version exports audio,
places Text+ captions and imports SRT files, so the bridge relies on measured
behaviour instead of assumptions.

Install and usage: see README.md next to this file. In short:
  npm run timeline-probe -- install      (from SubtitulosDaVinci-App)
  Workspace > Scripts > SubtitulosDaVinci Timeline Probe

  * In any project it only reads: the Lua sandbox, file I/O, the Resolve API
    surface and the current timeline. It writes files only inside its work folder.
  * In a throwaway project whose name starts with "AUTOSUBS PROBE" it also builds
    test timelines and measures audio export, Text+ placement and SRT import.
    That takes two runs: the SRT clips are inserted by hand in between, because
    no safe API call does it. The report lists the steps at the end.
  * Whole frame rates are measured in one project. A fractional rate needs a
    project of its own that says so in its name, like "AUTOSUBS PROBE 29.97 DF".

It never looks up fu.UIManager (the lookup alone opens an upgrade dialog in the
free edition), never uses fusion:Execute (it blocks Fusion's script executor),
and never calls MediaPool.AppendToTimeline with a subtitle clip: that crashed
Resolve 21.0.3 Free and 21.1.2 Studio (samuelgursky/davinci-resolve-mcp#335).
]]
---@diagnostic disable: undefined-global

local PROBE_VERSION = "2"

-- scripts/timeline-probe.js replaces the placeholder with the work folder (UTF-8).
local BAKED_WORK_DIR = [==[__TIMELINE_PROBE_WORK_DIR__]==]
local WORK_DIR_PLACEHOLDER = "__TIMELINE_PROBE_" .. "WORK_DIR__"

local PROJECT_PREFIX = "AUTOSUBS PROBE"
local FIXTURE_BIN = "Probe media"
local PATHS_BIN = "Probe paths"
-- Bin and clips inside SubtitulosDaVinci-App/src-tauri/resources/caption-bin.drb.
local CAPTION_BIN = "AutoSubs"
local BASIC_TEMPLATE = "Basic Template"
local MACRO_TEMPLATE_PREFIX = "AutoSubs Caption"
local GLYPH_TRACK_NAME = "Probe glyphs"
local MACRO_TRACK_NAME = "Probe macro"

local RENDER_TIMEOUT_S = 180
local FIXTURE_SECONDS = 12
local BEEP_ONSETS_S = { 1.000, 2.500, 4.000, 6.250, 9.000 }
local AUDIO_RECORD_OFFSET = 48 -- frames after the timeline start where TA's clips begin
local FILL_COPIES = 13         -- 13 x 12 s of audio, so cues up to ~150 s fall inside

-- UTF-8 written as byte escapes so the file's own encoding never matters.
local SAMPLE_TEXTS = {
    "Hola \195\177and\195\186, \194\191qu\195\169 tal? \195\129\195\169",                          -- es
    "\230\151\165\230\156\172\232\170\158\227\129\174\227\131\134\227\130\185\227\131\136",          -- ja
    "\208\159\209\128\208\184\208\178\208\181\209\130, \208\188\208\184\209\128",                    -- ru
    "\217\133\216\177\216\173\216\168\216\167 \216\168\216\167\217\132\216\185\216\167\217\132\217\133", -- ar
    "\206\149\206\187\206\187\206\183\206\189\206\185\206\186\206\172 \206\186\206\181\206\175\206\188\206\181\206\189\206\191", -- el
    "\228\184\173\230\150\135\230\181\139\232\175\149\229\173\151\229\185\149",                      -- zh
    "\237\149\156\234\181\173\236\150\180 \237\133\140\236\138\164\237\138\184",                     -- ko
    "\215\169\215\156\215\149\215\157 \215\162\215\149\215\156\215\157",                             -- he
    "\224\184\151\224\184\148\224\184\170\224\184\173\224\184\154\224\184\160\224\184\178\224\184\169\224\184\178\224\185\132\224\184\151\224\184\162", -- th
    "Emoji \240\159\142\172",
}
local SPECIAL_DIRS = {
    "con espacios y tildes \195\177 \195\161 \195\169",
    "\230\151\165\230\156\172\232\170\158 \206\149\206\187\206\187\206\183\206\189\206\185\206\186\206\172 \216\167\217\132\216\185\216\177\216\168\217\138\216\169",
}
local SPECIAL_WAVS = { "beeps copia \195\177.wav", "beeps \230\151\165\230\156\172.wav" }
local RENDER_SPECIAL_DIR = "render \195\177 \230\151\165\230\156\172"
-- Same bytes as scripts/timeline-probe.js writes to fixtures/external_utf8.txt.
local EXTERNAL_TEXT = "PROBE-EXTERNAL \195\177 \195\161 \230\151\165\230\156\172\232\170\158 "
    .. "\208\159\209\128\208\184\208\178\208\181\209\130 \216\167\217\132\216\185\216\177\216\168\217\138\216\169\n"
    .. "LINE2\n"

-- A timeline takes a whole rate in any project, but a fractional one only when it is the
-- project's own (measured in 21.0.4.5), so each project builds the timelines it can have.
-- TA, for the audio export, has the project's rate.
--
-- `srt` timelines get one hand-inserted SRT each. Their subtitle tracks differ to
-- see where Resolve puts the captions: no track yet, one empty track, and two
-- empty tracks with the first one locked.
local CONFIGS = {
    { id = "T1", label = "23.976 NDF 01h", fps = "23.976", drop = false, start_tc = "01:00:00:00",
        srt = "classify", subtitle_tracks = 0 },
    { id = "T2", label = "29.97 DF 01h", fps = "29.97", drop = true, start_tc = "01:00:00;00",
        srt = "classify", subtitle_tracks = 1 },
    { id = "T3", label = "29.97 NDF 01h", fps = "29.97", drop = false, start_tc = "01:00:00:00" },
    { id = "T4", label = "25 00h", fps = "25", drop = false, start_tc = "00:00:00:00",
        srt = "rounding", subtitle_tracks = 2, lock_first_subtitle_track = true },
    { id = "T5", label = "24 01h", fps = "24", drop = false, start_tc = "01:00:00:00" },
    { id = "T6", label = "30 00h", fps = "30", drop = false, start_tc = "00:00:00:00" },
    { id = "T7", label = "50 00h", fps = "50", drop = false, start_tc = "00:00:00:00" },
    { id = "T8", label = "59.94 DF 01h", fps = "59.94", drop = true, start_tc = "01:00:00;00" },
    { id = "T9", label = "60 00h", fps = "60", drop = false, start_tc = "00:00:00:00" },
    { id = "T10", label = "59.94 NDF 01h", fps = "59.94", drop = false, start_tc = "01:00:00:00" },
    { id = "TA", label = "audio 01h", audio = true },
    { id = "TT", label = "textplus 25 00h", fps = "25", drop = false, start_tc = "00:00:00:00" },
}

---------------------------------------------------------------------------
-- Pure helpers (no Resolve access). SubtitulosDaVinci-App/tests/timeline_probe_test.lua
-- loads these.
---------------------------------------------------------------------------

local H = {}

function H.round_half_up(x)
    return math.floor(x + 0.5)
end

local NTSC_RATES = {
    { nominal = 24, value = 23.976 },
    { nominal = 30, value = 29.97 },
    { nominal = 48, value = 47.952 },
    { nominal = 60, value = 59.94 },
    { nominal = 96, value = 95.904 },
    { nominal = 120, value = 119.88 },
}

-- Resolve reports frame rates as strings ("23.976", "29.97 DF", "25").
-- Returns { num, den, nominal } with exact NTSC ratios, or nil.
function H.parse_fps(text)
    local value = tonumber(tostring(text or ""):match("^%s*(%d+%.?%d*)"))
    if not value or value <= 0 then
        return nil
    end
    for _, rate in ipairs(NTSC_RATES) do
        if math.abs(value - rate.value) < 0.01 then
            return { num = rate.nominal * 1000, den = 1001, nominal = rate.nominal }
        end
    end
    local whole = H.round_half_up(value)
    if math.abs(value - whole) < 1e-6 then
        return { num = whole, den = 1, nominal = whole }
    end
    return nil
end

function H.fps_text(fps)
    if not fps then
        return "unknown"
    end
    return fps.num .. "/" .. fps.den
end

function H.same_fps(a, b)
    return a ~= nil and b ~= nil and a.num == b.num and a.den == b.den
end

-- Frame index for an integer number of milliseconds since frame 0.
-- mode "round" rounds half up, "floor" truncates.
function H.ms_to_frame(ms, fps, mode)
    local numer = ms * fps.num
    local denom = 1000 * fps.den
    if mode == "floor" then
        return math.floor(numer / denom)
    end
    return math.floor((2 * numer + denom) / (2 * denom))
end

-- Time of a (possibly fractional) frame position, in milliseconds.
function H.frame_to_ms(frame, fps)
    return frame * 1000 * fps.den / fps.num
end

function H.drop_per_minute(nominal)
    return H.round_half_up(nominal / 15)
end

function H.label_to_frame(h, m, s, f, nominal, drop)
    local frames = ((h * 60 + m) * 60 + s) * nominal + f
    if drop then
        local minutes = h * 60 + m
        frames = frames - H.drop_per_minute(nominal) * (minutes - math.floor(minutes / 10))
    end
    return frames
end

function H.parse_timecode(text)
    local h, m, s, sep, f = tostring(text or ""):match("^%s*(%d+):(%d+):(%d+)([:;%.,])(%d+)%s*$")
    if not h then
        return nil
    end
    return tonumber(h), tonumber(m), tonumber(s), tonumber(f), sep
end

function H.timecode_to_frame(text, nominal, drop)
    local h, m, s, f = H.parse_timecode(text)
    if not h then
        return nil
    end
    return H.label_to_frame(h, m, s, f, nominal, drop)
end

function H.frame_to_timecode(frame, nominal, drop)
    local sep = ":"
    if drop then
        sep = ";"
        local d = H.drop_per_minute(nominal)
        local per_ten = nominal * 600 - d * 9
        local per_one = nominal * 60 - d
        local tens = math.floor(frame / per_ten)
        local rest = frame % per_ten
        frame = frame + d * 9 * tens
        if rest > d then
            frame = frame + d * math.floor((rest - d) / per_one)
        end
    end
    local total = math.floor(frame / nominal)
    return string.format("%02d:%02d:%02d%s%02d", math.floor(total / 3600),
        math.floor(total / 60) % 60, total % 60, sep, frame % nominal)
end

function H.format_srt_time(ms)
    ms = math.floor(ms + 0.5)
    return string.format("%02d:%02d:%02d,%03d", math.floor(ms / 3600000),
        math.floor(ms / 60000) % 60, math.floor(ms / 1000) % 60, ms % 1000)
end

-- Cue plan for one calibration timeline. Each cue starts `frac` of a frame
-- into its target frame, counting real elapsed time from frame 0 of the
-- timecode clock. "classify" cues sit at 0.3 of a frame, where rounding and
-- truncation agree, so only the time model decides where they land.
-- "rounding" cues sit at several fractions to tell rounding from truncation.
function H.srt_cue_plan(kind, start_frame, fps)
    local spec
    if kind == "rounding" then
        spec = { { 25, 0.2, 20 }, { 50, 0.8, 20 }, { 75, 0.5, 20 }, { 100, 0.0, 20 },
            { 125, 0.975, 20 }, { 150, 0.5, 20 }, { 175, 0.5, 1 } }
    else
        spec = { { 48, 0.3, 24 }, { 241, 0.3, 24 }, { 1439, 0.3, 24 }, { 1770, 0.3, 24 },
            { 1800, 0.3, 24 }, { 1830, 0.3, 24 }, { 3597, 0.3, 24 } }
    end
    local cues = {}
    for i, item in ipairs(spec) do
        local rel, frac, dur = item[1], item[2], item[3]
        local target = start_frame + rel
        local cue = {
            index = i,
            tag = string.format("C%02d", i),
            rel = rel,
            frac = frac,
            dur = dur,
            target = target,
            start_ms = H.round_half_up(H.frame_to_ms(target + frac, fps)),
            end_ms = H.round_half_up(H.frame_to_ms(target + dur + frac, fps)),
        }
        cue.text = cue.tag .. " " .. SAMPLE_TEXTS[(i - 1) % #SAMPLE_TEXTS + 1]
        cues[i] = cue
    end
    return cues
end

function H.srt_document(cues, with_bom)
    local lines = {}
    for _, cue in ipairs(cues) do
        lines[#lines + 1] = tostring(cue.index)
        lines[#lines + 1] = H.format_srt_time(cue.start_ms) .. " --> " .. H.format_srt_time(cue.end_ms)
        lines[#lines + 1] = cue.text
        lines[#lines + 1] = ""
    end
    local text = table.concat(lines, "\n")
    if with_bom then
        text = "\239\187\191" .. text
    end
    return text
end

-- Frame an SRT time would land on under each candidate rule.
--   real_*      SRT time is real time since 00:00:00:00 (frames are real counts)
--   label_*     SRT time is read as a timecode label (DF rules if the timeline is DF)
--   label_ndf_* label read with non-drop arithmetic on a DF timeline
--   relative_*  SRT 00:00:00,000 is the timeline start
function H.predict_cue_frame(ms, fps, start_frame, drop)
    local p = {}
    p.real_round = H.ms_to_frame(ms, fps, "round")
    p.real_floor = H.ms_to_frame(ms, fps, "floor")
    local h = math.floor(ms / 3600000)
    local m = math.floor(ms / 60000) % 60
    local s = math.floor(ms / 1000) % 60
    local sub = ms % 1000
    local ff_floor = math.floor(sub * fps.nominal / 1000)
    local ff_round = math.floor((sub * fps.nominal + 500) / 1000)
    p.label_floor = H.label_to_frame(h, m, s, ff_floor, fps.nominal, drop)
    p.label_round = H.label_to_frame(h, m, s, ff_round, fps.nominal, drop)
    if drop then
        p.label_ndf_floor = H.label_to_frame(h, m, s, ff_floor, fps.nominal, false)
        p.label_ndf_round = H.label_to_frame(h, m, s, ff_round, fps.nominal, false)
    end
    p.relative_round = start_frame + p.real_round
    p.relative_floor = start_frame + p.real_floor
    return p
end

-- pairs_list[i] = { measured = frame or nil, predicted = { rule = frame } }
function H.score_rules(pairs_list)
    local scores = {}
    for _, pair in ipairs(pairs_list) do
        if pair.measured ~= nil then
            for rule, frame in pairs(pair.predicted) do
                local score = scores[rule] or { n = 0, exact = 0, within1 = 0, max_abs = 0 }
                local d = math.abs(pair.measured - frame)
                score.n = score.n + 1
                if d == 0 then score.exact = score.exact + 1 end
                if d <= 1 then score.within1 = score.within1 + 1 end
                if d > score.max_abs then score.max_abs = d end
                scores[rule] = score
            end
        end
    end
    local ranked = {}
    for rule, score in pairs(scores) do
        ranked[#ranked + 1] = { rule = rule, score = score }
    end
    table.sort(ranked, function(a, b)
        if a.score.exact ~= b.score.exact then return a.score.exact > b.score.exact end
        if a.score.within1 ~= b.score.within1 then return a.score.within1 > b.score.within1 end
        if a.score.max_abs ~= b.score.max_abs then return a.score.max_abs < b.score.max_abs end
        return a.rule < b.rule
    end)
    return ranked
end

-- Every rule tied with the best one; ties are common by design (for example
-- real_round and real_floor on cues placed at 0.3 of a frame).
function H.best_rules(ranked)
    local best = {}
    local top = ranked[1]
    if top then
        for _, r in ipairs(ranked) do
            if r.score.exact == top.score.exact and r.score.within1 == top.score.within1
                and r.score.max_abs == top.score.max_abs then
                best[#best + 1] = r.rule
            end
        end
    end
    return best
end

-- Text+ clips placed on each test timeline (rel = frames after the start).
function H.textplus_plan(fps)
    local function sec(x)
        return H.round_half_up(x * fps.num / fps.den)
    end
    local short = sec(0.83)
    return {
        { rel = 0, dur = 1 },                        -- first frame of the timeline
        { rel = 48, dur = 2 },
        { rel = 100, dur = 20 },
        { rel = 122, dur = 21 },                     -- 2-frame gap after the previous clip
        { rel = 143, dur = short },                  -- butts against the previous clip
        { rel = 143 + short + 12, dur = sec(7) },
        { rel = sec(60) - 1, dur = 3 },              -- crosses the first minute (DF labels skip there)
        { rel = sec(600), dur = 24, beyond_end = true }, -- past the end of every test timeline
    }
end

-- Durations each candidate rule predicts for a clipInfo with startFrame 0 and
-- endFrame = end_frame, for a template whose clip FPS may differ. In 21.0.4.5 it is
-- scaled_floor.
function H.duration_rules(end_frame, tl_fps, tpl_fps)
    local rules = { exclusive = end_frame, inclusive = end_frame + 1 }
    if tpl_fps then
        local up, down = tl_fps.num * tpl_fps.den, tl_fps.den * tpl_fps.num
        rules.scaled_floor = math.floor(end_frame * up / down)
        rules.scaled_round = H.round_half_up(end_frame * up / down)
        rules.scaled_inclusive = H.round_half_up((end_frame + 1) * up / down)
    end
    return rules
end

-- The endFrame AutoSubs asks for: the last template frame that still gives `duration`
-- timeline frames, or the closest shorter one when the template is too slow for it.
function H.end_frame_for(duration, tl_fps, tpl_fps)
    local up, down = tl_fps.num * tpl_fps.den, tl_fps.den * tpl_fps.num
    return math.max(1, math.ceil((duration + 1) * down / up) - 1)
end

function H.matching_rules(value, rules)
    local names = {}
    for name, predicted in pairs(rules) do
        if predicted == value then
            names[#names + 1] = name
        end
    end
    table.sort(names)
    return table.concat(names, ",")
end

-- ReadLine has returned lines with and without their endings across
-- versions; rebuild the text either way and say which it was.
function H.join_read_lines(lines)
    for _, line in ipairs(lines) do
        if line:sub(-1) == "\n" then
            return table.concat(lines), true
        end
    end
    return table.concat(lines, "\n"), false
end

function H.strip_eol(text)
    return (tostring(text):gsub("\r?\n$", ""))
end

function H.normalize_eol(text)
    return (tostring(text):gsub("\r\n", "\n"))
end

local function sorted_keys(t)
    local keys = {}
    for k in pairs(t) do
        keys[#keys + 1] = k
    end
    table.sort(keys, function(a, b)
        local ta, tb = type(a), type(b)
        if ta == tb and (ta == "number" or ta == "string") then
            return a < b
        end
        if ta ~= tb then
            return ta < tb
        end
        return tostring(a) < tostring(b)
    end)
    return keys
end
H.sorted_keys = sorted_keys

-- Compact one-line description of any value, for the report.
function H.describe(value, depth)
    depth = depth or 0
    local kind = type(value)
    if kind == "string" then
        local shown = value
        if #shown > 300 then
            shown = shown:sub(1, 300) .. "...(" .. #value .. " bytes)"
        end
        return '"' .. shown .. '"'
    elseif kind == "table" then
        if depth >= 4 then
            return "{...}"
        end
        local parts = {}
        local count = 0
        for _, k in ipairs(sorted_keys(value)) do
            count = count + 1
            if count > 60 then
                parts[#parts + 1] = "..."
                break
            end
            parts[#parts + 1] = tostring(k) .. "=" .. H.describe(value[k], depth + 1)
        end
        return "{" .. table.concat(parts, ", ") .. "}"
    end
    return tostring(value)
end

-- Shows line endings and non-ASCII bytes explicitly.
function H.escape_bytes(text, limit)
    text = tostring(text)
    limit = limit or 200
    local shown = text
    local suffix = ""
    if #shown > limit then
        shown = shown:sub(1, limit)
        suffix = "...(" .. #text .. " bytes)"
    end
    shown = shown:gsub("[%c\128-\255]", function(c)
        if c == "\n" then return "\\n" end
        if c == "\r" then return "\\r" end
        if c == "\t" then return "\\t" end
        return string.format("\\x%02X", c:byte())
    end)
    return shown .. suffix
end

-- The results file is read by scripts/timeline-probe.js. Functions, userdata
-- and non-finite numbers become null.
function H.json(value)
    local kind = type(value)
    if kind == "string" then
        return '"' .. value:gsub('[%c"\\]', function(c)
            if c == '"' or c == "\\" then
                return "\\" .. c
            end
            return string.format("\\u%04x", c:byte())
        end) .. '"'
    elseif kind == "number" then
        if value ~= value or value == math.huge or value == -math.huge then
            return "null"
        end
        if value == math.floor(value) and math.abs(value) < 2 ^ 53 then
            return string.format("%.0f", value)
        end
        return string.format("%.17g", value)
    elseif kind == "boolean" then
        return tostring(value)
    elseif kind == "table" then
        local parts, count = {}, 0
        for _ in pairs(value) do
            count = count + 1
        end
        if count > 0 and count == #value then
            for i = 1, count do
                parts[i] = H.json(value[i])
            end
            return "[" .. table.concat(parts, ",") .. "]"
        end
        for _, k in ipairs(sorted_keys(value)) do
            parts[#parts + 1] = H.json(tostring(k)) .. ":" .. H.json(value[k])
        end
        return "{" .. table.concat(parts, ",") .. "}"
    end
    return "null"
end

if rawget(_G, "AUTOSUBS_PROBE_TEST_MODE") then
    H.CONFIGS = CONFIGS
    H.SAMPLE_TEXTS = SAMPLE_TEXTS
    H.EXTERNAL_TEXT = EXTERNAL_TEXT
    H.SPECIAL_DIRS = SPECIAL_DIRS
    H.SPECIAL_WAVS = SPECIAL_WAVS
    H.RENDER_SPECIAL_DIR = RENDER_SPECIAL_DIR
    H.BEEP_ONSETS_S = BEEP_ONSETS_S
    H.GLYPH_TRACK_NAME = GLYPH_TRACK_NAME
    return H
end

---------------------------------------------------------------------------
-- Host objects
---------------------------------------------------------------------------

local bmd_lib = rawget(_G, "bmd")
local fu = rawget(_G, "fu") or rawget(_G, "fusion")
local os_lib = rawget(_G, "os")
local io_lib = rawget(_G, "io")

local resolve = rawget(_G, "resolve")
local RESOLVE_SOURCE = "global resolve"
if resolve == nil and fu ~= nil then
    local ok, fn = pcall(function() return fu.GetResolve end)
    if ok and type(fn) == "function" then
        local called, value = pcall(fn, fu)
        if called and value ~= nil then
            resolve, RESOLVE_SOURCE = value, "fu:GetResolve()"
        end
    end
end
if resolve == nil and type(rawget(_G, "Resolve")) == "function" then
    local ok, value = pcall(rawget(_G, "Resolve"))
    if ok and value ~= nil then
        resolve, RESOLVE_SOURCE = value, "Resolve()"
    end
end
if resolve == nil and bmd_lib ~= nil and type(bmd_lib.scriptapp) == "function" then
    local ok, value = pcall(bmd_lib.scriptapp, "Resolve")
    if ok and value ~= nil then
        resolve, RESOLVE_SOURCE = value, "bmd.scriptapp"
    end
end

local function now_s()
    if os_lib and type(os_lib.time) == "function" then
        local ok, value = pcall(os_lib.time)
        if ok and type(value) == "number" then
            return value
        end
    end
    return 0
end

local function wait_s(seconds)
    if bmd_lib and type(bmd_lib.wait) == "function" then
        pcall(bmd_lib.wait, seconds)
    end
end

local function getenv(name)
    if os_lib and type(os_lib.getenv) == "function" then
        local ok, value = pcall(os_lib.getenv, name)
        if ok then return value end
    end
    return nil
end

local function make_run_id()
    if os_lib and type(os_lib.date) == "function" then
        local ok, value = pcall(os_lib.date, "%Y%m%d-%H%M%S")
        if ok and type(value) == "string" and value ~= "" then
            return value
        end
    end
    local t = now_s()
    if t > 0 then
        return tostring(t)
    end
    return "run"
end

local RUN_ID = make_run_id()

local function detect_platform()
    local jit_lib = rawget(_G, "jit")
    if jit_lib and jit_lib.os then
        if jit_lib.os == "Windows" or jit_lib.os == "OSX" then
            return jit_lib.os
        end
        return "Linux"
    end
    if getenv("WINDIR") then
        return "Windows"
    end
    if bmd_lib and type(bmd_lib.direxists) == "function" and bmd_lib.direxists("/Applications") then
        return "OSX"
    end
    return "Linux"
end

local PLATFORM = detect_platform()
local SEP = PLATFORM == "Windows" and "\\" or "/"

local function join(...)
    return table.concat({ ... }, SEP)
end

local function file_exists(path)
    if bmd_lib and type(bmd_lib.fileexists) == "function" then
        local ok, value = pcall(bmd_lib.fileexists, path)
        if ok then return value == true end
    end
    return nil
end

local function dir_exists(path)
    if bmd_lib and type(bmd_lib.direxists) == "function" then
        local ok, value = pcall(bmd_lib.direxists, path)
        if ok then return value == true end
    end
    return nil
end

-- The folder scripts/timeline-probe.js creates, rebuilt from the environment.
local function env_work_dir()
    if PLATFORM == "Windows" then
        local data = getenv("LOCALAPPDATA")
        return data and (data .. "\\com.subtitulosdavinci\\timeline-probe") or nil
    end
    local home = getenv("HOME")
    if not home then
        return nil
    end
    if PLATFORM == "OSX" then
        return home .. "/Library/Application Support/com.subtitulosdavinci/timeline-probe"
    end
    return (getenv("XDG_DATA_HOME") or (home .. "/.local/share")) .. "/com.subtitulosdavinci/timeline-probe"
end

local WORK_DIR_SOURCE = "environment"
local WORK_DIR = env_work_dir()
if BAKED_WORK_DIR ~= WORK_DIR_PLACEHOLDER and BAKED_WORK_DIR ~= "" then
    WORK_DIR = BAKED_WORK_DIR
    WORK_DIR_SOURCE = "installer"
end

-- Calls obj:method(...) without ever raising. Returns ok, first result.
local function call(obj, method, ...)
    if obj == nil then
        return false, "object is nil"
    end
    local found, fn = pcall(function() return obj[method] end)
    if not found then
        return false, "lookup failed: " .. tostring(fn)
    end
    if type(fn) ~= "function" then
        return false, "missing method " .. method
    end
    local ok, value = pcall(fn, obj, ...)
    if not ok then
        return false, tostring(value)
    end
    return true, value
end

-- Result of obj:method(...), or nil if the call failed.
local function get(obj, method, ...)
    local ok, value = call(obj, method, ...)
    if ok then
        return value
    end
    return nil
end

-- Result of obj:method(...), or "error: ..." text. For the report.
local function outcome(obj, method, ...)
    local ok, value = call(obj, method, ...)
    if ok then
        return value
    end
    return "error: " .. tostring(value)
end

local function list_of(value)
    if type(value) == "table" then
        return value
    end
    return {}
end

-- A placed TimelineItem answers GetStart; a dead handle returns no value.
local function is_live_item(item)
    if item == nil then
        return false
    end
    local ok, value = pcall(function() return item:GetStart() end)
    return ok and value ~= nil
end

local FILE_MODE_READ = rawget(_G, "FILE_MODE_READ") or 1
local FILE_MODE_WRITE = rawget(_G, "FILE_MODE_WRITE") or 2

-- One WriteLine call with the whole text, so WriteLine adds one line ending.
local function write_file_fu(path, text)
    if fu == nil then
        return false, "no fusion object"
    end
    local opened, file = call(fu, "OpenFile", path, FILE_MODE_WRITE)
    if not opened then
        return false, file
    end
    if not file then
        return false, "fu:OpenFile returned nil"
    end
    local ok, err = pcall(function() file:WriteLine(text) end)
    pcall(function() file:Close() end)
    if not ok then
        return false, "WriteLine failed: " .. tostring(err)
    end
    return true
end

-- Returns the raw ReadLine results, or nil and an error.
local function read_lines_fu(path)
    if fu == nil then
        return nil, "no fusion object"
    end
    local opened, file = call(fu, "OpenFile", path, FILE_MODE_READ)
    if not opened then
        return nil, file
    end
    if not file then
        return nil, "fu:OpenFile returned nil"
    end
    local lines = {}
    local empty_run = 0
    while #lines < 200000 do
        local ok, line = pcall(function() return file:ReadLine() end)
        if not ok or type(line) ~= "string" then
            break
        end
        if line == "" then
            empty_run = empty_run + 1
            if empty_run > 64 then
                break
            end
        else
            empty_run = 0
        end
        lines[#lines + 1] = line
    end
    pcall(function() file:Close() end)
    return lines
end

local function read_text_fu(path)
    local lines, err = read_lines_fu(path)
    if not lines then
        return nil, err
    end
    local text, with_endings = H.join_read_lines(lines)
    return text, { lines = lines, with_endings = with_endings }
end

local function file_size_fu(path)
    local opened, file = call(fu, "OpenFile", path, FILE_MODE_READ)
    if not opened or not file then
        return nil
    end
    local ok, size = pcall(function() return file:GetFileSize() end)
    pcall(function() file:Close() end)
    if ok then
        return tonumber(size)
    end
    return nil
end

local function write_file_io(path, text)
    if not io_lib or type(io_lib.open) ~= "function" then
        return false, "io is not available"
    end
    local ok, file, err = pcall(io_lib.open, path, "wb")
    if not ok or not file then
        return false, tostring(err or file)
    end
    file:write(text, "\n")
    file:close()
    return true
end

local function read_file_io(path)
    if not io_lib or type(io_lib.open) ~= "function" then
        return nil, "io is not available"
    end
    local ok, file = pcall(io_lib.open, path, "rb")
    if not ok or not file then
        return nil, "io.open failed"
    end
    local text = file:read("*a")
    file:close()
    return text
end

-- Writes with whatever works on this version: fu:OpenFile, else io.
local function write_file(path, text)
    local ok, err = write_file_fu(path, text)
    if ok then
        return true, "fu:OpenFile"
    end
    local ok_io, err_io = write_file_io(path, text)
    if ok_io then
        return true, "io.open"
    end
    return false, tostring(err) .. " / " .. tostring(err_io)
end

-- bmd.direxists may be missing; fall back to writing a probe file.
local function usable_dir(path)
    if not path then
        return false
    end
    local exists = dir_exists(path)
    if exists ~= nil then
        return exists
    end
    return (write_file(path .. SEP .. ".write_probe", "probe"))
end

---------------------------------------------------------------------------
-- Report
---------------------------------------------------------------------------

local Report = {
    lines = {},
    results = {},
    actions = {},
    data = {},
    path = nil,
}

local function emit(text)
    text = tostring(text)
    print(text)
    Report.lines[#Report.lines + 1] = text
end

local function heading(title)
    emit("")
    emit("== " .. title)
end

local function kv(key, value)
    local shown = value
    if type(value) ~= "string" then
        shown = H.describe(value)
    end
    emit(string.format("  %-40s %s", tostring(key), shown))
end

-- One line per key, for long dictionaries such as settings snapshots.
local function dump(label, t)
    if type(t) ~= "table" then
        kv(label, t)
        return
    end
    emit("  " .. label .. ":")
    for _, k in ipairs(sorted_keys(t)) do
        local v = t[k]
        local shown = type(v) == "string" and H.escape_bytes(v, 160) or H.describe(v)
        emit(string.format("    %-44s %s", tostring(k), shown))
    end
end

local function result(id, status, detail)
    Report.results[#Report.results + 1] = { id = id, status = status, detail = detail or "" }
    emit(string.format("  [%s] %s%s", status, id, (detail and detail ~= "") and (" :: " .. detail) or ""))
end

-- A step only the user can do, in Spanish and English.
local function action(es, en)
    for _, existing in ipairs(Report.actions) do
        if existing.en == en then
            return
        end
    end
    Report.actions[#Report.actions + 1] = { es = es, en = en }
end

local function flush()
    if Report.path then
        write_file(Report.path, table.concat(Report.lines, "\n"))
    end
end

-- Printed and saved before a call that might take Resolve down.
local function step(name)
    emit("  -> " .. name)
    flush()
end

local function record(key, value)
    Report.data[key] = value
end

---------------------------------------------------------------------------
-- Shared state
---------------------------------------------------------------------------

local S = {
    major = nil,
    minor = nil,
    patch = nil,
    product = nil,
    edition = nil,
    project_manager = nil,
    project = nil,
    media_pool = nil,
    has_location = false, -- whether this run gave the project a render location
}

local function project_name()
    return get(S.project, "GetName")
end

local function is_throwaway_project()
    local name = project_name()
    return type(name) == "string" and name:upper():sub(1, #PROJECT_PREFIX) == PROJECT_PREFIX
end

-- Re-checked before every change, in case the project was switched mid-run.
local function guard_throwaway()
    local current = get(S.project_manager, "GetCurrentProject")
    if current then
        S.project = current
        S.media_pool = get(current, "GetMediaPool") or S.media_pool
    end
    if not is_throwaway_project() then
        error("the current project is no longer a " .. PROJECT_PREFIX .. " project; stopping before any change")
    end
end

local function timeline_fps(tl)
    local text = get(tl, "GetSetting", "timelineFrameRate")
    return H.parse_fps(text), text
end

-- The README documents drop frame only as a " DF" suffix on timelineFrameRate.
-- The start timecode separator and the undocumented timelineDropFrameTimecode
-- key (used by AutoSubs) are reported as extra evidence.
local function timeline_drop(tl)
    local rate = get(tl, "GetSetting", "timelineFrameRate")
    local tc = get(tl, "GetStartTimecode")
    local legacy = get(tl, "GetSetting", "timelineDropFrameTimecode")
    local by_rate = type(rate) == "string" and rate:find("DF", 1, true) ~= nil
    local by_tc = type(tc) == "string" and tc:find(";", 1, true) ~= nil
    local by_legacy = legacy == "1" or legacy == 1 or legacy == true
    return by_rate or by_tc or by_legacy, {
        timelineFrameRate = rate, start_timecode = tc, timelineDropFrameTimecode_undocumented = legacy,
    }
end

local function save_project()
    step("ProjectManager:SaveProject")
    local saved = outcome(S.project_manager, "SaveProject")
    result("project.save", saved == true and "PASS" or "WARN", H.describe(saved))
end

local function root_folder()
    return get(S.media_pool, "GetRootFolder")
end

local function find_subfolder(parent, name)
    for _, folder in ipairs(list_of(get(parent, "GetSubFolderList"))) do
        if get(folder, "GetName") == name then
            return folder
        end
    end
    return nil
end

local function ensure_bin(name)
    local root = root_folder()
    local existing = find_subfolder(root, name)
    if existing then
        return existing
    end
    step("MediaPool:AddSubFolder " .. name)
    local folder = get(S.media_pool, "AddSubFolder", root, name)
    result("bin.create " .. name, folder and "PASS" or "FAIL")
    return folder
end

local function clips_in(folder)
    return list_of(get(folder, "GetClipList"))
end

-- Clip names may or may not keep the file extension.
local function clip_named(folder, file_name)
    local bare = file_name:gsub("%.[^%.]+$", "")
    for _, clip in ipairs(clips_in(folder)) do
        local name = get(clip, "GetName")
        if name == file_name or name == bare then
            return clip
        end
    end
    return nil
end

local function find_timeline(name)
    local count = tonumber(get(S.project, "GetTimelineCount")) or 0
    for i = 1, count do
        local tl = get(S.project, "GetTimelineByIndex", i)
        if tl and get(tl, "GetName") == name then
            return tl
        end
    end
    return nil
end

local function set_current_timeline(tl)
    return get(S.project, "SetCurrentTimeline", tl) == true
end

local function items_in_track(tl, track_type, index)
    return list_of(get(tl, "GetItemListInTrack", track_type, index))
end

local function item_info(item)
    return {
        start = get(item, "GetStart"),
        ["end"] = get(item, "GetEnd"),
        duration = get(item, "GetDuration"),
        name = get(item, "GetName"),
    }
end

local function track_count(tl, track_type)
    return tonumber(get(tl, "GetTrackCount", track_type)) or 0
end

-- Every item on every track, as one comparable string.
local function snapshot_items(tl)
    local parts = {}
    for _, track_type in ipairs({ "video", "audio", "subtitle" }) do
        local count = track_count(tl, track_type)
        parts[#parts + 1] = track_type .. "#" .. count
        for index = 1, count do
            for _, item in ipairs(items_in_track(tl, track_type, index)) do
                local info = item_info(item)
                parts[#parts + 1] = string.format("%s%d@%s-%s:%s", track_type:sub(1, 1), index,
                    tostring(info.start), tostring(info["end"]), tostring(info.name))
            end
        end
    end
    return table.concat(parts, "|")
end

local function same_value(a, b)
    return H.describe(a) == H.describe(b)
end

---------------------------------------------------------------------------
-- 1. Environment
---------------------------------------------------------------------------

local function parse_version()
    local version = get(resolve, "GetVersion")
    if type(version) == "table" then
        local base = (version[0] ~= nil and version[3] == nil) and 0 or 1
        S.major = tonumber(version[base])
        S.minor = tonumber(version[base + 1])
        S.patch = tonumber(version[base + 2])
    end
    local text = get(resolve, "GetVersionString")
    if S.major == nil and type(text) == "string" then
        local a, b, c = text:match("^(%d+)%.(%d+)%.?(%d*)")
        S.major, S.minor, S.patch = tonumber(a), tonumber(b), tonumber(c)
    end
    return version, text
end

local function section_environment()
    heading("1. Environment")
    kv("probe version", PROBE_VERSION)
    kv("run id", RUN_ID)
    kv("platform", PLATFORM)
    kv("_VERSION", tostring(rawget(_G, "_VERSION")))
    local jit_lib = rawget(_G, "jit")
    kv("jit.version / arch", jit_lib and (tostring(jit_lib.version) .. " / " .. tostring(jit_lib.arch)) or "nil")
    if resolve == nil then
        result("resolve.object", "FAIL", "no resolve object; start the script from Workspace > Scripts")
        return false
    end
    kv("resolve object from", RESOLVE_SOURCE)
    local product = get(resolve, "GetProductName")
    local version, version_string = parse_version()
    S.product = product
    S.edition = (type(product) == "string" and product:find("Studio", 1, true)) and "Studio" or "Free"
    kv("product", tostring(product))
    kv("edition (from product name)", S.edition)
    kv("GetVersion", version)
    kv("GetVersionString", tostring(version_string))
    record("version", { major = S.major, minor = S.minor, patch = S.patch, text = version_string,
        product = product, edition = S.edition, platform = PLATFORM, run_id = RUN_ID,
        probe = PROBE_VERSION })
    for _, name in ipairs({ "HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "XDG_DATA_HOME", "TMPDIR", "TEMP" }) do
        local value = getenv(name)
        if value then
            kv("env " .. name, H.escape_bytes(value))
        end
    end
    local home = getenv("HOME") or ""
    if PLATFORM == "OSX" then
        if home:find("/Library/Containers/", 1, true) then
            result("macos.app_store_sandbox", "FAIL", "HOME points into an app container: this looks like the Mac App Store edition, which is not supported")
        else
            result("macos.app_store_sandbox", "PASS", "HOME is not inside an app container")
        end
    end
    if fu then
        for _, path in ipairs({ "Scripts:", "UserData:", "Profile:", "Temp:" }) do
            kv("fu:MapPath " .. path, H.escape_bytes(tostring(outcome(fu, "MapPath", path))))
        end
    end
    kv("work dir", H.escape_bytes(tostring(WORK_DIR)) .. " (from " .. WORK_DIR_SOURCE .. ")")
    kv("current page", tostring(outcome(resolve, "GetCurrentPage")))
    return true
end

---------------------------------------------------------------------------
-- 2. Lua sandbox
---------------------------------------------------------------------------

local function member_type(object, name)
    if object == nil then
        return "nil(parent)"
    end
    local ok, value = pcall(function() return object[name] end)
    if not ok then
        return "error"
    end
    return type(value)
end

local function section_sandbox()
    heading("2. Lua sandbox (type checks only; nothing risky is called)")
    local globals = { "io", "os", "require", "package", "ffi", "debug", "load", "loadstring", "loadfile",
        "dofile", "setfenv", "getfenv", "collectgarbage", "unpack", "bit", "jit", "coroutine", "string",
        "table", "math", "bmd", "fu", "fusion", "resolve", "Resolve", "comp", "app" }
    local present, missing = {}, {}
    for _, name in ipairs(globals) do
        if type(rawget(_G, name)) == "nil" then
            missing[#missing + 1] = name
        else
            present[#present + 1] = name .. ":" .. type(rawget(_G, name))
        end
    end
    kv("globals present", table.concat(present, " "))
    kv("globals missing", table.concat(missing, " "))
    local function list_members(label, object, names)
        local parts = {}
        for _, name in ipairs(names) do
            parts[#parts + 1] = name .. "=" .. member_type(object, name)
        end
        kv(label, table.concat(parts, " "))
    end
    list_members("os.*", os_lib, { "execute", "remove", "rename", "getenv", "time", "clock", "date", "tmpname", "exit" })
    list_members("io.*", io_lib, { "open", "popen", "lines", "read", "write" })
    list_members("bmd.*", bmd_lib, { "wait", "fileexists", "direxists", "readfile", "readdir", "readstring",
        "writestring", "createdir", "scriptapp", "openfileexternal", "openurl", "getappname" })
    -- UIManager is deliberately absent from this list.
    list_members("fu methods", fu, { "GetPrefs", "SetPrefs", "SavePrefs", "LoadPrefs", "GetData", "SetData",
        "OpenFile", "MapPath", "RunScript", "Execute", "GetResolve", "GetCurrentComp", "GetAppInfo" })
    local sentinel = member_type(fu, "__AutoSubsNoSuchMember__")
    if sentinel ~= "nil" and sentinel ~= "nil(parent)" then
        result("fu.unknown_member", "WARN", "fu answers for unknown names (" .. sentinel .. "), so the list above proves nothing")
    end
    kv("FILE_MODE_READ / WRITE", tostring(rawget(_G, "FILE_MODE_READ")) .. " / " .. tostring(rawget(_G, "FILE_MODE_WRITE")))
    local load_fn = rawget(_G, "load")
    if type(load_fn) == "function" then
        local ok, chunk = pcall(load_fn, "return 41 + 1")
        local value = ok and type(chunk) == "function" and select(2, pcall(chunk))
        result("lua.load(string)", value == 42 and "PASS" or "FAIL")
    else
        result("lua.load(string)", "FAIL", "load is nil")
    end
    record("sandbox", {
        io = type(io_lib), os_remove = member_type(os_lib, "remove"), os_rename = member_type(os_lib, "rename"),
        loadfile = type(rawget(_G, "loadfile")), require = type(rawget(_G, "require")),
        save_prefs = member_type(fu, "SavePrefs"), open_file = member_type(fu, "OpenFile"),
        readfile = member_type(bmd_lib, "readfile"), readdir = member_type(bmd_lib, "readdir"),
    })
end

---------------------------------------------------------------------------
-- 3. File I/O
---------------------------------------------------------------------------

local function section_file_io()
    heading("3. File I/O")
    local out_dir = join(WORK_DIR or "", "out")
    if not usable_dir(out_dir) then
        result("io.out_dir", "FAIL", "the work folder " .. H.escape_bytes(out_dir) .. " is missing: run npm run timeline-probe -- install first")
        return false
    end
    local io_record = {}

    -- Plain ASCII, and what ReadLine/WriteLine do with line endings.
    local ascii_path = join(out_dir, "io_ascii.txt")
    local wrote, werr = write_file_fu(ascii_path, "PROBE ascii...")
    local text, info = read_text_fu(ascii_path)
    if wrote and text then
        io_record.readline_keeps_endings = info.with_endings
        io_record.file_size = file_size_fu(ascii_path)
        result("io.fu.ascii_roundtrip", H.strip_eol(text) == "PROBE ascii..." and "PASS" or "FAIL", string.format(
            "ReadLine gave %s; file size %s bytes for 14 characters (15 = LF, 16 = CRLF)",
            H.escape_bytes(table.concat(info.lines, "|")), tostring(io_record.file_size)))
    else
        result("io.fu.ascii_roundtrip", "FAIL", "write: " .. tostring(werr or wrote) .. ", read: " .. tostring(info))
    end

    -- UTF-8 in several scripts, many lines in one WriteLine.
    local utf8_text = table.concat(SAMPLE_TEXTS, "\n")
    local utf8_path = join(out_dir, "io_utf8.txt")
    write_file_fu(utf8_path, utf8_text)
    text = read_text_fu(utf8_path)
    local back = text and H.strip_eol(H.normalize_eol(text)) or nil
    result("io.fu.utf8_roundtrip", back == utf8_text and "PASS" or "FAIL",
        "bytes written " .. #utf8_text .. ", read " .. tostring(back and #back))

    -- ReadLine limit on one long line.
    local long_path = join(out_dir, "io_long_line.txt")
    write_file_fu(long_path, string.rep("x", 70000))
    local lines = read_lines_fu(long_path)
    if lines then
        local lengths = {}
        for i, line in ipairs(lines) do
            lengths[i] = #line
        end
        io_record.long_line_chunks = lengths
        result("io.fu.readline_limit", "INFO", "one 70000-byte line came back as " .. #lengths
            .. " ReadLine result(s) of " .. table.concat(lengths, ", ") .. " bytes")
    else
        result("io.fu.readline_limit", "FAIL", "could not read it back")
    end

    -- 1 MiB through one WriteLine.
    local big_lines = {}
    for i = 1, 16384 do
        big_lines[i] = string.format("%06d", i) .. string.rep("y", 57)
    end
    local big_text = table.concat(big_lines, "\n")
    local big_path = join(out_dir, "io_1mib.txt")
    local started = now_s()
    write_file_fu(big_path, big_text)
    local big_back, big_info = read_text_fu(big_path)
    local seconds = now_s() - started
    local big_ok = big_back ~= nil and H.strip_eol(H.normalize_eol(big_back)) == big_text
    result("io.fu.1mib_single_writeline", big_ok and "PASS" or "FAIL", string.format(
        "written %d bytes, read %s bytes in %s ReadLine calls, about %d s", #big_text,
        tostring(big_back and #big_back), tostring(big_info and #big_info.lines), seconds))

    -- Opening for write must truncate.
    local trunc_path = join(out_dir, "io_truncate.txt")
    write_file_fu(trunc_path, "0123456789ABCDEFGHIJ0123456789")
    write_file_fu(trunc_path, "short")
    text = read_text_fu(trunc_path)
    result("io.fu.write_truncates", (text and H.strip_eol(text) == "short") and "PASS" or "FAIL",
        "read back " .. H.escape_bytes(tostring(text)))

    -- Writing where the folder does not exist (the app must create folders).
    local missing_path = join(out_dir, "no_such_dir_" .. RUN_ID, "x.txt")
    local wrote_missing = write_file_fu(missing_path, "x")
    result("io.fu.write_into_missing_dir", "INFO", wrote_missing and "succeeded (fu:OpenFile creates folders)" or "failed as expected")

    -- Folders with spaces, accents and non-Latin scripts.
    for i, dir_name in ipairs(SPECIAL_DIRS) do
        local dir = join(WORK_DIR, "paths", dir_name)
        local path = join(dir, "io_special.txt")
        write_file_fu(path, SAMPLE_TEXTS[i])
        local special = read_text_fu(path)
        local same = special ~= nil and H.strip_eol(special) == SAMPLE_TEXTS[i]
        result("io.fu.special_path_" .. i, same and "PASS" or "FAIL", "direxists=" .. tostring(dir_exists(dir))
            .. ", fileexists=" .. tostring(file_exists(path)) .. ", path " .. H.escape_bytes(dir, 120))
    end

    -- A file written outside Resolve (by the installer), byte for byte.
    local external = read_text_fu(join(WORK_DIR, "fixtures", "external_utf8.txt"))
    local external_ok = external ~= nil and H.strip_eol(H.normalize_eol(external)) == H.strip_eol(EXTERNAL_TEXT)
    result("io.fu.read_external_file", external_ok and "PASS" or "FAIL",
        external and ("read " .. #external .. " bytes: " .. H.escape_bytes(external, 90)) or "not readable")

    if type(os_lib) == "table" and type(os_lib.remove) == "function" then
        local victim = join(out_dir, "io_remove_me.txt")
        write_file_fu(victim, "remove me")
        local ok, removed = pcall(os_lib.remove, victim)
        result("io.os.remove", (ok and removed and file_exists(victim) == false) and "PASS" or "FAIL", H.describe(removed))
    else
        result("io.os.remove", "INFO", "os.remove is not available: the app deletes mailbox files itself")
    end
    if type(io_lib) == "table" and type(io_lib.open) == "function" then
        local io_path = join(out_dir, "io_lib.txt")
        local ok = write_file_io(io_path, SAMPLE_TEXTS[2])
        local io_back = read_file_io(io_path)
        result("io.lib.roundtrip", (ok and io_back and H.strip_eol(io_back) == SAMPLE_TEXTS[2]) and "PASS" or "FAIL")
    else
        result("io.lib.available", "INFO", "io is not available in this Lua state")
    end

    local probes = 200
    started = now_s()
    for _ = 1, probes do
        file_exists(ascii_path)
    end
    kv("bmd.fileexists x" .. probes, (now_s() - started) .. " s (os.time has 1 s resolution)")
    started = now_s()
    for _ = 1, 40 do
        wait_s(0.05)
    end
    kv("bmd.wait(0.05) x40 (2 s nominal)", (now_s() - started) .. " s")

    if PLATFORM == "Windows" and WORK_DIR_SOURCE == "installer" then
        local env_dir = env_work_dir()
        if env_dir and env_dir ~= WORK_DIR then
            local ok_env = write_file_fu(join(env_dir, "out", "io_env_path.txt"), "env path")
            result("io.windows.env_path", ok_env and "PASS" or "FAIL",
                "LOCALAPPDATA gives a different byte string than the installer: " .. H.escape_bytes(env_dir))
        end
    end
    record("io", io_record)
    return true
end

---------------------------------------------------------------------------
-- 4. Current project and timeline (read-only)
---------------------------------------------------------------------------

local function describe_timeline(tl, label, full_dump)
    local info = {}
    local start_frame = get(tl, "GetStartFrame")
    local end_frame = get(tl, "GetEndFrame")
    local start_tc = get(tl, "GetStartTimecode")
    local fps, fps_text = timeline_fps(tl)
    local drop, drop_evidence = timeline_drop(tl)
    info.name, info.start_frame, info.end_frame, info.start_tc = get(tl, "GetName"), start_frame, end_frame, start_tc
    info.fps_text, info.drop, info.drop_evidence = fps_text, drop, drop_evidence
    kv(label .. " name", tostring(info.name))
    kv(label .. " fps", tostring(fps_text) .. " -> " .. H.fps_text(fps))
    kv(label .. " drop frame", tostring(drop) .. " " .. H.describe(drop_evidence))
    kv(label .. " start / end frame", tostring(start_frame) .. " / " .. tostring(end_frame))
    kv(label .. " start timecode", tostring(start_tc))
    if fps and type(start_frame) == "number" and type(start_tc) == "string" then
        local as_drop = H.timecode_to_frame(start_tc, fps.nominal, true)
        local as_ndf = H.timecode_to_frame(start_tc, fps.nominal, false)
        local verdict
        if drop and as_drop == start_frame then
            verdict = "frame numbers count real frames (drop-frame label arithmetic)"
        elseif as_ndf == start_frame then
            verdict = "start frame equals the label read with non-drop arithmetic"
        else
            verdict = "start frame matches neither reading"
        end
        info.start_model = verdict
        result(label .. ".start_frame_model", "INFO", string.format("GetStartFrame=%s, label as DF=%s, as NDF=%s: %s",
            tostring(start_frame), tostring(as_drop), tostring(as_ndf), verdict))
        if type(end_frame) == "number" then
            kv(label .. " length", string.format("%d frames = %.3f s", end_frame - start_frame,
                H.frame_to_ms(end_frame - start_frame, fps) / 1000))
        end
    end
    local tracks = {}
    for _, track_type in ipairs({ "video", "audio", "subtitle" }) do
        local count = track_count(tl, track_type)
        tracks[track_type] = count
        for index = 1, count do
            local items = items_in_track(tl, track_type, index)
            local extra = ""
            if track_type == "audio" then
                extra = " format=" .. tostring(get(tl, "GetTrackSubType", "audio", index))
            end
            local span = ""
            if #items > 0 then
                local first, last = item_info(items[1]), item_info(items[#items])
                span = string.format(" first=%s..%s last=%s..%s", tostring(first.start), tostring(first["end"]),
                    tostring(last.start), tostring(last["end"]))
            end
            kv(string.format("%s %s %d", label, track_type, index), string.format("name=%s enabled=%s locked=%s items=%d%s%s",
                tostring(get(tl, "GetTrackName", track_type, index)), tostring(get(tl, "GetIsTrackEnabled", track_type, index)),
                tostring(get(tl, "GetIsTrackLocked", track_type, index)), #items, extra, span))
        end
    end
    info.tracks = tracks
    info.marks = get(tl, "GetMarkInOut")
    kv(label .. " GetMarkInOut", info.marks)
    kv(label .. " playhead timecode", tostring(outcome(tl, "GetCurrentTimecode")))
    if full_dump then
        dump(label .. " Timeline:GetSetting()", get(tl, "GetSetting"))
    end
    return info
end

local function section_current()
    heading("4. Current project and timeline (read-only)")
    S.project_manager = get(resolve, "GetProjectManager")
    S.project = get(S.project_manager, "GetCurrentProject")
    if not S.project then
        result("project.current", "FAIL", "no project is open")
        return false
    end
    S.media_pool = get(S.project, "GetMediaPool")
    kv("project", tostring(project_name()))
    local settings = get(S.project, "GetSetting")
    if type(settings) == "table" then
        local subset = {}
        for key, value in pairs(settings) do
            local k = tostring(key)
            if k:find("[Ff]rame") or k:find("[Rr]ate") or k:find("[Dd]rop") or k:find("[Tt]imecode")
                or k:find("[Ss]ample") or k:find("[Aa]udio") or k:find("[Ss]ubtitle") or k:find("[Cc]aption") then
                subset[k] = value
            end
        end
        dump("project settings (frame, rate, timecode, audio, subtitle keys)", subset)
    end
    local tl = get(S.project, "GetCurrentTimeline")
    if tl then
        record("current_timeline", describe_timeline(tl, "current", true))
    else
        result("timeline.current", "INFO", "no timeline is open")
    end
    kv("render formats", outcome(S.project, "GetRenderFormats"))
    kv("render codecs for wav", outcome(S.project, "GetRenderCodecs", "wav"))
    kv("current render format/codec", outcome(S.project, "GetCurrentRenderFormatAndCodec"))
    kv("current render mode", outcome(S.project, "GetCurrentRenderMode"))
    kv("render presets", outcome(S.project, "GetRenderPresetList"))
    kv("render jobs in queue", #list_of(get(S.project, "GetRenderJobList")))
    kv("rendering in progress", tostring(outcome(S.project, "IsRenderingInProgress")))
    return true
end

---------------------------------------------------------------------------
-- 5. Test setup (throwaway project only)
---------------------------------------------------------------------------

local CLIP_KEYS = { "Clip Name", "Type", "File Path", "FPS", "Frames", "Duration", "Start", "End",
    "Start TC", "End TC", "Sample Rate", "Audio Ch", "Audio Bit Depth", "Format" }

local function clip_properties(clip)
    local props = {}
    for _, key in ipairs(CLIP_KEYS) do
        props[key] = get(clip, "GetClipProperty", key)
    end
    return props
end

local function import_into(folder, path, label)
    get(S.media_pool, "SetCurrentFolder", folder)
    step("MediaPool:ImportMedia " .. label)
    local items = get(S.media_pool, "ImportMedia", { path })
    local item = list_of(items)[1]
    result("import " .. label, item and "PASS" or "FAIL", item and "" or ("returned " .. H.describe(items)))
    if item then
        local props = clip_properties(item)
        kv("  properties", props)
        if props["File Path"] then
            local same = props["File Path"] == path
            result("import " .. label .. ".path_roundtrip", same and "PASS" or "WARN",
                same and "" or ("Resolve reports " .. H.escape_bytes(tostring(props["File Path"]))))
        end
    end
    return item
end

local function ensure_fixture(folder, file_name)
    return clip_named(folder, file_name)
        or import_into(folder, join(WORK_DIR, "fixtures", file_name), "fixtures/" .. file_name)
end

local function clip_frame_count(clip, fallback_fps)
    local frames = tonumber(get(clip, "GetClipProperty", "Frames"))
    if frames and frames > 0 then
        return frames
    end
    local fps = H.parse_fps(get(clip, "GetClipProperty", "FPS")) or fallback_fps
    return math.floor(FIXTURE_SECONDS * fps.num / fps.den)
end

local function has_rate(tl, cfg)
    return H.same_fps(timeline_fps(tl), H.parse_fps(cfg.fps)) and timeline_drop(tl) == cfg.drop
end

local function project_rate()
    local text = get(S.project, "GetSetting", "timelineFrameRate")
    local drop = get(S.project, "GetSetting", "timelineDropFrameTimecode")
    return tostring(text), drop == "1" or drop == 1 or drop == true
end

-- "AUTOSUBS PROBE 29.97 DF" gets that rate. It has to happen before the project has a
-- timeline; Resolve refuses it afterwards.
local function set_rate_from_name()
    local rate, suffix = tostring(project_name()):match("(%d%d%.%d+)%s*(%a*)%s*$")
    if not rate or (tonumber(get(S.project, "GetTimelineCount")) or 0) > 0 then return end
    step("Project:SetSetting timelineFrameRate " .. rate)
    kv("project frame rate", outcome(S.project, "SetSetting", "timelineFrameRate", rate))
    kv("project drop frame", outcome(S.project, "SetSetting", "timelineDropFrameTimecode",
        suffix:upper() == "DF" and "1" or "0"))
end

-- The timelines this project can have, and whether its rate is fractional.
local function configs_for_project()
    local rate, drop = project_rate()
    local fps = H.parse_fps(rate)
    local fractional = fps ~= nil and fps.den ~= 1
    local out = {}
    for _, cfg in ipairs(CONFIGS) do
        if cfg.audio then
            cfg.fps, cfg.drop, cfg.start_tc = rate, drop, drop and "01:00:00;00" or "01:00:00:00"
        end
        local wanted = H.parse_fps(cfg.fps)
        if wanted and (cfg.audio or (fractional and H.same_fps(wanted, fps) and cfg.drop == drop)
            or (not fractional and wanted.den == 1)) then
            out[#out + 1] = cfg
        end
    end
    return out, fractional
end

local function configure_timeline(tl, cfg)
    local rate_value = cfg.fps .. (cfg.drop and " DF" or "")
    local log = { readback_0 = get(tl, "GetSetting", "timelineFrameRate") }
    if not has_rate(tl, cfg) then
        step("Timeline:SetSetting timelineFrameRate " .. rate_value .. " for " .. cfg.id)
        log.timelineFrameRate = outcome(tl, "SetSetting", "timelineFrameRate", rate_value)
        log.readback_1 = get(tl, "GetSetting", "timelineFrameRate")
    end
    if not has_rate(tl, cfg) then
        -- Undocumented key seen in Timeline:GetSetting() snapshots; flagged in the report.
        log.useCustomSettings_undocumented = outcome(tl, "SetSetting", "useCustomSettings", "1")
        log.timelineFrameRate_retry = outcome(tl, "SetSetting", "timelineFrameRate", rate_value)
        log.readback_2 = get(tl, "GetSetting", "timelineFrameRate")
    end
    log.SetStartTimecode = outcome(tl, "SetStartTimecode", cfg.start_tc)
    log.start_timecode = get(tl, "GetStartTimecode")
    log.start_frame = get(tl, "GetStartFrame")
    kv(cfg.id .. " configuration calls", log)
    return log
end

local function fill_audio_timeline(tl, cfg, fps, beeps, tone)
    if track_count(tl, "audio") < 2 then
        step("Timeline:AddTrack audio mono for " .. cfg.id)
        kv("AddTrack audio mono", outcome(tl, "AddTrack", "audio", "mono"))
    end
    local record_frame = (tonumber(get(tl, "GetStartFrame")) or 0) + AUDIO_RECORD_OFFSET
    for track, clip in ipairs({ beeps, tone }) do
        local frames = clip_frame_count(clip, fps)
        local placed = false
        for _, end_frame in ipairs({ frames - 1, frames }) do
            step(string.format("MediaPool:AppendToTimeline audio clipInfo A%d endFrame %d", track, end_frame))
            local items = get(S.media_pool, "AppendToTimeline", { {
                mediaPoolItem = clip, startFrame = 0, endFrame = end_frame,
                trackIndex = track, recordFrame = record_frame, mediaType = 2,
            } })
            local item = list_of(items)[1]
            if is_live_item(item) then
                local info = item_info(item)
                result(cfg.id .. ".append_audio_a" .. track, info.start == record_frame and "PASS" or "WARN",
                    string.format("clip has %s frames; endFrame=%d gave start=%s end=%s duration=%s (wanted start %d)",
                        tostring(frames), end_frame, tostring(info.start), tostring(info["end"]),
                        tostring(info.duration), record_frame))
                placed = true
                break
            end
        end
        if not placed then
            result(cfg.id .. ".append_audio_a" .. track, "FAIL", "clipInfo append did not place the clip")
        end
    end
end

local function fill_timeline(tl, cfg, beeps)
    for copy = 1, FILL_COPIES do
        local items = get(S.media_pool, "AppendToTimeline", { beeps })
        if not is_live_item(list_of(items)[1]) then
            result(cfg.id .. ".append_audio_plain", "FAIL", "copy " .. copy .. " returned " .. H.describe(items))
            return
        end
    end
    result(cfg.id .. ".append_audio_plain", "PASS", string.format("%d copies, timeline now %s..%s", FILL_COPIES,
        tostring(get(tl, "GetStartFrame")), tostring(get(tl, "GetEndFrame"))))
end

local function timeline_is_empty(tl)
    for _, track_type in ipairs({ "video", "audio", "subtitle" }) do
        for index = 1, track_count(tl, track_type) do
            if #items_in_track(tl, track_type, index) > 0 then
                return false
            end
        end
    end
    return true
end

local function timeline_name(cfg)
    return "Probe " .. cfg.id .. " " .. cfg.label
end

-- Only on a timeline this run created: a later run must find the tracks as the
-- user's manual insertion left them.
local function prepare_subtitle_tracks(tl, cfg)
    for _ = 1, cfg.subtitle_tracks or 0 do
        step("Timeline:AddTrack subtitle for " .. cfg.id)
        get(tl, "AddTrack", "subtitle")
    end
    local locked
    if cfg.lock_first_subtitle_track then
        locked = outcome(tl, "SetTrackLock", "subtitle", 1, true)
    end
    result(cfg.id .. ".subtitle_tracks", track_count(tl, "subtitle") == (cfg.subtitle_tracks or 0) and "PASS" or "WARN",
        string.format("wanted %d, got %d%s", cfg.subtitle_tracks or 0, track_count(tl, "subtitle"),
            locked ~= nil and (", SetTrackLock on the first returned " .. H.describe(locked)) or ""))
end

local function section_setup()
    heading("5. Test setup")
    guard_throwaway()
    local fixtures = ensure_bin(FIXTURE_BIN)
    local paths_bin = ensure_bin(PATHS_BIN)
    if not fixtures then
        result("setup.bins", "FAIL", "could not create the media pool bins")
        return nil
    end
    local beeps = ensure_fixture(fixtures, "beeps_48k.wav")
    local tone = ensure_fixture(fixtures, "tone_48k.wav")
    if paths_bin then
        for i, dir_name in ipairs(SPECIAL_DIRS) do
            if not clip_named(paths_bin, SPECIAL_WAVS[i]) then
                import_into(paths_bin, join(WORK_DIR, "paths", dir_name, SPECIAL_WAVS[i]), "special path " .. i)
            end
        end
    end
    if not beeps or not tone then
        result("setup.fixtures", "FAIL", "fixture WAVs could not be imported")
        return nil
    end
    local timelines = {}
    local coverage = {}
    set_rate_from_name()
    local configs, fractional = configs_for_project()
    if not fractional and (tonumber(get(S.project, "GetTimelineCount")) or 0) == 0 then
        action("Para medir las velocidades fraccionarias, crea un proyecto vacío para cada una, llamado \""
            .. PROJECT_PREFIX .. " 23.976\", \"" .. PROJECT_PREFIX .. " 29.97 DF\", \"" .. PROJECT_PREFIX
            .. " 29.97 NDF\" o \"" .. PROJECT_PREFIX .. " 59.94 DF\", y ejecuta la sonda en él.",
            "To measure the fractional rates, create an empty project for each one, named \"" .. PROJECT_PREFIX
            .. " 23.976\", \"" .. PROJECT_PREFIX .. " 29.97 DF\", \"" .. PROJECT_PREFIX .. " 29.97 NDF\" or \""
            .. PROJECT_PREFIX .. " 59.94 DF\", and run the probe in it.")
    end
    for _, cfg in ipairs(configs) do
        guard_throwaway()
        local name = timeline_name(cfg)
        local tl = find_timeline(name)
        local created = false
        if not tl then
            get(S.media_pool, "SetCurrentFolder", fixtures)
            step("MediaPool:CreateEmptyTimeline " .. name)
            tl = get(S.media_pool, "CreateEmptyTimeline", name)
            if not tl then
                result(cfg.id .. ".create", "FAIL", "CreateEmptyTimeline returned nothing")
            end
            created = tl ~= nil
        end
        if tl then
            set_current_timeline(tl)
            if created then
                configure_timeline(tl, cfg)
                if cfg.srt then
                    prepare_subtitle_tracks(tl, cfg)
                end
            end
            local fps, fps_text = timeline_fps(tl)
            if timeline_is_empty(tl) then
                if cfg.audio then
                    fill_audio_timeline(tl, cfg, fps or H.parse_fps(cfg.fps), beeps, tone)
                else
                    fill_timeline(tl, cfg, beeps)
                end
            end
            local drop = timeline_drop(tl)
            local start_tc = get(tl, "GetStartTimecode")
            local start_frame = tonumber(get(tl, "GetStartFrame"))
            local matches = H.same_fps(fps, H.parse_fps(cfg.fps)) and drop == cfg.drop and start_tc == cfg.start_tc
            result(cfg.id .. ".config", matches and "PASS" or "WARN", string.format(
                "wanted %s %s start %s; got %s drop=%s start %s (frame %s)", cfg.fps, cfg.drop and "DF" or "NDF",
                cfg.start_tc, tostring(fps_text), tostring(drop), tostring(start_tc), tostring(start_frame)))
            if not matches then
                local setup = cfg.fps .. (cfg.drop and " DF" or " NDF")
                action(string.format("El timeline \"%s\" no quedó como se pedía (%s, inicio %s). Bórralo, créalo a mano con "
                    .. "Archivo > Nueva línea de tiempo, sin los ajustes del proyecto, con esos valores, y repite la sonda.",
                    name, setup, cfg.start_tc),
                    string.format("Timeline \"%s\" did not end up as asked (%s, start %s). Delete it, create it by hand with "
                    .. "File > New Timeline, clear \"Use Project Settings\", set those values and run the probe again.",
                    name, setup, cfg.start_tc))
            end
            coverage[#coverage + 1] = string.format("%s=%s%s@%s", cfg.id, tostring(fps_text), drop and "(DF)" or "", tostring(start_tc))
            if fps and start_frame then
                timelines[cfg.id] = { tl = tl, cfg = cfg, fps = fps, drop = drop, start_frame = start_frame,
                    matches = matches }
            else
                result(cfg.id .. ".usable", "FAIL", "frame rate or start frame unreadable; skipped")
            end
        end
        flush()
    end
    kv("timelines measured", table.concat(coverage, "  "))
    if timelines.T1 then
        dump("T1 Timeline:GetSetting() after configuration", get(timelines.T1.tl, "GetSetting"))
    end
    save_project()
    return { timelines = timelines, fixtures = fixtures }
end

---------------------------------------------------------------------------
-- 6. Audio export
---------------------------------------------------------------------------

local function restore_marks(tl, marks)
    for _, mark_type in ipairs({ "video", "audio" }) do
        local m = type(marks) == "table" and marks[mark_type] or nil
        if m and m["in"] ~= nil and m["out"] ~= nil then
            get(tl, "SetMarkInOut", m["in"], m["out"], mark_type)
        else
            get(tl, "ClearMarkInOut", mark_type)
        end
    end
end

local function audio_track_states(tl)
    local states = {}
    for i = 1, track_count(tl, "audio") do
        states[i] = get(tl, "GetIsTrackEnabled", "audio", i)
    end
    return states
end

local function job_by_id(job_id)
    for _, job in ipairs(list_of(get(S.project, "GetRenderJobList"))) do
        if type(job) == "table" and (job.JobId == job_id or job.Id == job_id) then
            return job
        end
    end
    return nil
end

-- The API has no GetRenderSettings, so read them back through a job that is
-- deleted right away. Not before the project has a location: Resolve answers that
-- with a message, and the script waits until somebody closes it.
local function probe_render_settings()
    if not S.has_location then return { unavailable = "no location yet" } end
    local job_id = get(S.project, "AddRenderJob")
    if type(job_id) ~= "string" or job_id == "" then
        return { unavailable = H.describe(job_id) }
    end
    local job = job_by_id(job_id) or { missing_from_job_list = true }
    get(S.project, "DeleteRenderJob", job_id)
    local copy = {}
    for k, v in pairs(job) do
        if k ~= "JobId" and k ~= "Id" then
            copy[k] = v
        end
    end
    return copy
end

local function render_state(tl)
    local state = {
        page = get(resolve, "GetCurrentPage"),
        marks = get(tl, "GetMarkInOut"),
        tracks = audio_track_states(tl),
        format_codec = get(S.project, "GetCurrentRenderFormatAndCodec"),
        mode = get(S.project, "GetCurrentRenderMode"),
    }
    local presets = {}
    for _, preset in ipairs(list_of(get(S.project, "GetRenderPresetList"))) do
        presets[#presets + 1] = type(preset) == "table" and H.describe(preset) or tostring(preset)
    end
    table.sort(presets)
    state.presets = presets
    local jobs = {}
    for _, job in ipairs(list_of(get(S.project, "GetRenderJobList"))) do
        jobs[#jobs + 1] = type(job) == "table" and tostring(job.JobId) or tostring(job)
    end
    state.jobs = jobs
    state.settings_via_job = probe_render_settings()
    -- Asking for the presets or adding a job opens the Deliver page.
    if get(resolve, "GetCurrentPage") ~= state.page then get(resolve, "OpenPage", state.page) end
    return state
end

-- The settings of a project that may have no location are not read, so they are not
-- compared either.
local function compare_states(before, after)
    local diffs = {}
    local unreadable = type(before.settings_via_job) == "table" and before.settings_via_job.unavailable ~= nil
    for _, key in ipairs({ "page", "marks", "tracks", "format_codec", "mode", "presets", "jobs", "settings_via_job" }) do
        if not (unreadable and key == "settings_via_job") and not same_value(before[key], after[key]) then
            diffs[#diffs + 1] = key .. ": " .. H.describe(before[key]) .. " -> " .. H.describe(after[key])
        end
    end
    return diffs
end

-- WAV output. Resolve 21.0.4 lists no codec for Wave, refuses
-- SetCurrentRenderFormatAndCodec("wav", ...) with every name tried, and
-- accepts the stock "Audio Only" preset, after which the format reads
-- "unknown". Returns what was tried and what worked.
local function select_wav_format()
    local report = { listed = list_of(get(S.project, "GetRenderCodecs", "wav")), attempts = {} }
    local candidates = {}
    for _, name in pairs(report.listed) do candidates[#candidates + 1] = name end
    for _, name in ipairs({ "LinearPCM", "Linear PCM", "lpcm", "" }) do candidates[#candidates + 1] = name end
    for _, codec in ipairs(candidates) do
        local ok = get(S.project, "SetCurrentRenderFormatAndCodec", "wav", codec) == true
        local now = get(S.project, "GetCurrentRenderFormatAndCodec")
        report.attempts[#report.attempts + 1] = { codec = codec, accepted = ok, now = now }
        if ok and type(now) == "table" and tostring(now.format):lower() == "wav" then
            report.chosen = "wav/" .. codec
            return report
        end
    end
    local loaded = get(S.project, "LoadRenderPreset", "Audio Only") == true
    report.audio_only_preset = { loaded = loaded, now = get(S.project, "GetCurrentRenderFormatAndCodec") }
    if loaded then report.chosen = "preset Audio Only" end
    return report
end

local function file_base(name)
    if type(name) ~= "string" then return nil end
    return (name:gsub("%.[^%.]*$", ""))
end

-- The location, the custom name and the render range: a render preset does
-- not hold them (measured in Resolve 21.0.4), so they are set back from what
-- a render job showed before the export.
local function deliver_settings_from_job(job, tl)
    if type(job) ~= "table" or job.unavailable ~= nil then return nil end
    local settings = {}
    if type(job.TargetDir) == "string" and job.TargetDir ~= "" then settings.TargetDir = job.TargetDir end
    local base = file_base(job.OutputFilename)
    if base and base ~= "" and base ~= job.TimelineName then settings.CustomName = base end
    local start, stop = tonumber(get(tl, "GetStartFrame")), tonumber(get(tl, "GetEndFrame"))
    local mark_in, mark_out = tonumber(job.MarkIn), tonumber(job.MarkOut)
    if mark_in and mark_out and start and stop then
        if mark_in == start and mark_out == stop - 1 then
            settings.SelectAllFrames = true
        else
            settings.SelectAllFrames = false
            settings.MarkIn, settings.MarkOut = mark_in, mark_out
        end
    end
    if type(job.IsExportVideo) == "boolean" then settings.ExportVideo = job.IsExportVideo end
    if type(job.IsExportAudio) == "boolean" then settings.ExportAudio = job.IsExportAudio end
    return settings
end

-- H.264 first: Resolve lists codecs it then refuses to add a job with.
local function pick_user_format()
    local formats = list_of(get(S.project, "GetRenderFormats"))
    for _, wanted in ipairs({ "mov", "mp4", "mxf", "avi" }) do
        for _, ext in pairs(formats) do
            if ext == wanted then
                local any
                for _, codec in pairs(list_of(get(S.project, "GetRenderCodecs", ext))) do
                    if codec == "H264" then return ext, codec end
                    any = any or codec
                end
                if any then return ext, any end
            end
        end
    end
    return nil, nil
end

-- Bounded by poll count, not by the clock, in case os.time is missing.
local function wait_for_render(job_id)
    local max_polls = RENDER_TIMEOUT_S * 4
    local saw_progress = false
    local last
    for poll = 1, max_polls do
        local status = get(S.project, "GetRenderJobStatus", job_id)
        local busy = get(S.project, "IsRenderingInProgress")
        if type(status) == "table" then
            last = status
            local pct = tonumber(status.CompletionPercentage) or 0
            if status.Error ~= nil and tostring(status.Error) ~= "" then
                return "error", last, poll
            end
            if pct > 0 then
                saw_progress = true
            end
            if pct >= 100 and busy ~= true then
                return "complete", last, poll
            end
        end
        if busy == false and poll > 24 then
            return saw_progress and "stopped" or "not_started", last, poll
        end
        wait_s(0.25)
    end
    return "timeout", last, max_polls
end

-- Saves what the export changes, runs fn, and puts everything back on every path.
local function with_render_backup(tl, label, fn)
    local saved = {
        page = get(resolve, "GetCurrentPage"),
        marks = get(tl, "GetMarkInOut"),
        tracks = audio_track_states(tl),
        format_codec = get(S.project, "GetCurrentRenderFormatAndCodec"),
        mode = get(S.project, "GetCurrentRenderMode"),
    }
    local preset_name = PROJECT_PREFIX .. "-backup-" .. label .. "-" .. RUN_ID
    step("Project:SaveAsNewRenderPreset " .. preset_name)
    local preset_saved = get(S.project, "SaveAsNewRenderPreset", preset_name) == true
    step("Project:AddRenderJob (reading the Deliver settings)")
    saved.settings_via_job = probe_render_settings()
    local ok, err = pcall(fn, saved)
    local restore = { preset_saved = preset_saved }
    if preset_saved then
        restore.preset_loaded = outcome(S.project, "LoadRenderPreset", preset_name)
        restore.preset_deleted = outcome(S.project, "DeleteRenderPreset", preset_name)
    end
    if type(saved.format_codec) == "table" and saved.format_codec.format then
        restore.format = outcome(S.project, "SetCurrentRenderFormatAndCodec", saved.format_codec.format, saved.format_codec.codec)
    end
    if saved.mode ~= nil then
        restore.mode = outcome(S.project, "SetCurrentRenderMode", saved.mode)
    end
    local deliver = deliver_settings_from_job(saved.settings_via_job, tl)
    if deliver and next(deliver) ~= nil then
        restore.deliver_settings = outcome(S.project, "SetRenderSettings", deliver)
    end
    -- The render range above also sets the timeline's marks, so the user's own marks go
    -- back after it. All of those calls open the Deliver page, where tracks can't be
    -- changed and SetMarkInOut loses the Out point, so this happens on Edit.
    get(resolve, "OpenPage", "edit")
    restore_marks(tl, saved.marks)
    for i, enabled in ipairs(saved.tracks) do
        get(tl, "SetTrackEnable", "audio", i, enabled)
    end
    if saved.page then
        restore.page = outcome(resolve, "OpenPage", saved.page)
    end
    -- OpenPage can move the marks again, so check them last.
    if not same_value(get(tl, "GetMarkInOut"), saved.marks) then
        restore_marks(tl, saved.marks)
        restore.marks_reapplied_after_page = true
    end
    return ok, err, restore
end

local function run_audio_render(entry, pass)
    local tl = entry.tl
    local fps = entry.fps
    local start = entry.start_frame
    local end_frame = tonumber(get(tl, "GetEndFrame")) or start
    local mark_in, mark_out
    if pass.kind == "full" then
        mark_in, mark_out = start, end_frame - 1
    else
        mark_in, mark_out = start + 24, start + 24 + 239
    end
    local name = string.format("probe_%s_%s", RUN_ID, pass.id)
    local info = { pass = pass.id, kind = pass.kind, mark_in = mark_in, mark_out = mark_out,
        timeline_start = start, timeline_end = end_frame, target_dir = pass.dir, custom_name = name,
        fps_num = fps.num, fps_den = fps.den }
    local job_id
    local ok, err, restore = with_render_backup(tl, pass.id, function()
        info.marks_before_deliver = get(tl, "GetMarkInOut")
        -- On the Deliver page SetTrackEnable says it worked and does nothing.
        get(resolve, "OpenPage", "edit")
        if track_count(tl, "audio") >= 2 then
            info.a2_disabled = outcome(tl, "SetTrackEnable", "audio", 2, false)
            info.a2_is_off = get(tl, "GetIsTrackEnabled", "audio", 2) == false
        end
        step("Resolve:OpenPage deliver")
        info.open_deliver = outcome(resolve, "OpenPage", "deliver")
        info.marks_after_deliver = get(tl, "GetMarkInOut")
        info.wav = select_wav_format()
        info.mode_set = outcome(S.project, "SetCurrentRenderMode", 1)
        local settings = {
            SelectAllFrames = false, MarkIn = mark_in, MarkOut = mark_out,
            TargetDir = pass.dir, CustomName = name,
            ExportVideo = false, ExportAudio = true,
            AudioSampleRate = 48000, AudioBitDepth = 24,
        }
        step("Project:SetRenderSettings " .. pass.id)
        info.settings_set = outcome(S.project, "SetRenderSettings", settings)
        info.marks_after_settings = get(tl, "GetMarkInOut")
        step("Project:AddRenderJob " .. pass.id)
        local id = get(S.project, "AddRenderJob")
        if type(id) ~= "string" or id == "" then
            error("AddRenderJob returned " .. H.describe(id))
        end
        job_id = id
        info.job = job_by_id(id)
        step("Project:StartRendering " .. pass.id)
        info.started = outcome(S.project, "StartRendering", id)
        if info.started ~= true then
            wait_s(0.5)
            info.started_retry = outcome(S.project, "StartRendering", id)
        end
        info.outcome, info.status, info.polls = wait_for_render(id)
        local job = info.job or {}
        info.output_path = join(job.TargetDir or pass.dir, job.OutputFilename or (name .. ".wav"))
        info.output_exists = file_exists(info.output_path)
    end)
    if job_id then
        info.job_deleted = outcome(S.project, "DeleteRenderJob", job_id)
    end
    info.restore = restore
    if not ok then
        info.error = tostring(err)
    end
    return info
end

-- Does opening the Deliver page move the In/Out marks? AutoSubs reports it does.
local function page_switch_probe(tl)
    local page = get(resolve, "GetCurrentPage")
    local marks0 = get(tl, "GetMarkInOut")
    step("Resolve:OpenPage deliver (marks probe)")
    get(resolve, "OpenPage", "deliver")
    local marks1 = get(tl, "GetMarkInOut")
    get(resolve, "OpenPage", page or "edit")
    local marks2 = get(tl, "GetMarkInOut")
    if not same_value(marks2, marks0) then
        restore_marks(tl, marks0)
    end
    result("render.deliver_page_moves_marks", same_value(marks0, marks1) and "INFO" or "WARN", string.format(
        "before %s, on deliver %s, back on %s %s", H.describe(marks0), H.describe(marks1), tostring(page), H.describe(marks2)))
end

local function section_render(env)
    heading("6. Audio export")
    guard_throwaway()
    local entry = env.timelines.TA
    if not entry then
        result("render", "SKIP", "timeline TA is missing")
        return
    end
    if get(S.project, "IsRenderingInProgress") == true then
        result("render", "SKIP", "Resolve is already rendering")
        return
    end
    local tl = entry.tl
    set_current_timeline(tl)
    get(resolve, "OpenPage", "edit")
    local a1 = items_in_track(tl, "audio", 1)[1]
    local a1_info = a1 and item_info(a1) or {}
    local renders = {}
    local function set_user_marks()
        get(resolve, "OpenPage", "edit")
        step("Timeline:SetMarkInOut(100, 300)")
        kv("SetMarkInOut(100, 300) returned", outcome(tl, "SetMarkInOut", 100, 300))
        kv("GetMarkInOut after it", get(tl, "GetMarkInOut"))
    end
    local function export_and_compare(id, kind, dir_name, before)
        guard_throwaway()
        local info = run_audio_render(entry, { id = id, kind = kind, dir = join(WORK_DIR, "out", dir_name) })
        info.a1_start = a1_info.start
        info.a1_source_start = a1 and get(a1, "GetSourceStartFrame") or nil
        info.a1_source_start_time = a1 and get(a1, "GetSourceStartTime") or nil
        info.beep_onsets_s = BEEP_ONSETS_S
        info.fixture_sample_rate = 48000
        renders[#renders + 1] = info
        dump(id .. " details", info)
        local passed = info.outcome == "complete" and info.output_exists == true and info.a2_is_off ~= false
        result("render." .. id .. "." .. kind, passed and "PASS" or "FAIL", string.format(
            "outcome=%s file_exists=%s second track off=%s marks before/after deliver %s / %s%s", tostring(info.outcome),
            tostring(info.output_exists), tostring(info.a2_is_off), H.describe(info.marks_before_deliver), H.describe(info.marks_after_deliver),
            info.error and (" error=" .. info.error) or ""))
        local diffs = compare_states(before, render_state(tl))
        info.state_differences = diffs
        result("render." .. id .. ".state_restored", #diffs == 0 and "PASS" or "FAIL",
            #diffs == 0 and "page, marks, tracks, format, mode, presets, queue and readable settings as before"
            or table.concat(diffs, " ; "))
        flush()
    end

    -- Each export must leave the user's state as it found it. First a project
    -- that never used the Deliver page, with In/Out marks on the timeline.
    set_user_marks()
    export_and_compare("R0", "inout", "render", render_state(tl))

    -- Then one with its own format, location and file name. The marks go last
    -- because SelectAllFrames clears them.
    local user_format, user_codec = pick_user_format()
    if user_format then
        kv("user format " .. tostring(user_format) .. "/" .. tostring(user_codec),
            outcome(S.project, "SetCurrentRenderFormatAndCodec", user_format, user_codec))
    end
    kv("user render settings", outcome(S.project, "SetRenderSettings", {
        TargetDir = join(WORK_DIR, "out", "user_render"), CustomName = "user_custom_name",
        SelectAllFrames = true, ExportVideo = true, ExportAudio = true,
    }))
    set_user_marks()
    S.has_location = true
    local before = render_state(tl)
    dump("state before", before)
    page_switch_probe(tl)
    export_and_compare("R1", "full", "render", before)
    export_and_compare("R2", "inout", RENDER_SPECIAL_DIR, before)
    record("renders", renders)
    return true
end

---------------------------------------------------------------------------
-- 7. Text+
---------------------------------------------------------------------------

local function textplus_tool(item)
    local comp = get(item, "GetFusionCompByIndex", 1)
    if not comp then
        return nil, "no Fusion comp"
    end
    local tool = get(comp, "FindTool", "Template") or get(comp, "FindToolByID", "TextPlus")
    if not tool then
        return nil, "no Text+ tool in the comp"
    end
    return tool
end

local function set_text(item, text)
    local tool, err = textplus_tool(item)
    if not tool then
        return false, err
    end
    local ok, set_err = call(tool, "SetInput", "StyledText", text)
    if not ok then
        return false, set_err
    end
    local back = get(tool, "GetInput", "StyledText")
    return back == text, back
end

-- What caption_style.apply does for the bundled macro, without the styling.
local function set_macro_text(item, text)
    local comp = get(item, "GetFusionCompByIndex", 1)
    local macro = comp and get(comp, "FindTool", "AutoSubs")
    local template = comp and get(comp, "FindTool", "Template")
    if not macro or not template then
        return false, "AutoSubs or Template tool missing"
    end
    local _, characters = text:gsub("[^\128-\191]", "")
    call(macro, "SetData", "WordTiming", { { startIndex = 0, endIndex = characters - 1, startFrame = 0, endFrame = 10 } })
    local ok, err = call(template, "SetInput", "Text", text)
    if not ok then
        return false, err
    end
    local back = get(template, "GetInput", "Text")
    return back == text, back, get(comp, "GetPrefs", "Comp.FrameFormat.Rate")
end

-- The bin the app ships, imported once per project like ensure_default_template
-- in subtitulos_davinci_core.lua.
local function caption_bin()
    local root = root_folder()
    local bin = find_subfolder(root, CAPTION_BIN)
    if bin then
        return bin
    end
    get(S.media_pool, "SetCurrentFolder", root)
    step("MediaPool:ImportFolderFromFile caption-bin.drb")
    local returned = outcome(S.media_pool, "ImportFolderFromFile", join(WORK_DIR, "fixtures", "caption-bin.drb"))
    bin = find_subfolder(root, CAPTION_BIN)
    result("template.import_drb", bin and "PASS" or "FAIL", "ImportFolderFromFile returned " .. H.describe(returned)
        .. (bin and "" or "; no bin named " .. CAPTION_BIN .. " appeared"))
    return bin
end

local function template_named(bin, prefix)
    for _, clip in ipairs(clips_in(bin)) do
        local name = get(clip, "GetName")
        if type(name) == "string" and name:sub(1, #prefix) == prefix then
            return clip
        end
    end
    return nil
end

local function place_pass(entry, template, tpl_fps, pass_id)
    local tl = entry.tl
    local fps = entry.fps
    set_current_timeline(tl)
    local before = snapshot_items(tl)
    local tracks_before = track_count(tl, "video")
    step(entry.cfg.id .. " " .. pass_id .. " Timeline:AddTrack video")
    get(tl, "AddTrack", "video")
    local track = track_count(tl, "video")
    if track ~= tracks_before + 1 then
        result(string.format("textplus.%s.%s", entry.cfg.id, pass_id), "FAIL", "AddTrack video did not add a track")
        return nil
    end
    local plan = H.textplus_plan(fps)
    local clips = {}
    for i, cue in ipairs(plan) do
        local end_frame = cue.dur
        if pass_id == "P2" and tpl_fps then
            -- AutoSubs' rule: endFrame counts template frames, not timeline frames.
            end_frame = H.end_frame_for(cue.dur, fps, tpl_fps)
        end
        cue.end_frame = end_frame
        clips[i] = { mediaPoolItem = template, mediaType = 1, startFrame = 0, endFrame = end_frame,
            recordFrame = entry.start_frame + cue.rel, trackIndex = track }
    end
    step(entry.cfg.id .. " " .. pass_id .. " MediaPool:AppendToTimeline x" .. #clips)
    local started = now_s()
    local returned = list_of(get(S.media_pool, "AppendToTimeline", clips))
    local seconds = now_s() - started
    local live = 0
    for _, item in ipairs(returned) do
        if is_live_item(item) then live = live + 1 end
    end
    local placed = items_in_track(tl, "video", track)
    local infos = {}
    for _, item in ipairs(placed) do
        infos[#infos + 1] = item_info(item)
    end
    local rows, exact_start, exact_dur, inside = {}, 0, 0, 0
    local rule_hits = {}
    local beyond = "not planned"
    for i, cue in ipairs(plan) do
        local want = entry.start_frame + cue.rel
        local got
        for _, inf in ipairs(infos) do
            if inf.start == want then got = inf break end
        end
        local matched = got and H.matching_rules(got.duration, H.duration_rules(cue.end_frame, fps, tpl_fps)) or ""
        if cue.beyond_end then
            beyond = got and string.format("placed at %s, duration %s", tostring(got.start), tostring(got.duration)) or "not placed"
        else
            inside = inside + 1
            if got then
                exact_start = exact_start + 1
                if got.duration == cue.dur then exact_dur = exact_dur + 1 end
                for rule in matched:gmatch("[^,]+") do
                    rule_hits[rule] = (rule_hits[rule] or 0) + 1
                end
            end
        end
        rows[i] = string.format("rel=%d endFrame=%d want %d+%d got %s", cue.rel, cue.end_frame, want, cue.dur,
            got and string.format("%s..%s dur=%s rules=%s", tostring(got.start), tostring(got["end"]),
                tostring(got.duration), matched ~= "" and matched or "none") or "MISSING")
    end
    for _, row in ipairs(rows) do
        emit("      " .. row)
    end
    local texts_ok = 0
    for i, item in ipairs(placed) do
        if set_text(item, SAMPLE_TEXTS[(i - 1) % #SAMPLE_TEXTS + 1]) then
            texts_ok = texts_ok + 1
        end
    end
    -- If endFrame counts template frames, a template slower than the timeline
    -- cannot express every duration: one template frame spans several timeline frames.
    local granularity = ""
    if pass_id == "P2" and tpl_fps and tpl_fps.num * fps.den < fps.num * tpl_fps.den then
        granularity = string.format("; template runs at %s fps, so one endFrame step is %.3f timeline frames",
            H.fps_text(tpl_fps), (fps.num * tpl_fps.den) / (fps.den * tpl_fps.num))
    end
    -- P1 is only there to notice a version that counts endFrame in timeline frames.
    result(string.format("textplus.%s.%s", entry.cfg.id, pass_id),
        (exact_start == inside and exact_dur == inside) and "PASS" or pass_id == "P1" and "INFO" or "WARN", string.format(
            "%d/%d at the right frame, %d/%d with the intended duration; returned %d handles (%d live), track has %d; "
            .. "text set on %d; beyond the end: %s; duration rules %s; %d s%s",
            exact_start, inside, exact_dur, inside, #returned, live, #placed, texts_ok, beyond, H.describe(rule_hits), seconds,
            granularity))
    step(entry.cfg.id .. " " .. pass_id .. " cleanup")
    if #placed > 0 then
        get(tl, "DeleteClips", placed, false)
    end
    local deleted = outcome(tl, "DeleteTrack", "video", track)
    local after = snapshot_items(tl)
    result(string.format("textplus.%s.%s.cleanup", entry.cfg.id, pass_id),
        (after == before and track_count(tl, "video") == tracks_before) and "PASS" or "FAIL",
        string.format("DeleteTrack=%s, video tracks %d -> %d, other content %s", H.describe(deleted), tracks_before,
            track_count(tl, "video"), after == before and "unchanged" or "CHANGED"))
    return { pass = pass_id, timeline = entry.cfg.id, fps = H.fps_text(fps), drop = entry.drop,
        exact_start = exact_start, exact_duration = exact_dur, planned_inside = inside,
        beyond_end = beyond, rule_hits = rule_hits, rows = rows, seconds = seconds }
end

-- Adds a video track, or returns nil when Resolve did not add one.
local function add_video_track(tl, name)
    local before = track_count(tl, "video")
    get(tl, "AddTrack", "video")
    local track = track_count(tl, "video")
    if track ~= before + 1 then
        return nil
    end
    if name then
        get(tl, "SetTrackName", "video", track, name)
    end
    return track
end

local function drop_track(tl, track)
    local items = items_in_track(tl, "video", track)
    if #items > 0 then
        get(tl, "DeleteClips", items, false)
    end
    return get(tl, "DeleteTrack", "video", track) == true
end

-- What AppendToTimeline does when the slot is taken. The bridge must never do
-- this; it tells how much a wrong track index could damage.
local function occupied_slot_test(entry, template)
    local tl = entry.tl
    set_current_timeline(tl)
    local track = add_video_track(tl)
    if not track then
        result("textplus.occupied_slot", "FAIL", "AddTrack video did not add a track")
        return
    end
    local function append(record, frames)
        return list_of(get(S.media_pool, "AppendToTimeline", { {
            mediaPoolItem = template, mediaType = 1, startFrame = 0, endFrame = frames,
            recordFrame = entry.start_frame + record, trackIndex = track,
        } }))
    end
    local function describe_track()
        local parts = {}
        for _, item in ipairs(items_in_track(tl, "video", track)) do
            local info = item_info(item)
            parts[#parts + 1] = tostring(info.start) .. ".." .. tostring(info["end"])
        end
        return table.concat(parts, " ")
    end
    append(100, 50)
    local before = describe_track()
    step("MediaPool:AppendToTimeline onto an occupied slot")
    local returned = append(110, 10)
    result("textplus.occupied_slot", "INFO", string.format("returned %d handle(s), first live=%s; track before [%s] after [%s]",
        #returned, tostring(is_live_item(returned[1])), before, describe_track()))
    drop_track(tl, track)
end

local function perf_test(entry, template, label, count, write_text)
    local tl = entry.tl
    set_current_timeline(tl)
    local before = snapshot_items(tl)
    local track = add_video_track(tl)
    if not track then
        result("textplus.perf_" .. label, "FAIL", "AddTrack video did not add a track")
        return
    end
    local clips = {}
    for i = 1, count do
        clips[i] = { mediaPoolItem = template, mediaType = 1, startFrame = 0, endFrame = 20,
            recordFrame = entry.start_frame + (i - 1) * 25, trackIndex = track }
    end
    step("perf " .. label .. ": AppendToTimeline x" .. count)
    local started = now_s()
    get(S.media_pool, "AppendToTimeline", clips)
    local append_s = now_s() - started
    local placed = items_in_track(tl, "video", track)
    started = now_s()
    local ok_count = 0
    for i, item in ipairs(placed) do
        if write_text(item, SAMPLE_TEXTS[(i - 1) % #SAMPLE_TEXTS + 1]) then
            ok_count = ok_count + 1
        end
    end
    local text_s = now_s() - started
    drop_track(tl, track)
    result("textplus.perf_" .. label, (#placed == count and ok_count == count) and "INFO" or "WARN", string.format(
        "%d asked, %d placed in %d s, text written on %d in %d s", count, #placed, append_s, ok_count, text_s))
    result("textplus.perf_" .. label .. ".cleanup", snapshot_items(tl) == before and "PASS" or "FAIL")
    return { asked = count, placed = #placed, append_s = append_s, text_ok = ok_count, text_s = text_s }
end

-- Resolve's own viewer export, as extract_frame in subtitulos_davinci_core.lua uses it.
local function export_still(entry, item, name)
    local info = item_info(item)
    if type(info.start) ~= "number" or type(info["end"]) ~= "number" then
        return nil
    end
    local frame = math.floor((info.start + info["end"]) / 2)
    -- On Edit the still is of the media pool clip in the viewer, if there is one.
    get(resolve, "OpenPage", "color")
    get(entry.tl, "SetCurrentTimecode", H.frame_to_timecode(frame, entry.fps.nominal, entry.drop))
    wait_s(0.5)
    local path = join(WORK_DIR, "out", "stills", name .. ".png")
    if get(S.project, "ExportCurrentFrameAsStill", path) ~= true then
        return nil
    end
    for _ = 1, 50 do
        if file_exists(path) ~= false then
            return path
        end
        wait_s(0.1)
    end
    return nil
end

-- Installed font families and their styles: { [family] = { [style] = ... } }
-- in Resolve 21.0.4.
local function font_styles()
    local found, manager = pcall(function() return fu and fu.FontManager end)
    local list = found and manager and get(manager, "GetFontList") or nil
    return type(list) == "table" and list or {}
end

-- Text+ draws a caption with one font and no fallback, so each writing system
-- needs a family that has its glyphs. Index = position in SAMPLE_TEXTS; the
-- families are the ones font_fallback.lua offers for that script.
local SCRIPT_FONTS = {
    [2] = { "Hiragino Sans", "Yu Gothic UI", "Yu Gothic", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP" },
    [4] = { "Geeza Pro", "Segoe UI", "Tahoma", "Noto Sans Arabic", "Noto Naskh Arabic" },
    [6] = { "PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC", "Noto Sans SC" },
    [7] = { "Apple SD Gothic Neo", "Malgun Gothic", "Noto Sans CJK KR", "Noto Sans KR" },
    [8] = { "Arial Hebrew", "Segoe UI", "Arial", "Noto Sans Hebrew" },
    [9] = { "Thonburi", "Leelawadee UI", "Tahoma", "Noto Sans Thai" },
}

local function pick_font(fonts, families)
    for _, family in ipairs(families) do
        if type(fonts[family]) == "table" then
            local styles = {}
            for key, value in pairs(fonts[family]) do
                styles[#styles + 1] = type(key) == "number" and tostring(value) or tostring(key)
            end
            table.sort(styles)
            for _, wanted in ipairs({ "Regular", "W3", "Book", "Roman" }) do
                for _, style in ipairs(styles) do
                    if style == wanted then
                        return family, style, styles
                    end
                end
            end
            return family, styles[1], styles
        end
    end
    return nil
end

-- Kept on TT, with one still per clip: every sample in the template's own font,
-- then the scripts that need another font in that font.
local function glyph_showcase(entry, template)
    local tl = entry.tl
    set_current_timeline(tl)
    get(resolve, "OpenPage", "edit")
    local track = add_video_track(tl, GLYPH_TRACK_NAME)
    if not track then
        result("textplus.glyph_showcase", "FAIL", "AddTrack video did not add a track")
        return
    end
    local fonts = font_styles()
    local font_count = 0
    for _ in pairs(fonts) do
        font_count = font_count + 1
    end
    local plan = {}
    for i, text in ipairs(SAMPLE_TEXTS) do
        plan[#plan + 1] = { sample = i, text = text, name = string.format("glyph_%02d_default", i) }
    end
    for i = 1, #SAMPLE_TEXTS do
        if SCRIPT_FONTS[i] then
            local family, style, styles = pick_font(fonts, SCRIPT_FONTS[i])
            if family then
                plan[#plan + 1] = { sample = i, text = SAMPLE_TEXTS[i], family = family, style = style,
                    styles = styles, name = string.format("glyph_%02d_font", i) }
            end
        end
    end
    -- 2 s clips every 3 s, so they cannot overlap even if Resolve stretches
    -- endFrame by the template/timeline frame-rate ratio.
    local dur = H.round_half_up(2 * entry.fps.num / entry.fps.den)
    local spacing = H.round_half_up(3 * entry.fps.num / entry.fps.den)
    local clips = {}
    for i = 1, #plan do
        clips[i] = { mediaPoolItem = template, mediaType = 1, startFrame = 0, endFrame = dur,
            recordFrame = entry.start_frame + 500 + (i - 1) * spacing, trackIndex = track }
    end
    step("glyph showcase: AppendToTimeline x" .. #clips)
    get(S.media_pool, "AppendToTimeline", clips)
    local placed = items_in_track(tl, "video", track)
    table.sort(placed, function(a, b) return (tonumber(get(a, "GetStart")) or 0) < (tonumber(get(b, "GetStart")) or 0) end)
    local stills = 0
    for i, row in ipairs(plan) do
        local item = placed[i]
        if item then
            row.text_ok = set_text(item, row.text)
            local tool = textplus_tool(item)
            if tool and row.family then
                call(tool, "SetInput", "Font", row.family)
                call(tool, "SetInput", "Style", row.style)
            end
            if tool then
                row.font_read, row.style_read = get(tool, "GetInput", "Font"), get(tool, "GetInput", "Style")
            end
            row.still = export_still(entry, item, row.name)
            if row.still then stills = stills + 1 end
        end
        emit(string.format("      %s font=%s/%s text ok=%s still=%s", row.name, tostring(row.font_read),
            tostring(row.style_read), tostring(row.text_ok), row.still and "yes" or "no"))
    end
    result("textplus.glyph_showcase", (#placed == #plan and stills == #plan) and "PASS" or "WARN", string.format(
        "%d clips asked, %d placed, %d stills, %d font families installed", #plan, #placed, stills, font_count))
    return plan
end

-- One caption with the bundled animated macro, written the way the app does it.
local function macro_test(entry, template)
    local tl = entry.tl
    set_current_timeline(tl)
    get(resolve, "OpenPage", "edit")
    local track = add_video_track(tl, MACRO_TRACK_NAME)
    if not track then
        result("textplus.macro", "FAIL", "AddTrack video did not add a track")
        return
    end
    step("macro: AppendToTimeline")
    get(S.media_pool, "AppendToTimeline", { { mediaPoolItem = template, mediaType = 1, startFrame = 0, endFrame = 50,
        recordFrame = entry.start_frame + 200, trackIndex = track } })
    local item = items_in_track(tl, "video", track)[1]
    local info = {}
    if item then
        info = item_info(item)
        info.comps = get(item, "GetFusionCompCount")
        info.text_ok, info.text_back, info.comp_rate = set_macro_text(item, SAMPLE_TEXTS[1])
        info.still = export_still(entry, item, "macro")
    end
    result("textplus.macro", (item and info.text_ok and info.still) and "PASS" or "WARN", string.format(
        "placed=%s duration=%s comps=%s text ok=%s comp rate=%s timeline fps=%s still=%s", tostring(item ~= nil),
        tostring(info.duration), tostring(info.comps), tostring(info.text_ok), tostring(info.comp_rate),
        H.fps_text(entry.fps), info.still and "yes" or "no"))
    return info
end

local function section_textplus(env)
    heading("7. Text+ placement with MediaPool:AppendToTimeline")
    guard_throwaway()
    local bin = caption_bin()
    if not bin then
        return
    end
    local templates = {}
    for _, clip in ipairs(clips_in(bin)) do
        local props = clip_properties(clip)
        templates[#templates + 1] = props
        -- Resolve translates Type; subtitulos_davinci_core.lua matches it against titleStrings.
        kv("template " .. tostring(get(clip, "GetName")), props)
    end
    local basic = template_named(bin, BASIC_TEMPLATE)
    local macro = template_named(bin, MACRO_TEMPLATE_PREFIX)
    result("template.clips", (basic and macro) and "PASS" or "FAIL", string.format("%d clips; \"%s\" found=%s, \"%s ...\" found=%s",
        #templates, BASIC_TEMPLATE, tostring(basic ~= nil), MACRO_TEMPLATE_PREFIX, tostring(macro ~= nil)))
    if not basic then
        return
    end
    local tpl_fps = H.parse_fps(get(basic, "GetClipProperty", "FPS"))
    kv("template FPS", tostring(get(basic, "GetClipProperty", "FPS")) .. " -> " .. H.fps_text(tpl_fps))
    local data = { templates = templates, template_fps = H.fps_text(tpl_fps), passes = {} }
    record("textplus", data)
    for _, cfg in ipairs(CONFIGS) do
        local entry = env.timelines[cfg.id]
        if entry and not cfg.audio then
            for _, pass_id in ipairs({ "P1", "P2" }) do
                guard_throwaway()
                data.passes[#data.passes + 1] = place_pass(entry, basic, tpl_fps, pass_id)
                flush()
            end
        end
    end
    if env.timelines.TT then
        occupied_slot_test(env.timelines.TT, basic)
        if macro then
            data.macro = macro_test(env.timelines.TT, macro)
        end
        data.glyphs = glyph_showcase(env.timelines.TT, basic)
    end
    if env.timelines.T5 then
        data.perf_basic = perf_test(env.timelines.T5, basic, "basic", 100, set_text)
        if macro then
            data.perf_macro = perf_test(env.timelines.T5, macro, "macro", 50, set_macro_text)
        end
    end
    save_project()
    return true
end

---------------------------------------------------------------------------
-- 8. SRT import and calibration
---------------------------------------------------------------------------

local function subtitle_items(tl)
    local all, tracks = {}, {}
    for index = 1, track_count(tl, "subtitle") do
        local items = items_in_track(tl, "subtitle", index)
        for _, item in ipairs(items) do
            all[#all + 1] = item
        end
        tracks[index] = { name = get(tl, "GetTrackName", "subtitle", index), items = #items,
            locked = get(tl, "GetIsTrackLocked", "subtitle", index) }
    end
    return all, tracks
end

local function srt_readback(entry, items, tracks)
    local cues = H.srt_cue_plan(entry.cfg.srt, entry.start_frame, entry.fps)
    local infos, by_tag = {}, {}
    for _, item in ipairs(items) do
        local inf = item_info(item)
        inf.start_subframe = get(item, "GetStart", true)
        inf.end_subframe = get(item, "GetEnd", true)
        infos[#infos + 1] = inf
        local tag = type(inf.name) == "string" and inf.name:match("^%s*(C%d%d)") or nil
        if tag then by_tag[tag] = inf end
    end
    local matched_by = "text tag"
    local found = 0
    for _ in pairs(by_tag) do found = found + 1 end
    if found == 0 and #infos == #cues then
        -- GetName did not return the text; fall back to time order.
        table.sort(infos, function(a, b) return (tonumber(a.start) or 0) < (tonumber(b.start) or 0) end)
        for i, cue in ipairs(cues) do
            by_tag[cue.tag] = infos[i]
        end
        matched_by, found = "time order (GetName gave no tags)", #cues
    end
    local start_pairs, end_pairs = {}, {}
    local text_ok = 0
    for _, cue in ipairs(cues) do
        local got = by_tag[cue.tag]
        local p_start = H.predict_cue_frame(cue.start_ms, entry.fps, entry.start_frame, entry.drop)
        local p_end = H.predict_cue_frame(cue.end_ms, entry.fps, entry.start_frame, entry.drop)
        start_pairs[#start_pairs + 1] = { measured = got and tonumber(got.start) or nil, predicted = p_start }
        end_pairs[#end_pairs + 1] = { measured = got and tonumber(got["end"]) or nil, predicted = p_end }
        if got and got.name == cue.text then text_ok = text_ok + 1 end
        emit(string.format("      %s srt %s target %d got %s..%s (subframe %s..%s) real %d label %d relative %d",
            cue.tag, H.format_srt_time(cue.start_ms), cue.target, tostring(got and got.start), tostring(got and got["end"]),
            tostring(got and got.start_subframe), tostring(got and got.end_subframe),
            p_start.real_round, p_start.label_round, p_start.relative_round))
    end
    local function top(ranked)
        local parts = {}
        for i = 1, math.min(4, #ranked) do
            local r = ranked[i]
            parts[#parts + 1] = string.format("%s exact %d/%d, within 1 %d/%d, max %d", r.rule, r.score.exact,
                r.score.n, r.score.within1, r.score.n, r.score.max_abs)
        end
        return parts
    end
    local start_rank = H.score_rules(start_pairs)
    local end_rank = H.score_rules(end_pairs)
    local start_top, end_top = top(start_rank), top(end_rank)
    local best_start, best_end = H.best_rules(start_rank), H.best_rules(end_rank)
    local note = ""
    if entry.cfg.srt == "rounding" then
        note = "; at an integer rate from 00:00:00:00 the time models coincide, so this timeline only separates rounding from truncation"
    end
    result("srt." .. entry.cfg.id .. ".calibration", found == #cues and "INFO" or "WARN", string.format(
        "%d/%d cues found by %s, %d with identical text; best start rule(s) %s; best end rule(s) %s; starts: %s; ends: %s%s",
        found, #cues, matched_by, text_ok, table.concat(best_start, "="), table.concat(best_end, "="),
        table.concat(start_top, " | "), table.concat(end_top, " | "), note))
    kv(entry.cfg.id .. " subtitle tracks after the insertion", tracks)
    return { timeline = entry.cfg.id, fps = H.fps_text(entry.fps), drop = entry.drop, start_frame = entry.start_frame,
        tracks = tracks, tracks_before = entry.cfg.subtitle_tracks, first_locked = entry.cfg.lock_first_subtitle_track,
        found = found, planned = #cues, matched_by = matched_by, text_ok = text_ok,
        best_start = best_start, best_end = best_end, start_ranking = start_top, end_ranking = end_top, items = infos }
end

local function section_srt(env)
    heading("8. SRT import and calibration")
    local calibrations = {}
    for _, cfg in ipairs(CONFIGS) do
        local entry = env.timelines[cfg.id]
        if cfg.srt and entry then
            guard_throwaway()
            local items, tracks = subtitle_items(entry.tl)
            local srt_name = "probe_" .. cfg.id .. ".srt"
            if #items > 0 then
                calibrations[#calibrations + 1] = srt_readback(entry, items, tracks)
            else
                local clip = clip_named(env.fixtures, srt_name)
                if not clip then
                    local cues = H.srt_cue_plan(cfg.srt, entry.start_frame, entry.fps)
                    local path = join(WORK_DIR, "out", "srt", srt_name)
                    local wrote, how = write_file(path, H.srt_document(cues, cfg.id == "T4"))
                    result("srt." .. cfg.id .. ".write", wrote and "PASS" or "FAIL", tostring(how))
                    if wrote then
                        clip = import_into(env.fixtures, path, srt_name)
                    end
                end
                if clip then
                    action(string.format("Abre el timeline \"%s\" en la página Edición. En la bandeja \"%s\" del Media Pool haz clic "
                        .. "derecho en \"%s\" > \"Insertar subtítulos seleccionados en…\" > \"Línea de tiempo con código de tiempo\".",
                        timeline_name(cfg), FIXTURE_BIN, srt_name),
                        string.format("Open the timeline \"%s\" on the Edit page. In the Media Pool bin \"%s\" right-click \"%s\" > "
                        .. "\"Insert Selected Subtitles to…\" > \"Timeline Using Timecode\".", timeline_name(cfg), FIXTURE_BIN, srt_name))
                end
            end
            flush()
        end
    end
    record("srt", calibrations)
    if #calibrations > 0 then
        save_project()
    end
end

---------------------------------------------------------------------------
-- Main
---------------------------------------------------------------------------

local function choose_report_path()
    if WORK_DIR and usable_dir(join(WORK_DIR, "out")) then
        return join(WORK_DIR, "out", "report_" .. RUN_ID .. ".txt")
    end
    if fu then
        local temp = get(fu, "MapPath", "Temp:")
        if type(temp) == "string" and temp ~= "" then
            local last = temp:sub(-1)
            if last ~= "/" and last ~= "\\" then
                temp = temp .. SEP
            end
            return temp .. "autosubs_probe_report_" .. RUN_ID .. ".txt"
        end
    end
    return nil
end

local function summary()
    heading("Summary")
    local counts = {}
    for _, r in ipairs(Report.results) do
        counts[r.status] = (counts[r.status] or 0) + 1
    end
    kv("results", counts)
    for _, r in ipairs(Report.results) do
        if r.status == "FAIL" or r.status == "WARN" then
            emit("  " .. r.status .. " " .. r.id .. (r.detail ~= "" and (" :: " .. r.detail) or ""))
        end
    end
    if #Report.actions > 0 then
        heading("Pasos manuales, y luego ejecuta la sonda otra vez / Manual steps, then run the probe again")
        for i, step_text in ipairs(Report.actions) do
            emit(string.format("  %d. ES: %s", i, step_text.es))
            emit("     EN: " .. step_text.en)
        end
    end
    kv("report", H.escape_bytes(tostring(Report.path)))
    if WORK_DIR and usable_dir(join(WORK_DIR, "out")) then
        local results_path = join(WORK_DIR, "out", "results_" .. RUN_ID .. ".json")
        Report.data.results = Report.results
        Report.data.actions = Report.actions
        local wrote = write_file(results_path, H.json(Report.data))
        kv("results file", wrote and H.escape_bytes(results_path) or "could not be written")
    end
end

-- A finished section leaves a marker, so the second run only reads the SRT
-- clips back. Keyed by project, so a new throwaway project starts over.
local function done_marker(name)
    local id = tostring(get(S.project, "GetUniqueId") or "project"):gsub("[^%w%-]", "")
    return join(WORK_DIR, "out", "done_" .. name .. "_" .. id .. ".txt")
end

local function main()
    Report.path = choose_report_path()
    emit("AutoSubs timeline probe " .. PROBE_VERSION .. " run " .. RUN_ID)
    local function run(name, fn, ...)
        local ok, value = pcall(fn, ...)
        if not ok then
            result("section." .. name, "FAIL", "script error: " .. tostring(value))
        end
        flush()
        if ok then
            return value
        end
        return nil
    end
    local function run_once(name, fn, ...)
        local marker = done_marker(name)
        if file_exists(marker) then
            heading(name .. ": measured in an earlier run, not repeated")
        elseif run(name, fn, ...) then
            write_file(marker, RUN_ID)
        end
    end
    if run("environment", section_environment) then
        run("sandbox", section_sandbox)
        run("file_io", section_file_io)
        if run("current", section_current) then
            if not is_throwaway_project() then
                heading("Timeline tests skipped")
                emit("  This project's name does not start with " .. PROJECT_PREFIX .. ", so nothing in it was changed.")
                action("Para medir audio, Text+ y SRT: crea un proyecto nuevo y vacío llamado \"" .. PROJECT_PREFIX .. "\", "
                    .. "ábrelo y ejecuta otra vez Área de trabajo > Secuencias de comandos > AutoSubs Timeline Probe.",
                    "To measure audio, Text+ and SRT: create a new, empty project named \"" .. PROJECT_PREFIX .. "\", "
                    .. "open it and run Workspace > Scripts > SubtitulosDaVinci Timeline Probe again.")
            elseif not usable_dir(join(WORK_DIR or "", "fixtures")) then
                result("setup", "FAIL", "fixtures are missing in " .. H.escape_bytes(tostring(WORK_DIR))
                    .. ": run npm run timeline-probe -- install")
            else
                local env = run("setup", section_setup)
                if env then
                    -- SRT readback first, so a crash later cannot lose it.
                    run("srt", section_srt, env)
                    run_once("render", section_render, env)
                    run_once("textplus", section_textplus, env)
                end
            end
        end
    end
    summary()
    flush()
end

main()
