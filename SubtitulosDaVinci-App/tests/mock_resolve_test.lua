-- Tests of the Resolve script against a pretend Resolve (mock_resolve.lua).
--
-- Run from the SubtitulosDaVinci-App directory:
--   luajit tests/mock_resolve_test.lua
--
-- Each scenario starts the real launcher code and server loop and talks to it
-- through a real mailbox folder, the way the desktop app does. Everything runs
-- twice: with the Lua libraries of Resolve 21.0 and without the ones the 21.1.2
-- sandbox removed.

local HERE = (arg and arg[0] and arg[0]:match("(.*/)")) or "./"
local mock = assert(loadfile(HERE .. "mock_resolve.lua"))()
local MODULES = mock.MODULES
local json = assert(loadfile(MODULES .. "/dkjson.lua"))()
local format, floor = string.format, math.floor

local say = print -- the server's own output is hidden while a scenario runs
local PASS, FAIL = 0, 0
local function check(cond, label, extra)
    if cond then
        PASS = PASS + 1
    else
        FAIL = FAIL + 1
        say("  FAIL " .. label .. (extra ~= nil and (" -> " .. tostring(extra)) or ""))
    end
end
local function same(got, want, label)
    check(got == want, label, format("got %s, want %s", tostring(got), tostring(want)))
end
local function section(name) print("\n" .. name) end

local root = os.tmpname()
os.remove(root)
os.execute('mkdir -p "' .. root .. '"')
local runs = 0

-- ---------------------------------------------------------------------------
-- The desktop app's side of the mailbox
-- ---------------------------------------------------------------------------

local App = {}
App.__index = App
local next_id = 1766430000000000

-- JSON the way the app writes it: ASCII only.
local function ascii_json(value)
    local text = json.encode(value)
    return (text:gsub("[\194-\244][\128-\191]+", function(char)
        local cp = 0
        local first = char:byte()
        if first < 0xE0 then cp = first - 0xC0 elseif first < 0xF0 then cp = first - 0xE0 else cp = first - 0xF0 end
        for i = 2, #char do cp = cp * 64 + char:byte(i) - 128 end
        if cp < 0x10000 then return format("\\u%04x", cp) end
        cp = cp - 0x10000
        return format("\\u%04x\\u%04x", 0xD800 + floor(cp / 1024), 0xDC00 + cp % 1024)
    end))
end

function App:post(func, data, opts)
    opts = opts or {}
    next_id = next_id + 1
    local id = opts.id or format("%.0f", next_id)
    local request = { func = func }
    for k, v in pairs(data or {}) do request[k] = v end
    local body = opts.body or ascii_json(request)
    local lines = { json.encode({
        protocol = opts.protocol or 2, id = id, bytes = opts.bytes or #body,
        created = (self.world.clock + (opts.age and -opts.age or 0)) * 1000,
        timeoutSecs = opts.timeout or 60,
    }) }
    -- Cut anywhere, even inside an escape.
    local step = opts.step or 1000
    for from = 1, #body, step do lines[#lines + 1] = body:sub(from, from + step - 1) end
    mock.write_file(self.dir .. "/request.json", table.concat(lines, "\n") .. "\n")
    self.last_id = id
    return id
end

local function read_message(path)
    local text = mock.read_file(path)
    if not text then return nil end
    for line in text:gmatch("[^\n]*") do assert(#line < 65535, "a line is too long for ReadLine") end
    assert(not text:find("[\128-\255]"), "a reply is not ASCII")
    local first, rest = text:match("^([^\n]*)\n(.*)$")
    return json.decode(first), (rest:gsub("[\r\n]", ""))
end

function App:response(id)
    local header, body = read_message(self.dir .. "/response.json")
    if not header or header.id ~= id then return nil end
    same(header.protocol, 2, "the reply has the protocol version")
    same(header.bytes, #body, "the reply has its length")
    return json.decode(body), header
end

function App:wait_for(id, ticks)
    for _ = 1, ticks or 4000 do
        local body, header = self:response(id)
        if header then return body, header end
        coroutine.yield()
    end
    return nil
end

function App:ask(func, data, opts)
    return self:wait_for(self:post(func, data, opts))
end

-- Ask for an export and follow it the way the app does.
function App:export(data)
    local started = self:ask("ExportAudio", data)
    if not started.started then return started, started end
    for _ = 1, 1000 do
        local progress = self:ask("GetExportProgress")
        if not progress.active then return progress, started end
        for _ = 1, 5 do coroutine.yield() end
    end
end

-- Hand a timeline to the world of another script, as when AutoSubs is started again.
local function move_in(timeline, project, world)
    world.project.id = project.id
    world.timeline, world.timelines = timeline, { timeline }
    timeline.world = world
end

-- Start the launcher's bootstrap with `script` playing the app. Returns the world
-- after the server has left.
local function with_server(opts, script)
    runs = runs + 1
    local dir = root .. "/run" .. runs
    os.execute('mkdir -p "' .. dir .. '/out"')
    local world = mock.install(opts)
    local app = setmetatable({ world = world, dir = opts.mailbox or dir, out = dir .. "/out" }, App)
    local routine = coroutine.create(function()
        script(app, world, world.timeline)
        app:post("Exit")
    end)
    world.on_wait = function()
        if coroutine.status(routine) == "dead" then return end
        local ok, err = coroutine.resume(routine)
        if not ok then
            check(false, "the scenario ran", debug.traceback(routine, tostring(err)))
            app:post("Exit")
        end
    end
    local quiet = print
    if not os.getenv("VERBOSE") then print = function() end end
    local boot = assert(mock.real.loadfile(MODULES .. "/bootstrap.lua"))()
    local ok, err = xpcall(function()
        boot(opts.modules and "/nowhere" or MODULES .. "/..", "", false, {
            mailbox_dir = app.dir, mode = "manual", modules = opts.modules,
        })
    end, debug.traceback)
    print = quiet
    mock.uninstall()
    check(ok, "the server ran", err)
    same(coroutine.status(routine), "dead", "the scenario ended")
    same(world.frozen, nil, "nothing that freezes Resolve was read")
    same(world.crashed, nil, "nothing that closes Resolve was called")
    for _, tl in ipairs(world.timelines) do same(tl.lock_calls, 0, "no track was locked or unlocked") end
    return world
end

local function transcript(list, extra)
    local segments = {}
    for n, cue in ipairs(list) do
        segments[n] = { start = cue[1], ["end"] = cue[2], text = cue[3] or ("caption " .. n), speaker_id = cue.speaker }
    end
    local doc = { transcriptId = "tx-1", segments = segments, language = "en" }
    for k, v in pairs(extra or {}) do doc[k] = v end
    return doc
end

local function add_request(list, extra, doc)
    local request = { templateName = "AutoSubs Caption", subtitleData = transcript(list, doc) }
    for k, v in pairs(extra or {}) do request[k] = v end
    return request
end

local function spans(track)
    local parts = {}
    for _, item in ipairs(track and track.items or {}) do
        parts[#parts + 1] = item.start .. "+" .. item.duration
    end
    return table.concat(parts, " ")
end

local FONTS = {}
for _, name in ipairs({ "Arial Rounded MT Bold", "Arial", "Hiragino Sans", "Heiti SC", "Geeza Pro", "Comic Test" }) do
    FONTS[name] = { Regular = "x", Bold = "x" }
end
FONTS["Hiragino Sans"] = { W3 = "x", W6 = "x" }

-- ---------------------------------------------------------------------------
-- Pure parts
-- ---------------------------------------------------------------------------

-- Load one module on its own.
local function module(name)
    mock.install({ fonts = FONTS })
    SDV_PLATFORM = "OSX"
    local cache = {}
    function SDV_require(wanted)
        if not cache[wanted] then
            cache[wanted] = assert(mock.real.loadfile(MODULES .. "/" .. wanted .. ".lua"))()
        end
        return cache[wanted]
    end
    return SDV_require(name)
end

section("exact frame rates")
do
    local timecode = module("timecode")
    local cases = {
        -- setting, drop, num, den, frame at 2 h
        { 23.976, "0", 24000, 1001, 172627 }, { 24, "0", 24, 1, 172800 }, { 25, "0", 25, 1, 180000 },
        { 29.97, "1", 30000, 1001, 215784 }, { 29.97, "0", 30000, 1001, 215784 }, { "30", "0", 30, 1, 216000 },
        { 50, "0", 50, 1, 360000 }, { "59.94", "1", 60000, 1001, 431568 }, { 60, "1", 60, 1, 432000 },
    }
    for _, c in ipairs(cases) do
        local rate = timecode.rate(c[1], c[2])
        local name = tostring(c[1]) .. (c[2] == "1" and " DF" or "")
        same(rate.num .. "/" .. rate.den, c[3] .. "/" .. c[4], name .. " is the exact fraction")
        same(timecode.to_frames(7200, rate), c[5], name .. " at two hours")
        for _, frame in ipairs({ 0, 1, 1799, 1800, 17982, 86400, 107892, 215784 }) do
            same(timecode.to_frames(timecode.to_seconds(frame, rate), rate), frame, name .. " frame round trip")
        end
    end
    same(timecode.rate(60, "1").drop, false, "drop frame needs an NTSC rate")
    same(timecode.rate("0"), nil, "zero is not a rate")
    same(timecode.to_timecode(107892, timecode.rate(29.97, "1")), "01:00:00;00", "29.97 DF hour")
    same(timecode.to_timecode(215784, timecode.rate(59.94, "1")), "01:00:00;00", "59.94 DF hour")
    same(timecode.to_timecode(107892, timecode.rate(29.97, "0")), "00:59:56:12", "29.97 NDF hour of time")
    same(timecode.to_timecode(86400, timecode.rate(23.976)), "01:00:00:00", "23.976 hour of timecode")
end

section("messages the app reads and writes")
do
    -- The same files are read by the tests of resolve_bridge.rs.
    local mailbox = module("mailbox")
    local world = mock.install({})
    world.clock = 1766430010
    local text = "Canción 日本 😀"
    local dir = root .. "/fixtures"
    os.execute('mkdir -p "' .. dir .. '"')
    local function fixture(name) return mock.read_file(HERE .. "fixtures/mailbox/" .. name) end
    mock.write_file(dir .. "/request.json", fixture("request.json"))
    local box = mailbox.open(dir, json, fusion)
    local request = box:take()
    same(request.id, "1766430000000001", "the app's request is read")
    same(request.data.func, "Ping", "with its function")
    same(request.data.text, text .. ' "x" \\ --> ]] \n tab\t', "and its text")

    box:respond(request.id, true, json.encode({ message = text, n = 2, list = { 1, 2 } }))
    local header, body = mailbox.decode_message(json, mock.read_file(dir .. "/response.json"))
    local want_header, want_body = mailbox.decode_message(json, fixture("response.json"))
    for key, value in pairs(want_header) do same(header[key], value, "answer header " .. key) end
    body, want_body = json.decode(body), json.decode(want_body)
    same(body.message, want_body.message, "the answer has its text as markers")
    same(body.n .. #body.list, want_body.n .. #want_body.list, "and the rest")
end

section("clip lengths from templates of another frame rate")
do
    local timecode, plan = module("timecode"), nil
    plan = SDV_require("caption_plan")
    for _, fps in ipairs({ 23.976, 24, 25, 29.97, 30, 50, 59.94, 60 }) do
        local rate = timecode.rate(fps)
        for _, template_fps in ipairs({ 60, 24, 25, 30 }) do
            local tpl = timecode.rate(template_fps)
            local exact, honest, longest, longer = true, true, 0, false
            for duration = 1, 2000 do
                local end_frame, reached = plan.source_range(duration, rate, tpl)
                -- What Resolve makes of it.
                local made = floor(end_frame * rate.num * tpl.den / (rate.den * tpl.num) + 1e-9)
                if made ~= reached then honest = false end
                if reached ~= duration then exact = false end
                if reached > duration and duration >= plan.min_duration(rate, tpl) then longer = true end
                longest = math.max(longest, duration - reached)
            end
            local name = template_fps .. " fps template at " .. fps
            check(honest, name .. " knows the length Resolve makes")
            check(not longer, name .. " never runs into the next caption")
            if template_fps >= fps then check(exact, name .. " reaches every length") end
            check(longest <= math.ceil(fps / template_fps), name .. " is short by at most a template frame", longest)
        end
    end
end

section("caption plan")
do
    local timecode = module("timecode")
    local plan = SDV_require("caption_plan")
    local rate = timecode.rate(24)
    local function lanes(list, extra)
        local opts = { rate = rate, start_frame = 1000, end_frame = 1000 + 24 * 60, min_duration = 2 }
        for k, v in pairs(extra or {}) do opts[k] = v end
        local segments = transcript(list).segments
        return plan.plan(segments, opts)
    end
    local p = lanes({ { 0, 1 }, { 1, 2 }, { 1.5, 3 } })
    same(#p.lanes, 1, "captions that touch or overlap a little share a track")
    same(p.lanes[1].cues[2].duration, 12, "the earlier one ends where the next starts")
    same(p.shortened, 1, "and that is counted")
    p = lanes({ { 0, 1.02 }, { 1, 2 } })
    same(p.lanes[1].cues[1].duration .. " " .. p.shortened, "24 0", "a frame of rounding is not worth telling")
    p = lanes({ { 10, 14, "a" }, { 10.08, 12, "b" }, { 13.9, 16, "c" }, { 20, 21, "d" }, { 20, 23, "e" }, { 20.1, 22, "f" } })
    same(#p.lanes, 1, "captions that start together stay on one track")
    local shown = {}
    for n, cue in ipairs(p.lanes[1].cues) do
        shown[n] = cue.index .. ":" .. cue.segment.text:gsub("\n", "/") .. "@" .. cue.start - 1000 .. "+" .. cue.duration
    end
    same(table.concat(shown, " "), "1:a/b@240+94 3:c@334+50 4:d/e/f@480+72", "in one caption, so that both can be read")
    same(p.together .. " " .. p.shortened .. " " .. p.planned, "3 0 6", "counted apart")
    do
        local words = { { word = "a", start = 1, ["end"] = 2 } }
        local pair = plan.plan({ { start = 1, ["end"] = 3, text = "a", words = words, speaker_id = "2" },
            { start = 1.1, ["end"] = 2, text = "a", words = words } }, { rate = rate, start_frame = 0 }).lanes[1].cues[1].segment
        same(#pair.words .. pair.speaker_id, "22", "with the words of both")
        same(#words, 1, "and the transcript as it was")
    end
    p = lanes({ { 0, 1 }, { 2, 1.5 }, { 5, 6, "  " }, { 59, 90 }, { 60, 61 }, { -3, -1 }, { -1, 1.5 }, { 0 / 0, 1 } })
    local reasons = {}
    for _, cue in ipairs(p.skipped) do reasons[#reasons + 1] = cue.index .. cue.reason end
    same(table.concat(reasons, " "), "3empty 5outside 6outside 8times", "captions that can't be placed are named")
    same(p.lanes[1].cues[#p.lanes[1].cues].duration, 24, "a caption is cut at the end of the timeline")
    for _, lane in ipairs(p.lanes) do
        for _, cue in ipairs(lane.cues) do check(cue.start >= 1000, "nothing starts before the timeline", cue.start) end
    end
end

section("SRT for timecode import")
do
    local timecode = module("timecode")
    local plan = SDV_require("caption_plan")
    for _, case in ipairs({ { 23.976, "0" }, { 24, "0" }, { 25, "0" }, { 29.97, "1" }, { 29.97, "0" }, { 30, "0" },
        { 50, "0" }, { 59.94, "1" }, { 60, "0" } }) do
        local rate = timecode.rate(case[1], case[2])
        local wrong = 0
        for frame = 0, 700000, 37 do
            if floor(plan.srt_ms(frame, rate) / 1000 * rate.num / rate.den) ~= frame then wrong = wrong + 1 end
        end
        same(wrong, 0, case[1] .. " reads back every frame")
    end
    local text = plan.srt({ { start = 86400, duration = 24, segment = { text = "one --> two\r\n\r\nthree" } } },
        timecode.rate(23.976))
    same(text, "1\n01:00:03,613 --> 01:00:04,614\none -> two\nthree\n", "times and text can't break the file")
end

section("fonts")
do
    module("timecode")
    local fonts = SDV_require("font_fallback")
    local function plan(texts, settings, language)
        local segments = {}
        for n, text in ipairs(texts) do segments[n] = { text = text } end
        return fonts.plan(segments, settings, language, true)
    end
    local p = plan({ "Hola, ¿qué tal? ¡Bien!", "Mañana será otro día" }, nil, "es")
    same(p:settings_for("Hola, ¿qué tal? ¡Bien!"), nil, "Spanish keeps the default font")
    same(p:swap(), nil, "and nothing is reported")
    p = plan({ "Привет", "Как дела?" }, { Size = 0.1 }, "ru")
    local settings = p:settings_for("Привет")
    same(settings.Font .. "/" .. settings.Style, "Arial/Bold", "Cyrillic gets Arial")
    same(settings.Size, 0.1, "the rest of the preset stays")
    same(p:swap().to, "Arial", "the change is reported")
    p = plan({ "Uno", "Dos", "Tres", "Cuatro", "Cinco", "Seis", "Siete", "Ocho", "Nueve", "Diez", "こんにちは" }, nil, "es")
    same(p:settings_for("Uno"), nil, "Spanish captions stay as they are")
    same(p:settings_for("こんにちは").Font, "Hiragino Sans", "the Japanese one changes")
    same(p:settings_for("こんにちは").Style, "W6", "to a bold weight")
    p = plan({ "Добрый день" }, { Font = "Comic Test" }, "ru")
    same(p:settings_for("Добрый день").Font, "Comic Test", "a font the app knows nothing about is the user's choice")
    -- Geeza Pro has no full stop, comma or 0 to 9, and Resolve draws a box for them.
    p = plan({ "مرحبا بك", "كيف حالك؟" }, nil, "ar")
    same(p:settings_for("مرحبا بك").Font, "Geeza Pro", "Arabic gets a font of its own")
    p = plan({ "مرحبا بك.", "كيف حالك؟" }, nil, "ar")
    same(p:settings_for("كيف حالك؟").Font, "Arial", "one that has the signs of the text")
    p = plan({ "ᠮᠣᠩᠭᠣᠯ", "ស្តី" }, nil, "km")
    p:settings_for("ស្តី")
    same(p:swap().missing, true, "a script no installed font has is reported")
    check(pcall(p.settings_for, p, nil), "a caption without text is not an error")
end
mock.uninstall()

do
    section("A plain Text+ clip keeps its text")
    local style = module("caption_style")
    -- A clip that answers with `answer(text)` when it is asked for its text.
    local function apply(text, answer)
        local stored
        local tool = { StyledText = { GetConnectedOutput = function() end, GetExpression = function() end } }
        function tool:SetInput(name, value) if name == "StyledText" then stored = value end end
        function tool:GetInput() return answer(stored) end
        local comp = { FindTool = function() end, FindToolByID = function() return tool end }
        return (pcall(style.apply, comp, { templateName = "Text+", text = text }))
    end
    local text = "\194\191Qu\195\169 tal?\nMuy bien" -- "¿Qué tal?" in UTF-8
    check(apply(text, function(kept) return kept end), "the same text")
    check(apply(text, function(kept) return (kept:gsub("\n", "\r\n")) end), "with other line ends")
    check(apply(text, function() return "\191Qu\233 tal?\nMuy bien" end), "in the code of the system")
    check(apply("\228\187\138", function() return "?" end), "not a letter of it in ASCII")
    check(apply(text, function() return nil end), "without an answer")
    check(not apply(text, function() return "" end), "an empty clip is noticed")
    check(not apply(text, function() return "Sample text" end), "so is another text")
end

-- ---------------------------------------------------------------------------
-- The server
-- ---------------------------------------------------------------------------

local function scenarios(sandbox)
    local mode = sandbox and " (sandbox)" or ""
    local function scene(name, opts, script)
        section(name .. mode)
        opts.sandbox, opts.fonts = sandbox, opts.fonts or FONTS
        return with_server(opts, script)
    end

    scene("mailbox", { timeline = { fps = 25, start_frame = 90000 } }, function(app, world)
        local body, header = app:ask("Ping")
        same(body.message, "Pong", "a request is answered")
        same(header.ok, true, "and marked as handled")
        same(mock.read_file(app.dir .. "/request.json") ~= nil, sandbox == true, "the request file is cleaned up if possible")

        local ack = json.decode((mock.read_file(app.dir .. "/ack.json")))
        same(ack.id, app.last_id, "the ack names the request")

        -- The same file again, as after a hot reload.
        local id = app.last_id
        mock.write_file(app.dir .. "/response.json", "gone\n")
        app:post("Ping", nil, { id = id })
        for _ = 1, 20 do coroutine.yield() end
        same(mock.read_file(app.dir .. "/response.json"), "gone\n", "a request is never run twice")

        id = app:post("Ping", nil, { age = 62, timeout = 60 })
        same(app:wait_for(id, 30), nil, "a request nobody waits for any more is ignored")

        body, header = app:ask("Ping", nil, { protocol = 7 })
        same(header.ok, false, "another protocol version is refused")
        same(body.code, "bridge_protocol", "with its code")
        body, header = app:ask("Ping", nil, { body = 'os.exit(3) --{"func":"Ping"}' })
        same(body.code, "bridge_protocol", "a body that isn't JSON is never run")
        body, header = app:ask("print")
        same(body.code, "unknown_function", "an unknown function is refused")
        same(header.ok, false, "as a failure of the bridge")
        body, header = app:ask("JumpToTime", { seconds = "x" })
        same(body.code, "handler_failed", "an error in a handler is reported")

        mock.write_file(app.dir .. "/request.json", "{half a mess")
        for _ = 1, 20 do coroutine.yield() end
        body = app:ask("Ping")
        same(body.message, "Pong", "junk in the mailbox doesn't stop it")

        id = app:post("Ping", nil, { bytes = 99999 })
        same(app:wait_for(id, 30), nil, "a request that didn't arrive whole is not run")

        id = format("%.0f", next_id + 1)
        mock.write_file(app.dir .. "/cancel-" .. id, "\n")
        local before = mock.snapshot(world.timeline)
        body, header = app:ask("AddSubtitles", add_request({ { 0, 1 } }))
        same(app.last_id .. tostring(header.ok), id .. "false", "a request the app gave up on is not carried out")
        same(body.code, "request_cancelled", "with its code")
        same(mock.snapshot(world.timeline), before, "and changes nothing")

        world.project.name = "Canción \195\177\233"
        body = app:ask("GetTimelineInfo")
        same(body.projectName, "Canci\238\131\131\238\130\179n \238\131\131\238\130\177\238\131\169",
            "bytes of any encoding come back as markers")
    end)

    do
        local gone
        local world = scene("Resolve closes under the script", { timeline = {} }, function(app, world)
            same(app:ask("Ping").message, "Pong", "it answers until then")
            gone = { app = app, writes = world.prefs["Global.SubtitulosDaVinciBridge.Owner"] }
            world.disconnect()
        end)
        local ack = json.decode((mock.read_file(gone.app.dir .. "/ack.json")))
        check(ack.id ~= gone.app.last_id, "a script without Resolve takes no request")
        same(world.prefs["Global.SubtitulosDaVinciBridge.Owner"], gone.writes, "and leaves the settings alone")
    end

    do
        local world, saved
        scene("Resolve closes with an export under way", { timeline = { audio = { {}, {} } }, dir = nil }, function(app, w)
            world = w
            w.render.speed = 1
            mock.occupy(w.timeline, "audio", 1, 0, 480)
            local reply = app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
            same(reply.started, true, "export started")
            saved = app.dir
            w.disconnect()
        end)
        check(world ~= nil, "the script left")
        local kept = io.popen('ls "' .. saved .. '"'):read("*a")
        check(kept:find("export", 1, true), "what the next session must restore is kept", kept)
    end

    scene("no project is open", { timeline = {} }, function(app, world)
        app:ask("Ping")
        local project = world.project
        world.project = nil
        local body, header = app:ask("GetTimelineInfo")
        same(header.ok, false, "is an error")
        same(body.code, "no_project", "with its code")
        check(body.message:find("No project is open", 1, true), "in plain words", body.message)
        world.project = project
        same(app:ask("GetTimelineInfo").name, "Timeline 1", "and it goes on afterwards")
    end)

    do
        -- What the installed script carries, for the Resolve versions that can't
        -- load a file.
        local modules = {}
        for path in io.popen('ls "' .. MODULES .. '"'):read("*a"):gmatch("([%w_]+)%.lua") do
            modules[path] = mock.read_file(MODULES .. "/" .. path .. ".lua")
        end
        scene("the installed script brings its modules", { timeline = {}, modules = modules }, function(app)
            same(app:ask("GetVersion").captionTemplateVersion, mock.TEMPLATE_VERSION, "it starts without reading a file")
            same(app:ask("AddSubtitles", add_request({ { 0, 1 } })).ok, true, "and works")
        end)
    end

    scene("long texts", { timeline = { length = 24 * 4000 } }, function(app, world, tl)
        local list = {}
        for n = 1, 1500 do list[n] = { n * 2, n * 2 + 1.9, "línea " .. n .. " " .. string.rep("日本語 ", 12) } end
        local reply = app:ask("AddSubtitles", add_request(list), { step = 32768, timeout = 900 })
        same(reply.placed, 1500, "a transcript far beyond one ReadLine arrives whole")
        same(#tl.tracks.video[2].items, 1500, "and lands on the timeline")
        local last = tl.tracks.video[2].items[1500].comp.tools.Template.__inputs.Text
        same(last, list[1500][3], "with its text intact")
        local ack = json.decode((mock.read_file(app.dir .. "/ack.json")))
        check(world.waits > 0 and ack.seq >= 1, "progress was reported", ack.seq)
    end)

    scene("timeline info", {
        product = "DaVinci Resolve Studio",
        timeline = { fps = 29.97, drop = true, start_frame = 107892, length = 3000,
            audio = { {}, { enabled = false }, {} }, video = { {}, {} }, subtitle = { {} } },
    }, function(app, world, tl)
        tl:SetMarkInOut(10, 99)
        local info = app:ask("GetTimelineInfo")
        same(info.frameRate.num .. "/" .. info.frameRate.den, "30000/1001", "exact frame rate")
        same(info.frameRate.dropFrame, true, "drop frame")
        same(info.startFrame, 107892, "first frame")
        same(info.endFrame, 110892, "end")
        same(info.markIn .. "-" .. info.markOut, "107902-107991", "marks as absolute frames")
        check(math.abs(info.timelineStart - 3599.9964) < 0.0001, "start in seconds", info.timelineStart)
        same(info.inputTracks[2].enabled, false, "which audio tracks are on")
        same(#info.inputTracks, 3, "audio tracks")
        same(#info.outputTracks, 3, "video tracks and the new one")
        same(info.outputTracks[1].value, "0", "new track first")
        same(info.subtitleTracks, 1, "subtitle tracks")
        same(info.resolveVersion, "21.0.4.5", "version")
        same(info.isStudio, true, "edition")
        tl:ClearMarkInOut()
        info = app:ask("GetTimelineInfo")
        same(info.markIn, nil, "no In point")
        world.timeline = nil
        info = app:ask("GetTimelineInfo")
        same(info.code, "no_timeline", "no timeline")
        same(info.timelineId, "", "and no id")
        same(app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out }).code, "no_timeline", "nothing to export")
        same(app:ask("AddSubtitles", add_request({ { 0, 1 } })).code, "no_timeline", "nowhere to add")
    end)

    -- -----------------------------------------------------------------------
    -- Adding captions
    -- -----------------------------------------------------------------------

    for _, case in ipairs({
        { 23.976, false, 86400 }, { 23.976, false, 0 }, { 24, false, 86400 }, { 25, false, 0 }, { 25, false, 90000 },
        { 29.97, true, 107892 }, { 29.97, false, 108000 }, { 30, false, 108000 }, { 50, false, 0 },
        { 59.94, true, 215784 }, { 59.94, false, 0 }, { 60, false, 216000 },
    }) do
        local fps, drop, start = case[1], case[2], case[3]
        scene(format("Text+ at %s%s from frame %d", fps, drop and " DF" or "", start), {
            timeline = { fps = fps, drop = drop, start_frame = start, length = floor(fps * 7300) },
        }, function(app, _, tl)
            local before = mock.snapshot(tl)
            local list = { { 0, 1 }, { 1, 2.5 }, { 2.52, 3.36 }, { 61.123, 65.9 }, { 7199.5, 7201.25 } }
            for _, template in ipairs({ "AutoSubs Caption", "Basic Template" }) do
                local reply = app:ask("AddSubtitles", add_request(list, { templateName = template }))
                same(reply.ok, true, "added")
                same(reply.placed, 5, "all of them")
                same(reply.adjusted, 0, "with their exact length")
                local track = tl.tracks.video[reply.trackIndex]
                for n, cue in ipairs(list) do
                    local num, den = floor(fps + 0.5) * (fps % 1 ~= 0 and 1000 or 1), fps % 1 ~= 0 and 1001 or 1
                    local first = start + floor(cue[1] * num / den + 0.5)
                    local stop = start + floor(cue[2] * num / den + 0.5)
                    same(track.items[n].start .. "+" .. track.items[n].duration, first .. "+" .. (stop - first),
                        template .. " caption " .. n)
                end
                tl:DeleteTrack("video", reply.trackIndex)
            end
            tl.timecode = "00:00:00:00"
            same(mock.snapshot(tl), before, "the rest of the timeline is as it was")
        end)
    end

    scene("a track of its own", { timeline = { video = { {}, { enabled = false }, { lock = true } } } },
        function(app, _, tl)
            mock.occupy(tl, "video", 1, 0, 2000)
            mock.occupy(tl, "video", 3, 0, 48)
            tl:SetMarkInOut(24, 480)
            local before = mock.snapshot(tl)
            local request = add_request({ { 0, 1, "Hola" }, { 2, 3 } }, { trackIndex = "1", conflictMode = "replace" })
            local reply = app:ask("AddSubtitles", request)
            same(reply.trackIndex, 4, "captions go above everything else")
            same(reply.trackName, "SubtitulosDaVinci", "on a named track")
            same(spans(tl.tracks.video[4]), "0+24 48+24", "at their frames")
            local comp = tl.tracks.video[4].items[1].comp
            same(comp.tools.Template.__inputs.Text, "Hola", "with their text")
            same(comp.tools.AutoSubs.__data.AutoSubsTranscriptId, "tx-1", "and tagged for restyling")
            reply = app:ask("AddSubtitles", request)
            same(reply.trackIndex, 5, "a second time adds another track")
            same(reply.trackName, "SubtitulosDaVinci 2", "with another name")
            tl:DeleteTrack("video", 5)
            tl:DeleteTrack("video", 4)
            tl.timecode = "00:00:00:00"
            same(mock.snapshot(tl), before, "the user's tracks and marks are untouched")
        end)

    scene("captions that overlap or fall outside", { timeline = { length = 24 * 10 } }, function(app, _, tl)
        local reply = app:ask("AddSubtitles", add_request({
            { 0, 1 }, { 0.5, 2 }, { 3, 6 }, { 3, 6 }, { 7, 8, "" }, { 9.5, 14 }, { 11, 12 },
        }))
        same(reply.ok, true, "the others are added")
        same(#reply.tracks, 1, "on one track")
        same(spans(tl.tracks.video[2]), "0+12 12+36 72+72 228+12", "no overlap, nothing past the end")
        same(tl.tracks.video[2].items[3].comp.tools.Template.__inputs.Text, "caption 3\ncaption 4", "two at once are shown together")
        same(reply.shortened .. " " .. reply.together .. " " .. reply.placed, "1 1 5", "and all of that is counted")
        same(#reply.skippedCaptions, 2, "left out are listed")
        same(reply.requested, 7, "out of all of them")
        same(tl:GetEndFrame(), 240, "the timeline is no longer than before")
        reply = app:ask("AddSubtitles", add_request({ { 20, 21 } }))
        same(reply.code, "insert_failed", "nothing to add is an error")
        same(#tl.tracks.video, 2, "without leaving a track")
    end)

    scene("another timeline than the one the app shows", { timeline = {} }, function(app, world, tl)
        mock.occupy(tl, "audio", 1, 0, 480)
        local before = mock.snapshot(tl)
        local request = add_request({ { 0, 1 } }, { timelineId = "the one before", srtDir = app.out })
        same(app:ask("AddSubtitles", request).code, "timeline_changed", "gets no titles")
        request.mode = "native"
        same(app:ask("AddSubtitles", request).code, "timeline_changed", "no subtitles")
        local export = { inputTracks = { "1" }, outputDir = app.out, timelineId = "the one before" }
        local reply = app:ask("ExportAudio", export)
        same(reply.code .. " " .. reply.detail, "timeline_changed Timeline 1", "and is not exported")
        same(mock.snapshot(tl), before, "nothing changes")
        same(#world.render.jobs, 0, "nothing is rendered")
        request.mode, request.timelineId = nil, tl.id
        same(app:ask("AddSubtitles", request).ok, true, "the right one does")
    end)

    scene("speakers with their own track", { timeline = {} }, function(app, _, tl)
        local reply = app:ask("AddSubtitles", add_request({
            { 0, 1, speaker = "1" }, { 1, 2, speaker = "2" }, { 2, 3, speaker = "3" }, { 3, 4, speaker = "1" }, { 4, 5 },
        }, nil, { speakers = {
            { name = "Ana", track = "2" }, { name = "Luis", track = "0", color = "#ff0000", style = "Fill" }, { name = "Eva", track = "2" },
        } }))
        same(#reply.tracks, 3, "grouped by the number chosen")
        same(reply.tracks[1].name, "SubtitulosDaVinci - Ana", "named after the speaker")
        same(spans(tl.tracks.video[2]), "0+24 48+24 72+24", "speakers with the same number share")
        same(spans(tl.tracks.video[3]), "24+24", "a new track of their own")
        same(tl.tracks.video[3].items[1].comp.tools.AutoSubs.__inputs.FillColorRed, 1, "with their colour")
        same(spans(tl.tracks.video[4]), "96+24", "no speaker, no name")
    end)

    scene("a dropped clip is tried again", { timeline = {}, world = { drop_append = function(n) return n == 2 end } },
        function(app, _, tl)
            local reply = app:ask("AddSubtitles", add_request({ { 0, 1 }, { 1, 2 }, { 2, 3 } }))
            same(reply.placed, 3, "all captions end up there")
            same(#tl.tracks.video[2].items, 3, "once each")
        end)

    -- Every failure must leave the timeline as it was.
    local function untouched(name, opts, prepare, code)
        opts.timeline = opts.timeline or { video = { {}, {} } }
        scene(name, opts, function(app, world, tl)
            mock.occupy(tl, "video", 2, 0, 480)
            -- Only one of the two, as the user may have them.
            tl:SetMarkInOut(12, nil, "video")
            tl:SetMarkInOut(nil, 240, "audio")
            local before = mock.snapshot(tl)
            prepare(app, world, tl)
            local request = add_request({ { 0, 1 }, { 1, 2 }, { 2, 3 }, { 3, 4 } }, { templateName = opts.template })
            local id = app:post("AddSubtitles", request)
            world.running_id = id
            local reply = app:wait_for(id)
            same(reply.ok, nil, "is not reported as done")
            same(reply.code, code, "code")
            check(type(reply.error) == "string" and reply.error ~= "", "says what happened", reply.error)
            same(reply.placed, 0, "nothing placed")
            same(reply.rolledBack, true, "and rolled back")
            if world.after_reply then world.after_reply() end
            same(mock.snapshot(tl), before, "the timeline is as it was")
            return reply
        end)
    end
    untouched("clips that never appear", { world = { drop_append = function(n) return n % 4 == 3 or n > 4 end } },
        function() end, "insert_mismatch")
    untouched("clips on another frame", { world = { append_shift = 1 } }, function() end, "insert_mismatch")
    untouched("a locked timeline", { timeline = { locked = true, video = { {}, {} } } }, function() end, "locked_timeline")
    untouched("a template without text", {
        template = "Broken",
    }, function(_, world)
        table.insert(world.pool.root.clips, mock.template({ name = "Broken", fps = 60, no_text_tool = true }))
    end, "insert_failed")
    untouched("cancelled half way", {}, function(app, world)
        world.before_append = function()
            mock.write_file(app.dir .. "/cancel-" .. world.running_id, "\n")
        end
    end, "insert_cancelled")
    untouched("another timeline opened half way", {}, function(_, world, tl)
        local other = mock.new_timeline(world, { name = "Other" })
        table.insert(world.timelines, other)
        world.before_append = function() world.timeline = other end
        world.after_reply = function()
            same(world.timeline, other, "the user stays on the timeline they opened")
            world.timeline = tl
        end
    end, "timeline_changed")

    scene("the project is closed half way", {}, function(app, world, tl)
        world.before_append = function(n)
            if n < 2 then return end
            world.before_append = nil
            for name, value in pairs(tl) do if type(value) == "function" then tl[name] = nil end end
        end
        local list = {}
        for n = 1, 150 do list[n] = { n, n + 0.9 } end
        local reply = app:ask("AddSubtitles", add_request(list))
        check(reply.error, "the captions are not all there", reply.code)
        same(reply.rolledBack, false, "and the app is told that some stayed")
        world.timeline = mock.new_timeline(world, {})
    end)

    scene("a clip of the user on our track", {}, function(app, world, tl)
        world.before_append = function()
            world.before_append = nil
            mock.occupy(tl, "video", 2, 1000, 1100, "theirs")
        end
        local reply = app:ask("AddSubtitles", add_request({ { 0, 1 }, { 1, 2 } }))
        same(reply.code, "insert_mismatch", "is noticed")
        same(reply.rolledBack, true, "our captions go")
        same(spans(tl.tracks.video[2]), "1000+100", "theirs stays, and its track with it")
    end)

    -- -----------------------------------------------------------------------
    -- Native subtitles
    -- -----------------------------------------------------------------------

    scene("native subtitles", {
        timeline = { fps = 29.97, drop = true, start_frame = 107892, length = 30 * 100, subtitle = { {} } },
    }, function(app, world, tl)
        mock.occupy(tl, "subtitle", 1, 107892, 108000, "mine")
        local before = mock.snapshot(tl)
        local list = { { 0, 1.5, "Uno" }, { 1.5, 3, "Dos --> tres" }, { 60.02, 63, "Fin" }, { 60.02, 62, "Y" }, { 400, 401 } }
        local reply = app:ask("AddSubtitles", add_request(list, { mode = "native", srtDir = app.out }))
        same(reply.ok, true, "prepared")
        same(reply.awaitingUser, true, "and waiting for the user")
        same(reply.trackIndex, 2, "on a new track")
        same(tl.tracks.subtitle[2].enabled, true, "that is on, as Resolve inserts into the highest one that is")
        same(world.pool.selected.name, reply.clipName, "the clip is selected")
        same(world.pool.current.name, "AutoSubs", "and its bin open")
        same(#reply.skippedCaptions, 1, "captions past the end are listed")
        same(world.pool.appends, 0, "nothing was appended")

        local result = app:ask("CheckNativeSubtitles", { trackIndex = reply.trackIndex, cues = reply.cues })
        same(result.code, "native_waiting", "not inserted yet")
        check(mock.insert_selected_srt(world), "the user inserts them")
        result = app:ask("CheckNativeSubtitles", {})
        same(result.ok, true, "found where they belong")
        same(result.placed .. "/" .. result.requested, "3/3", "all of them")
        same(spans(tl.tracks.subtitle[1]), "107892+108", "the user's subtitles are still there")

        table.remove(tl.tracks.subtitle[2].items, 1)
        tl.tracks.subtitle[2].items[1].start = tl.tracks.subtitle[2].items[1].start + 2
        result = app:ask("CheckNativeSubtitles", { trackIndex = reply.trackIndex, cues = reply.cues })
        same(result.ok, false, "a wrong result is noticed")
        same(result.code, "insert_mismatch", "code")
        same(#result.mismatches, 2, "each difference listed")

        same(app:ask("CancelNativeSubtitles").rolledBack, true, "undone")
        same(mock.snapshot(tl), before, "the timeline is as it was")
        same(#world.pool.current.clips, 0, "and the clip is gone")
        same(app:ask("CheckNativeSubtitles", {}).code, "native_waiting", "nothing waits any more")
    end)

    scene("native subtitles undone before they were checked", { timeline = { subtitle = { {} } } },
        function(app, world, tl)
            local before = mock.snapshot(tl)
            local request = add_request({ { 0, 1, "Uno" }, { 1, 2, "Dos\ntres" } }, { mode = "native", srtDir = app.out })
            app:ask("AddSubtitles", request)
            mock.insert_selected_srt(world)
            same(app:ask("CancelNativeSubtitles").rolledBack, true, "undone")
            same(mock.snapshot(tl), before, "the timeline is as it was")

            app:ask("AddSubtitles", request)
            mock.insert_selected_srt(world)
            -- Landed on another frame, next to one the user wrote.
            for _, item in ipairs(tl.tracks.subtitle[2].items) do item.start = item.start + 1 end
            mock.occupy(tl, "subtitle", 2, 480, 500, "theirs")
            same(app:ask("CheckNativeSubtitles", {}).code, "insert_mismatch", "a shift is noticed")
            app:ask("CancelNativeSubtitles")
            same(spans(tl.tracks.subtitle[2]), "480+20", "only the user's stays")

            app:ask("AddSubtitles", request)
            app:ask("AddSubtitles", request)
            same(#tl.tracks.subtitle, 3, "a file nobody inserted leaves no second track")
        end)

    for _, case in ipairs({ "waiting", "inserted", "with a clip of the user" }) do
        local ticket, before, first_world, first_app
        first_world = scene("native subtitles, script started again: " .. case, { timeline = { subtitle = { {} } } },
            function(app, world, tl)
                first_app, before = app, mock.snapshot(tl)
                ticket = app:ask("AddSubtitles", add_request({ { 0, 1, "Uno" }, { 1, 2, "Dos" } },
                    { mode = "native", srtDir = app.out }))
                same(ticket.timelineId, tl.id, "the app knows which timeline it is")
                if case ~= "waiting" then mock.insert_selected_srt(world) end
                if case == "with a clip of the user" then mock.occupy(tl, "subtitle", 2, 480, 500, "theirs") end
            end)
        local tl = first_world.timeline
        scene("and it goes on", { timeline = {} }, function(app, world)
            move_in(tl, first_world.project, world)
            world.pool.root.folders = first_world.pool.root.folders
            local check_reply = app:ask("CheckNativeSubtitles", ticket)
            same(check_reply.waiting, case == "waiting" or nil, "it sees what is on the track")
            same(app:ask("CancelNativeSubtitles", ticket).rolledBack, true, "and undoes it")
            same(#world.pool.root.folders[1].clips, 0, "with its clip")
            check(sandbox or not mock.read_file(ticket.srtPath), "and its file")
            if case == "with a clip of the user" then
                same(spans(tl.tracks.subtitle[2]), "480+20", "only the user's stays")
            else
                same(mock.snapshot(tl), before, "the timeline is as it was")
            end
            local mine = first_app.out .. "/mine.srt"
            mock.write_file(mine, "1\n")
            ticket.srtPath = mine
            app:ask("CancelNativeSubtitles", ticket)
            check(mock.read_file(mine), "a file that isn't ours is never deleted")
        end)
    end

    scene("native subtitles nobody can tell apart", { timeline = { subtitle = { {}, { name = "SubtitulosDaVinci" } } } }, function(app, _, tl)
        mock.occupy(tl, "subtitle", 2, 100, 200, "theirs")
        local before = mock.snapshot(tl)
        local reply = app:ask("CancelNativeSubtitles", { timelineId = tl.id, trackIndex = 2, trackName = "SubtitulosDaVinci",
            clipName = "x", cues = { { index = 1, start = 0, duration = 24 } } })
        same(reply.rolledBack, false, "are left alone, and the app is told")
        same(mock.snapshot(tl), before, "nothing changes")
    end)

    scene("line ends of Windows", { timeline = {}, world = { crlf = true } }, function(app)
        local reply = app:ask("AddSubtitles", add_request({ { 0, 1, "Uno\ndos" } }, { mode = "native", srtDir = app.out }))
        same(reply.ok, true, "are no reason to refuse the subtitle file")
    end)

    scene("a native import that fails", { timeline = {}, world = { import_media_fails = true } }, function(app, _, tl)
        local before = mock.snapshot(tl)
        local reply = app:ask("AddSubtitles", add_request({ { 0, 1 } }, { mode = "native", srtDir = app.out }))
        same(reply.code, "insert_failed", "is reported")
        same(mock.snapshot(tl), before, "and leaves nothing")
    end)

    -- -----------------------------------------------------------------------
    -- Exporting audio
    -- -----------------------------------------------------------------------

    local function export_timeline(extra)
        local opts = { fps = 23.976, start_frame = 86400, length = 24 * 600, timecode = "01:00:12:05",
            audio = { {}, { enabled = false }, {} } }
        for k, v in pairs(extra or {}) do opts[k] = v end
        return opts
    end
    local function fill(tl)
        mock.occupy(tl, "audio", 1, 86400 + 48, 86400 + 480)
        mock.occupy(tl, "audio", 2, 86400 + 240, 86400 + 960)
        mock.occupy(tl, "audio", 3, 86400, 86400 + 2400)
        tl.marks.video, tl.marks.audio = { ["in"] = 24, out = 100 }, { ["in"] = 24 }
    end
    local function deliver_state(world)
        local r = world.render
        return table.concat({ r.format, r.codec, r.mode, tostring(r.settings.TargetDir), tostring(r.settings.CustomName),
            #r.jobs, #r.presets, world.page }, " ")
    end

    for _, page in ipairs({ "edit", "deliver", "fairlight" }) do
        scene("export from the " .. page .. " page", { page = page, timeline = export_timeline() },
            function(app, world, tl)
                fill(tl)
                local before, deliver = mock.snapshot(tl), deliver_state(world)
                local job
                world.render.speed = 10
                local done, started = app:export({ inputTracks = { "1", "2" }, outputDir = app.out, exportRange = "entire" })
                same(started.started, true, "starts")
                same(started.pid ~= nil, true, "with its id")
                same(done.completed, true, "ends")
                same(done.restored, true, "and says everything is back")
                same(mock.snapshot(tl), before, "tracks, marks and playhead are back")
                same(deliver_state(world), deliver, "Deliver and the page are back")
                local audio = done.audioInfo
                same(audio.markIn .. "-" .. audio.markOut, (86400 + 48) .. "-" .. (86400 + 959), "from the first clip to the last")
                check(math.abs(audio.offset - 48 * 1001 / 24000) < 1e-9, "exact offset", audio.offset)
                check(math.abs(audio.duration - 912 * 1001 / 24000) < 1e-9, "exact length", audio.duration)
                check(mock.read_file(audio.path) ~= nil, "the file is there", audio.path)
                same(world.exported_tracks, "1 2", "only the chosen tracks were on, even one that was off")
                same(world.exported_video, false, "audio only")
                same(app:ask("GetExportProgress").completed, true, "asking again gives the same answer")
            end)
    end

    -- The script sends each byte outside ASCII as a sign of its own, and the app puts them
    -- together again.
    local function received(text)
        return (text:gsub("\238([\128-\131])([\128-\191])", function(a, b)
            return string.char((a:byte() - 128) * 64 + b:byte() - 128)
        end))
    end
    scene("a folder with letters outside ASCII", { timeline = export_timeline() }, function(app, world, tl)
        fill(tl)
        local folder = app.out .. "/Jos\195\169"
        mock.real.execute('mkdir -p "' .. folder .. '"')
        -- As Resolve could say it on a computer whose own code doesn't have them.
        world.said_folder = function(dir) return (dir:gsub("\195\169", "?")) end
        local path = received(app:export({ inputTracks = { "1" }, outputDir = folder }).audioInfo.path)
        same(path:sub(1, #folder + 1), folder .. "/", "is spelled as the app does")
        check(mock.read_file(path) ~= nil, "and the file is there", path)
    end)

    scene("export the In to Out range", { timeline = export_timeline() }, function(app, _, tl)
        fill(tl)
        tl:SetMarkInOut(100, 299)
        local before = mock.snapshot(tl)
        local done = app:export({ inputTracks = { "3" }, outputDir = app.out, exportRange = "inout" })
        same(done.audioInfo.markIn .. "-" .. done.audioInfo.markOut, "86500-86699", "the Out frame is included")
        same(done.audioInfo.wholeTimeline, false, "not the whole timeline")
        same(mock.snapshot(tl), before, "the marks are back")
        tl:SetMarkInOut(9000, 9100)
        same(app:export({ inputTracks = { "1" }, outputDir = app.out, exportRange = "inout" }).code, "no_audio_track",
            "a range without clips is refused")
        same(app:ask("ExportAudio", { inputTracks = { "9" }, outputDir = app.out }).code, "no_audio_track",
            "so is a track that isn't there")
        same(app:ask("ExportAudio", { inputTracks = {}, outputDir = app.out }).code, "no_audio_track", "and no track at all")
    end)

    local function export_fails(name, world_opts, code, prepare, timeline)
        scene(name, { page = "fusion", world = world_opts, timeline = export_timeline(timeline) },
            function(app, world, tl)
                fill(tl)
                if prepare then prepare(app, world, tl) end
                local before, deliver = mock.snapshot(tl), deliver_state(world)
                local result = app:export({ inputTracks = { "1" }, outputDir = app.out, exportRange = "entire" })
                same(result.error, true, "is an error")
                same(result.code, code, "code")
                check(result.message ~= "" and result.detail ~= "", "with an explanation", result.detail)
                same(mock.snapshot(tl), before, "tracks, marks and playhead are back")
                same(deliver_state(world), deliver, "Deliver and the page are back")
            end)
    end
    export_fails("a render that fails", { render_error = "No queda espacio en el disco" }, "render_failed")
    export_fails("a render without a file", { no_output = true }, "render_failed")
    export_fails("a render that never starts", { silent_starts = 9 }, "render_stalled")
    export_fails("a render that stands still", {}, "render_stalled", function(_, world) world.render.speed = 0 end)
    export_fails("a render Resolve refuses", { start_refusals = 9 }, "render_failed")
    export_fails("a job Resolve refuses", { job_refused = true }, "render_failed")
    export_fails("settings Resolve refuses", { settings_refused = true }, "render_failed")
    export_fails("no WAV preset", {}, "render_failed", function(_, world) world.render.presets = { "H.264 Master" } end)
    export_fails("a track that won't turn off", {}, "track_toggle_failed", nil,
        { audio = { {}, { enabled = false }, { stuck = true } } })
    export_fails("Resolve busy with another render", {}, "render_busy", function(_, world)
        world.render.jobs = { { JobId = "x", TargetDir = "/tmp", OutputFilename = "film.mov", pct = 1 } }
        world.render.running, world.render.speed = "x", 0
    end)

    for _, readable in ipairs({ true, false }) do
        scene("export when Deliver has no folder" .. (readable and "" or " to read"), {
            world = { export_preset_fails = not readable }, timeline = export_timeline(),
        }, function(app, world, tl)
            fill(tl)
            world.render.settings.TargetDir = readable and "" or "/Users/me/renders"
            local done = app:export({ inputTracks = { "1" }, outputDir = app.out, defaultRenderDir = "/Users/me/Movies" })
            same(done.completed, true, "works")
            same(world.render.settings.TargetDir, "/Users/me/Movies", "the user's next render won't go to the app's folder")
            same(done.restored, readable, "a folder that couldn't be read is reported")
        end)
    end

    -- A preset of the user with a file name in it, chosen on the Deliver page.
    local function choose_preset(world, more)
        local render = world.render
        table.insert(render.presets, 2, "Entrega de Jos\195\169")
        render.saved["Entrega de Jos\195\169"] = { format = "mp4", codec = "H265", from_resolve = true, folder = "/old",
            settings = { CustomName = "Cliente & hijos v3", VideoQuality = 100 } }
        render.format, render.codec, render.chosen = "mp4", "H265", "Entrega de Jos\195\169"
        render.settings.CustomName, render.settings.VideoQuality = "Cliente & hijos v3", 100
        for k, v in pairs(more or {}) do render.settings[k] = v end
    end
    -- What the user finds on going to Deliver and leaving it again.
    local function next_file(world)
        _G.resolve:OpenPage("deliver")
        _G.resolve:OpenPage("edit")
        return world.render.settings.CustomName
    end
    for _, page in ipairs({ "edit", "deliver" }) do
        scene("export with a preset of the user chosen, from the " .. page .. " page",
            { page = page, timeline = export_timeline() }, function(app, world, tl)
                fill(tl)
                choose_preset(world)
                local before = deliver_state(world)
                local done = app:export({ inputTracks = { "1" }, outputDir = app.out })
                same(done.completed, true, "works")
                same(done.restored, true, "and says everything is back")
                same(deliver_state(world), before, "Deliver and the page are back")
                same(world.render.chosen, "Entrega de Jos\195\169", "the preset is chosen again")
                same(next_file(world), "Cliente & hijos v3", "so the file name stays")
            end)
    end
    scene("export with a preset of the user changed by hand", { timeline = export_timeline() }, function(app, world, tl)
        fill(tl)
        choose_preset(world, { VideoQuality = 80 })
        local done = app:export({ inputTracks = { "1" }, outputDir = app.out })
        same(done.completed, true, "works")
        same(world.render.settings.VideoQuality, 80, "the change is back")
        same(done.restored, false, "but not everything is")
        same(done.notRestored, nil, "it is not the tracks nor the marks")
        same(done.lostFileName, "Cliente & hijos v3", "it is the file name, which the user has to write again")
    end)
    scene("export with a file name written on Deliver", { page = "deliver", timeline = export_timeline() },
        function(app, world, tl)
            fill(tl)
            world.render.settings.CustomName = "%{Timeline Name}_v2"
            local done = app:export({ inputTracks = { "1" }, outputDir = app.out })
            same(done.restored, true, "says everything is back")
            same(world.render.settings.CustomName, "%{Timeline Name}_v2", "and it is, with its variable")
            same(#world.render.jobs, 0, "nothing stays in the queue")
            app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
            app:ask("CancelExport")
            same(world.render.settings.CustomName, "%{Timeline Name}_v2", "also after cancelling")
        end)
    scene("export with the name of the timeline", { page = "deliver", timeline = export_timeline() },
        function(app, world, tl)
            fill(tl)
            tl.name = "Cap\195\173tulo 1/2"
            local done = app:export({ inputTracks = { "1" }, outputDir = app.out })
            same(done.restored, true, "loses nothing")
            same(world.render.settings.CustomName, mock.TIMELINE_NAME, "nor takes the \"Untitled\" of the copy for one")
        end)

    scene("export with a different WAV preset", { world = { other_wav_preset = "Mi WAV" }, timeline = export_timeline() },
        function(app, world, tl)
            fill(tl)
            world.render.presets = { "H.264 Master", "Mi WAV" }
            same(app:export({ inputTracks = { "1" }, outputDir = app.out }).completed, true, "works")
        end)

    scene("export without a backup preset", { world = { no_backup_preset = true }, timeline = export_timeline() },
        function(app, world, tl)
            fill(tl)
            local before = mock.snapshot(tl)
            local done = app:export({ inputTracks = { "1" }, outputDir = app.out })
            same(done.completed, true, "works")
            same(done.restored, false, "and says what may not be back")
            same(world.render.format .. "/" .. world.render.codec, "mov/ProRes422HQ", "the format is")
            same(world.render.settings.ExportVideo, true, "video is on again")
            same(mock.snapshot(tl), before, "the timeline is too")
        end)

    scene("leftovers of an export that crashed", { timeline = export_timeline() }, function(app, world, tl)
        fill(tl)
        table.insert(world.render.presets, "SubtitulosDaVinci-Backup-20260101-1")
        world.render.jobs = { { JobId = "old", TargetDir = "/tmp", OutputFilename = "subtitulos-davinci-exported-audio-1.wav", pct = 0 } }
        world.render.running, world.render.speed = "old", 0
        local started = app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
        same(started.started, true, "don't block the next one")
        same(#world.render.jobs, 1, "the old job is gone")
        world.render.speed = 100
        while app:ask("GetExportProgress").active do coroutine.yield() end
        same(#world.render.presets, 2, "the old preset is gone")
    end)

    scene("cancel an export", { page = "color", timeline = export_timeline() }, function(app, world, tl)
        fill(tl)
        world.render.speed = 1
        local before, deliver = mock.snapshot(tl), deliver_state(world)
        app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
        same(app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out }).code, "render_busy", "one at a time")
        same(app:ask("AddSubtitles", add_request({ { 0, 1 } })).code, "render_busy", "and nothing else meanwhile")
        local info = app:ask("GetTimelineInfo")
        same(info.inputTracks[3].enabled, true, "the app still sees the user's tracks")
        same(info.markIn, 86400 + 24, "and marks")
        local result = app:ask("CancelExport")
        same(result.success, true, "cancelled")
        same(result.code, "render_cancelled", "code")
        check(type(result.path) == "string", "with the partial file to delete", result.path)
        same(mock.snapshot(tl), before, "tracks, marks and playhead are back")
        same(deliver_state(world), deliver, "Deliver and the page are back")
        same(app:ask("CancelExport").success, false, "there is nothing left to cancel")
        same(app:ask("GetExportProgress").cancelled, true, "and it stays cancelled")
    end)

    do
        local before
        local world = scene("the app leaves in the middle of an export", { timeline = export_timeline() },
            function(app, world, tl)
                fill(tl)
                before = mock.snapshot(tl)
                world.render.speed = 1
                app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
                check(mock.snapshot(tl) ~= before, "the export changed the timeline")
            end)
        same(mock.snapshot(world.timeline), before, "the timeline is given back")
        same(#world.render.jobs, 0, "and the queue is empty")
    end

    do
        -- Resolve or the script died: only the state file is left.
        local mailbox_dir, before
        local world = scene("the script dies in the middle of an export", { timeline = export_timeline() },
            function(app, world, tl)
                fill(tl)
                before = mock.snapshot(tl)
                world.render.speed = 1
                mailbox_dir = app.dir
                app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
                world.state_file = mock.read_file(app.dir .. "/export-state.json")
                world.changed = { tl.tracks.audio[2].enabled, tl.tracks.audio[3].enabled }
            end)
        local tl = world.timeline
        mock.write_file(mailbox_dir .. "/export-state.json", world.state_file)
        tl.tracks.audio[3].enabled = false
        tl:SetMarkInOut(48, 479)
        scene("and starts again", { mailbox = mailbox_dir, timeline = {}, world = {} }, function(app, next_world)
            move_in(tl, world.project, next_world)
            app:ask("GetTimelineInfo")
            same(mock.snapshot(tl), before, "the tracks and marks come back")
            local left = mock.read_file(app.dir .. "/export-state.json")
            check(left == nil or left == "{}\n", "only once", left)
        end)
    end

    do
        -- An export dies in one project, and then the user exports in another one.
        local first, before, mailbox_dir, kept
        first = scene("an export dies in one project", { timeline = export_timeline() }, function(app, world, tl)
            fill(tl)
            before, mailbox_dir = mock.snapshot(tl), app.dir
            world.render.speed = 1
            app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
            kept = mock.read_file(app.dir .. "/export-state.json")
        end)
        local tl = first.timeline
        mock.write_file(mailbox_dir .. "/export-state.json", kept)
        tl.tracks.audio[3].enabled = false
        tl:SetMarkInOut(48, 479)
        scene("then one in another project", { mailbox = mailbox_dir, timeline = export_timeline() }, function(app, world, other)
            fill(other)
            local mine = mock.snapshot(other)
            same(app:export({ inputTracks = { "1" }, outputDir = app.out }).completed, true, "works")
            same(mock.snapshot(other), mine, "and gives its timeline back")
            move_in(tl, first.project, world)
            app:ask("GetTimelineInfo")
            same(mock.snapshot(tl), before, "the first one comes back when its project is opened")
            local left = mock.read_file(app.dir .. "/export-state.json")
            check(left == nil or left == "{}\n", "and nothing is left to do", left)
        end)
    end

    scene("the script is started again during an export", { timeline = export_timeline() }, function(app)
        local progress = app:ask("GetExportProgress")
        same(progress.error, true, "an export it knows nothing about has failed")
        same(progress.code, "export_interrupted", "with its code")
    end)

    scene("the app stops waiting for an export", { timeline = export_timeline() }, function(app, world, tl)
        fill(tl)
        local before = mock.snapshot(tl)
        world.render.speed = 1
        world.start_refusals = 1
        local id = app:post("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
        while (world.start_refusals or 0) > 0 do coroutine.yield() end
        mock.write_file(app.dir .. "/cancel-" .. id, "\n")
        local answer = app:wait_for(id)
        same(answer.code, "render_cancelled", "while it begins")
        check(type(answer.path) == "string", "with the partial file to delete", answer.path)
        same(mock.snapshot(tl), before, "the timeline is given back")
        same(#world.render.jobs, 0, "and nothing renders")
    end)

    -- -----------------------------------------------------------------------
    -- Templates, previews, restyling
    -- -----------------------------------------------------------------------

    scene("templates", { timeline = {} }, function(app, world)
        local root_bin = world.pool.root
        local own = world.pool:AddSubFolder(root_bin, "AutoSubs")
        local old = mock.template({ name = "AutoSubs Caption 2025-01-01", fps = 24, animated = true })
        local mine = mock.template({ name = "Basic Template", fps = 24 })
        own.clips = { old, mine, mock.template({ name = "My title", fps = 25 }), mock.template({ name = "My title", fps = 25 }) }
        local names = {}
        for _, t in ipairs(app:ask("GetTemplates", { force = true })) do names[#names + 1] = t.value end
        same(table.concat(names, ", "), "AutoSubs Caption, Basic Template, My title", "listed once each")
        same(#root_bin.folders, 1, "the imported bin was merged")
        local clips = {}
        for _, clip in ipairs(own.clips) do clips[#clips + 1] = clip.name .. "@" .. clip.fps end
        table.sort(clips)
        same(table.concat(clips, ", "), "AutoSubs Caption 2025-01-01@24, AutoSubs Caption " .. mock.TEMPLATE_VERSION
            .. "@60, Basic Template@24, My title@25, My title@25", "nothing of the user goes, nor an old one they may have changed")
        same(#world.pool.imports, 1, "imported once")
        local reply = app:ask("AddSubtitles", add_request({ { 0, 1 }, { 1, 2 } }, { templateName = "Not there" }))
        same(reply.templateName, "AutoSubs Caption " .. mock.TEMPLATE_VERSION, "a missing template falls back, and says so")
    end)

    scene("an old template at 60 fps", { timeline = { fps = 60 }, world = { bundle_fps = 24 } }, function(app, _, tl)
        local reply = app:ask("AddSubtitles", add_request({ { 0, 1.0167 }, { 1.0167, 2 } }))
        same(reply.ok, true, "works")
        same(reply.adjusted, 2, "and says lengths were rounded down")
        same(spans(tl.tracks.video[2]), "0+60 61+57", "without overlaps")
    end)

    for _, page in ipairs({ "edit", "cut", "color", "fusion", "media", "fairlight", "deliver" }) do
        scene("preview from the " .. page .. " page", {
            page = page, timeline = { video = { {}, { enabled = false } }, subtitle = { {} }, timecode = "00:00:03:00" },
        }, function(app, world, tl)
            mock.occupy(tl, "video", 1, 0, 480)
            tl.marks.video = { ["in"] = 24, out = 100 }
            local before = mock.snapshot(tl)
            local result = app:ask("GeneratePreview", { templateName = "Basic Template", exportDir = app.out,
                presetSettings = {}, language = "ja" })
            check(result.path and mock.read_file(result.path), "an image is made", result.detail)
            check(world.still.tracks:find("video1:Video 1:false", 1, true), "without the footage")
            check(world.still.tracks:find("subtitle1:Subtítulo 1:false", 1, true), "or other subtitles")
            same(mock.snapshot(tl), before, "the timeline is as it was")
            same(world.page, page, "and so is the page")
        end)
    end

    scene("preview with a track that is slow to come back", {
        timeline = { video = { { deaf = 2 } }, subtitle = { {} } },
    }, function(app, _, tl)
        local before = mock.snapshot(tl)
        local result = app:ask("GeneratePreview", { templateName = "Basic Template", exportDir = app.out, presetSettings = {} })
        check(result.path, "is made", result.detail)
        same(mock.snapshot(tl), before, "and the track is on again")
        tl.tracks.video[1].deaf = 9
        result = app:ask("GeneratePreview", { templateName = "Basic Template", exportDir = app.out, presetSettings = {} })
        same(result.code, "tracks_left_off", "one that stays off is reported")
        check(result.detail:find("video 1", 1, true), "by its number", result.detail)
    end)

    for name, clip in pairs({ ["a video"] = { picture = true }, ["a subtitle file"] = {} }) do
        scene("preview with " .. name .. " of the media pool in the viewer", { timeline = { video = { {} } } }, function(app, world)
            world.viewer = clip
            local result = app:ask("GeneratePreview", { templateName = "Basic Template", exportDir = app.out, presetSettings = {} })
            same(result.path and mock.read_file(result.path), "png", "shows the caption, not that clip")
            same(world.page, "edit", "and goes back to the page")
        end)
    end

    scene("preset editing", { timeline = { video = { {} }, timecode = "00:00:03:00" } }, function(app, world, tl)
        tl:SetMarkInOut(24, 100)
        local before = mock.snapshot(tl)
        same(app:ask("OpenPresetEdit", { initialSettings = { Font = "Arial" } }).ok, true, "opens")
        same(#tl.tracks.video, 2, "on a temporary track")
        local saved = app:ask("SavePresetEdit", { exportDir = app.out })
        same(saved.settings.Font, "Arial", "reads the settings back")
        check(saved.previewPath, "with a thumbnail", saved.previewError)
        same(mock.snapshot(tl), before, "the timeline is as it was")
        app:ask("OpenPresetEdit", {})
        same(app:ask("CancelPresetEdit").ok, true, "cancels")
        same(mock.snapshot(tl), before, "also without saving")
        app:ask("OpenPresetEdit", {})
        local other = mock.new_timeline(world, { name = "Other" })
        table.insert(world.timelines, other)
        world.timeline = other
        app:ask("CancelPresetEdit")
        same(mock.snapshot(tl), before, "also after opening another timeline")
        same(world.timeline, other, "which stays open")
    end)

    scene("a style left open", { page = "color", timeline = { video = { {} }, timecode = "00:00:03:00",
        audio = { {}, {} } } }, function(app, world, tl)
        local before = mock.snapshot(tl)
        same(app:ask("CancelPresetEdit").ok, true, "nothing to cancel is fine")
        same(world.page, "color", "and stays on the page")
        same(app:ask("GetTimelineInfo").isEditingStyle, false, "the app is told that none is open")
        app:ask("OpenPresetEdit", { initialSettings = { Font = "Arial" } })
        same(app:ask("GetTimelineInfo").isEditingStyle, true, "or that one is")
        same(app:ask("OpenPresetEdit", { initialSettings = { Font = "Comic Test" } }).ok, true, "another one takes its place")
        same(#tl.tracks.video, 2, "without leaving the first")
        same(app:ask("SavePresetEdit", {}).settings.Font, "Comic Test", "and is the one saved")
        same(mock.snapshot(tl), before, "the timeline is as it was")
        same(app:ask("SavePresetEdit", {}).code, "style_not_open", "then there is none")

        mock.occupy(tl, "audio", 1, 0, 480)
        before = mock.snapshot(tl)
        app:ask("OpenPresetEdit", {})
        world.render.speed = 1
        app:ask("ExportAudio", { inputTracks = { "1" }, outputDir = app.out })
        same(app:ask("CancelPresetEdit").code, "render_busy", "an export goes first")
        app:ask("CancelExport")
        same(app:ask("CancelPresetEdit").ok, true, "and then it is closed")
        same(mock.snapshot(tl), before, "the timeline is as it was")
        world.page = "fusion"
        app:ask("OpenPresetEdit", {})
        world.page = "fusion"
        app:ask("CancelPresetEdit")
        same(world.page, "edit", "Fusion would show a clip that is gone")
    end)

    for _, ending in ipairs({ "SavePresetEdit", "CancelPresetEdit" }) do
        local before
        local first = scene("the script ends with a style open", { timeline = { video = { {} }, timecode = "00:00:03:00" } },
            function(app, _, tl)
                before = mock.snapshot(tl)
                app:ask("OpenPresetEdit", { initialSettings = { Font = "Comic Test" } })
            end)
        local tl = first.timeline
        check(mock.snapshot(tl) ~= before, "its clip stays")
        scene("and starts again: " .. ending, { timeline = {} }, function(app, world)
            move_in(tl, first.project, world)
            same(app:ask("GetTimelineInfo").isEditingStyle, true, "the style is still open")
            local reply = app:ask(ending, {})
            if ending == "SavePresetEdit" then same(reply.settings.Font, "Comic Test", "and can be saved") end
            same(mock.snapshot(tl), before, "the timeline is as it was, with its playhead")
        end)
    end

    scene("words appear when they are said", { timeline = { start_frame = 86400 } }, function(app, world, tl)
        local function add(preset)
            local request = add_request({ { 1, 3, "uno dos tres" }, { 3.02, 5, "cuatro" } }, { presetSettings = preset })
            local segments = request.subtitleData.segments
            segments[1].words = { { word = "uno", start = 1, ["end"] = 1.3 }, { word = " dos", start = 1.5, ["end"] = 1.8 },
                { word = " tres", start = 2.021, ["end"] = 2.5 } }
            segments[2].words = { { word = "cuatro", start = 3.02, ["end"] = 3.5 } }
            return app:ask("AddSubtitles", request)
        end
        local function moments(track, n)
            local comp = tl.tracks.video[track].items[n].comp
            return table.concat(comp.tools["Follower1Retrasarporposicióndelcarácter"].moments, " "), comp.tools.AutoSubs, comp
        end
        local result = add({ Font = "Arial Rounded MT Bold", AnimationLength = 0.2, HighlightColorRed = 0.5 })
        same(result.untimed, 0, "every word gets its moment")
        same((moments(2, 1)), "0=0 3=12 7=25", "in frames of the clip, whatever the curve is called")
        same((moments(2, 2)), "0=0", "also when the caption starts between two frames")
        local _, tool, comp = moments(2, 1)
        same(tool.__highlight, "uno dos tres", "and the highlight follows the text")
        same(tool.__written, 1, "only the values that change are written")
        same(comp.locks, 0, "the composition is unlocked again")

        world.no_callbacks = true
        result = add()
        same(result.untimed, 0, "the script does it when Resolve doesn't")
        same((moments(3, 1)), "0=0 3=12 7=25", "with the same result")

        -- A caption from a version that didn't know the name of the curve.
        local old = tl.tracks.video[3].items[1].comp
        for _, word in ipairs(old.tools.AutoSubs.__data.WordTiming) do word.revealFrame = nil end
        old.tools["Follower1Retrasarporposicióndelcarácter"].moments = { "0=0", "8=10", "16=20" }
        old.tools.AutoSubs.__data.DelaySpline = "Follower1DelaybyCharacterPosition"
        app:ask("BatchApplyStyle", { subtitleData = transcript({ { 1, 3, "uno dos tres" }, { 3.02, 5, "cuatro" } }),
            presetSettings = { HighlightColorRed = 0.7 } })
        same((moments(3, 1)), "0=0 3=12 7=25", "restyling repairs old captions")
        same(old.locks, 0, "and unlocks them")

        local source = mock.UPDATE_TEXT
        mock.UPDATE_TEXT = ""
        result = add()
        same(result.ok, true, "a macro that can't time words still gives captions")
        same(result.untimed, 2, "and the app is told")
        mock.UPDATE_TEXT = source
    end)

    scene("a style with another animation", { timeline = {} }, function(app, _, tl)
        local still = { TextSize = 0.07, AnimationLevel = 0, PopInEnabled = 0 }
        local popping = { TextSize = 0.07, AnimationLevel = 1, PopInEnabled = 1 }
        local list = { { 1, 2, ("a"):rep(42) }, { 2, 3, "corto" } }
        app:ask("AddSubtitles", add_request(list, { presetSettings = still }))
        local function driven(n)
            local names = {}
            for name in pairs(tl.tracks.video[2].items[n].comp.tools.Follower1.driven) do names[#names + 1] = name end
            table.sort(names)
            return table.concat(names, " ")
        end
        same(driven(1), "", "nothing moves in a still style")
        for _, item in ipairs(tl.tracks.video[2].items) do item.comp.interruptions = 4 end
        local result = app:ask("BatchApplyStyle", { subtitleData = transcript(list), presetSettings = popping })
        same(result.updated .. " " .. result.failed, "2 0", "Resolve got in the way and it was done again")
        for n = 1, 2 do same(driven(n), "WordSizeX WordSizeY", "caption " .. n .. " pops in whole") end
        check(result.textFit and result.textFit.to < 0.07, "and fits the frame", result.textFit and result.textFit.to)

        for _, item in ipairs(tl.tracks.video[2].items) do item.comp.interruptions = 1000 end
        result = app:ask("BatchApplyStyle", { subtitleData = transcript(list), presetSettings = still })
        same(result.failed, 0, "back to the still one")
        same(driven(2), "", "which moves nothing again")
        result = app:ask("BatchApplyStyle", { subtitleData = transcript(list), presetSettings = popping })
        check(result.failed == 2 or result.error, "a script that never works is reported", result.failed)
    end)

    scene("captions inside the frame", { timeline = {} }, function(app, world, tl)
        local long = ("a"):rep(42)
        local function sizes(index)
            local out = {}
            for n, item in ipairs(tl.tracks.video[index].items) do out[n] = item.comp.tools.Template.__inputs.Size end
            return out
        end
        local function width(text, size) return #text * size * mock.CHARACTER_WIDTH end
        local style = { TextSize = 0.07 }
        local list = { { 1, 2, "corto" }, { 2, 3, long .. "\nab" }, { 3, 4, ("b"):rep(38) }, { 4, 5, "otro" } }
        local result = app:ask("AddSubtitles", add_request(list, { presetSettings = style }))
        local got = sizes(2)
        check(result.textFit and result.textFit.from == 0.07 and result.textFit.to < 0.07, "a long line makes the text smaller")
        same(result.textFit.own, 0, "for all captions alike")
        for n = 1, 4 do same(got[n], result.textFit.to, "caption " .. n .. " has the common size") end
        check(width(long, got[2]) <= 0.901 and width(long, got[2]) > 0.88, "which fills the frame up to its margins", width(long, got[2]))
        for _, item in ipairs(tl.tracks.video[2].items) do
            same(item.comp.tools.AutoSubs.__highlight, item.comp.tools.Template.__inputs.Text, "the words are highlighted in their own text")
        end

        local restyled = app:ask("BatchApplyStyle", { subtitleData = transcript(list), presetSettings = style })
        same(sizes(2)[1], result.textFit.to, "restyling comes to the same size")
        same(restyled.textFit and restyled.textFit.to, result.textFit.to, "and says so")

        world.drawings = 0
        result = app:ask("AddSubtitles", add_request({ { 1, 2, "corto" }, { 2, 3, ("a"):rep(20) } }, { presetSettings = style }))
        same(result.textFit, nil, "short lines keep the size of the style")
        same(sizes(3)[1], 0.07, "exactly")
        same(world.drawings, 0, "and nothing needs measuring")

        list = {}
        for n = 1, 30 do list[n] = { n, n + 0.9, ("c"):rep(n % 3 + 30) } end
        list[31] = { 31, 32, ("d"):rep(100) }
        result = app:ask("AddSubtitles", add_request(list, { presetSettings = style }))
        got = sizes(4)
        same(result.textFit.own, 1, "a caption far longer than the others")
        same(got[1], 0.07, "doesn't shrink them")
        check(width(("d"):rep(100), got[31]) <= 0.91, "and fits by itself", got[31])

        result = app:ask("AddSubtitles", add_request({ { 1, 2, long } }, { templateName = "Basic Template" }))
        check(result.textFit and sizes(5)[1] == result.textFit.to, "a title of the user is sized too")
        result = app:ask("AddSubtitles", add_request({ { 1, 2, "Привет" }, { 2, 3, "Как дела" }, { 3, 4, ("ж"):rep(50) } },
            { templateName = "Basic Template" }))
        same(result.fontSwap and result.fontSwap.captions, 3, "each caption counts once in the change of font")
        world.no_pictures = true
        result = app:ask("AddSubtitles", add_request({ { 1, 2, long } }, { presetSettings = style }))
        check(result.ok and result.textFit and width(long, result.textFit.to) < 0.95, "also when Resolve doesn't draw it",
            result.textFit and result.textFit.to)
        world.no_pictures = nil
    end)

    scene("captions away from the edges", { timeline = {} }, function(app, world, tl)
        local function place(index, n)
            local inputs = tl.tracks.video[index].items[n].comp.tools.Template.__inputs
            local window = mock.draw(world, tl.tracks.video[index].items[n].comp.tools.Template).DataWindow
            return inputs.Center[2], window[2] / 1080, window[4] / 1080
        end
        local function add(list, y, name)
            local result = app:ask("AddSubtitles", add_request(list, name and { templateName = name }
                or { presetSettings = { TextSize = 0.07, TextPosition = { 0.5, y, 0 } } }))
            same(result.ok, true, "inserted")
            return result
        end
        local one, two = { { 1, 2, "uno" }, { 2, 3, "dos" } }, { { 1, 2, "uno" }, { 2, 3, "dos\ntres" }, { 3, 4, "cuatro" } }
        local result = add(one, 0.12)
        same(world.drawings, nil, "single lines need no measuring")
        same(place(2, 1), 0.12, "and stay where the style puts them")

        result = add(two, 0.12)
        local y, bottom = place(3, 2)
        check(math.abs(bottom - 0.05) < 0.004, "two lines keep the margin", bottom)
        same(place(3, 1), y, "and the others go with them")
        same(place(3, 3), y, "also after it")
        same(result.textFit, nil, "which is not a change of size")
        local restyled = app:ask("BatchApplyStyle", { subtitleData = transcript(two),
            presetSettings = { TextSize = 0.07, TextPosition = { 0.5, 0.12, 0 } } })
        same(place(3, 2), y, "restyling comes to the same place")
        same(restyled.textFit, nil, "and the same size")

        add({ { 1, 2, "uno\ndos\ntres" } }, 0.12)
        y, bottom = place(4, 1)
        check(math.abs(bottom - 0.05) < 0.004, "three lines too", bottom)

        add(two, 0.3)
        same(place(5, 2), 0.3, "a style with room enough stays")

        add(two, 0.06)
        local _, single = place(6, 1)
        y, bottom = place(6, 2)
        check(y > 0.06 and math.abs(bottom - 0.01) < 0.006, "a style that is lower on purpose stays as low", bottom)
        check(single > bottom, "for its tallest caption", single)

        add(two, 0.9)
        local _, _, top = place(7, 2)
        check(math.abs(top - 0.95) < 0.004, "captions at the top go down", top)

        result = add({ { 1, 2, ("a"):rep(42) .. "\nb" } }, 0.12)
        _, bottom = place(8, 1)
        check(result.textFit and math.abs(bottom - 0.05) < 0.004, "with the size that they get", bottom)

        add(two, nil, "Basic Template")
        y, bottom = place(9, 2)
        check(math.abs(bottom - 0.05) < 0.004, "a title of the user too", bottom)
        same(place(9, 1), y, "all of them")

        world.no_pictures = true
        add(two, 0.12)
        world.no_pictures = nil
        same(place(10, 2), 0.12, "stay where they are when Resolve doesn't draw them")
    end)

    scene("captions in a vertical video", { timeline = {}, world = { frame = { 1080, 1920 } } }, function(app, world, tl)
        local function place(index, n)
            local template = tl.tracks.video[index].items[n].comp.tools.Template
            local window = mock.draw(world, template).DataWindow
            return template.__inputs.Center[2], window[2] / 1920, window[3] / 1080
        end
        local usual = { TextSize = 0.07, TextPosition = { 0.5, 0.12, 0 } }
        local two = { { 1, 2, "uno" }, { 2, 3, "dos\ntres" } }
        app:ask("AddSubtitles", add_request(two, { presetSettings = usual }))
        local y, bottom = place(2, 2)
        check(bottom > 0.35, "stay over what TikTok, Reels and Shorts cover", bottom)
        same(place(2, 1), y, "all of them in the same place")
        same(usual.TextPosition[2], 0.12, "without changing the style")
        app:ask("BatchApplyStyle", { subtitleData = transcript(two), presetSettings = usual })
        same(place(2, 2), y, "restyling comes to the same place")

        app:ask("AddSubtitles", add_request(two, { presetSettings = { TextSize = 0.07, TextPosition = { 0.5, 0.2, 0 } } }))
        same(place(3, 1), 0.2, "a style with a place of its own keeps it")
        app:ask("AddSubtitles", add_request(two, { templateName = "Basic Template" }))
        same(place(4, 1), 0.12, "and so does a title of the user")

        local long = { { 1, 2, ("a"):rep(40) } }
        local result = app:ask("AddSubtitles", add_request(long, { presetSettings = usual }))
        local _, _, right = place(5, 1)
        check(result.textFit and math.abs(right - 0.89) < 0.005, "a long line ends before the buttons", right)
        world.no_pictures = true
        result = app:ask("AddSubtitles", add_request(long, { presetSettings = usual }))
        world.no_pictures = nil
        _, _, right = place(6, 1)
        check(result.textFit and right < 0.92, "also when Resolve doesn't draw it", right)

        app:ask("OpenPresetEdit", { initialSettings = usual })
        local edited = tl.tracks.video[7].items[1].comp.tools.Template
        same(edited.__inputs.Center[2], y, "a style is edited where its captions go")
        same(app:ask("SavePresetEdit", {}).settings.TextPosition[2], 0.12, "and saved for videos of any shape")
        app:ask("OpenPresetEdit", { initialSettings = usual })
        tl.tracks.video[7].items[1].comp.tools.Template:SetInput("Center", { 0.5, 0.6, 0 })
        same(app:ask("SavePresetEdit", {}).settings.TextPosition[2], 0.6, "unless the user moved it")
    end)

    scene("a title that wraps its text", { timeline = {} }, function(app, world, tl)
        world.pool:AddSubFolder(world.pool.root, "Titles").clips = { mock.template({ name = "Boxed", fps = 24, wraps = true }) }
        local result = app:ask("AddSubtitles", add_request({ { 1, 2, ("a"):rep(90) } }, { templateName = "Boxed" }))
        same(result.ok and result.textFit, nil, "keeps its size")
        same(tl.tracks.video[2].items[1].comp.tools.Template.__inputs.Size, 0.075, "exactly")
    end)

    scene("restyle", { timeline = {} }, function(app, _, tl)
        local doc = { language = "es" }
        local list = {}
        for n = 1, 12 do list[n] = { n, n + 0.9, "frase " .. n } end
        list[13] = { 13, 14, "Привет" }
        app:ask("AddSubtitles", add_request(list, { presetSettings = { Size = 0.05 } }, doc))
        local items = tl.tracks.video[2].items
        same(items[13].comp.tools.AutoSubs.__inputs.Font, "Arial", "the Russian caption got a font that has it")
        same(items[1].comp.tools.AutoSubs.__inputs.Font, "Arial Rounded MT Bold", "the others didn't")
        local result = app:ask("BatchApplyStyle", { subtitleData = transcript(list, doc), presetSettings = { Size = 0.09 } })
        same(result.matched .. "/" .. result.updated, "13/13", "found by their tags")
        local ack = json.decode((mock.read_file(app.dir .. "/ack.json")))
        same(ack.id, app.last_id, "the app hears that it goes on")
        local get = items[1].comp.tools.AutoSubs.GetData
        local function slow_down(data)
            for _, item in ipairs(items) do item.comp.tools.AutoSubs.GetData = data end
        end
        slow_down(function(...) bmd.wait(1) return get(...) end)
        local id = app:post("BatchApplyStyle", { subtitleData = transcript(list, doc), presetSettings = { Size = 0.02 } })
        for _ = 1, 400 do
            ack = json.decode((mock.read_file(app.dir .. "/ack.json")))
            if ack.id == id and ack.stage == "style" then break end
            coroutine.yield()
        end
        same(ack.stage .. " of " .. tostring(ack.total), "style of 13", "and how far it is")
        mock.write_file(app.dir .. "/cancel-" .. id, "\n")
        same(app:wait_for(id).code, "restyle_cancelled", "it ends when nobody waits for it")
        local changed = 0
        for _, item in ipairs(items) do
            if item.comp.tools.AutoSubs.__inputs.Size == 0.02 then changed = changed + 1 end
        end
        check(changed < 10, "without going through all of them", changed)
        slow_down(get)
        app:ask("BatchApplyStyle", { subtitleData = transcript(list, doc), presetSettings = { Size = 0.09 } })
        same(items[1].comp.tools.AutoSubs.__inputs.Size, 0.09, "restyled")
        same(result.fontSwap and result.fontSwap.captions, 1, "the font rule still holds")
    end)
end

scenarios(false)
scenarios(true)

-- W1: Moving a word marker before the preceding word's stored end survives
-- marker application and timing normalization, with and without lead-in.
do
    local macro_file = assert(io.open("../Resolve-Integration/autosubs-macro.setting", "r"))
    local macro_source = macro_file:read("*a")
    macro_file:close()

    local function macro_script(name)
        local key = name .. " = [["
        local start = assert(macro_source:find(key, 1, true), name) + #key
        local finish = assert(macro_source:find("]],", start, true), name)
        return macro_source:sub(start, finish - 1)
    end

    local apply_word_markers = assert(loadstring(macro_script("ApplyWordMarkers")))()
    local scale_word_timing = macro_script("ScaleWordTiming")

    local function check_marker_move(animation_mode, stored_end, expected_start, label)
        local markers = {
            [110] = { customData = "AutoSubs", note = tostring(stored_end) },
            [126] = { customData = "AutoSubs" },
        }
        local item = {}
        function item:GetMarkers() return markers end
        function item:DeleteMarkerByCustomData(custom_data)
            for frame, marker in pairs(markers) do
                if marker.customData == custom_data then
                    markers[frame] = nil
                    return true
                end
            end
            return false
        end

        local comp = { __timelineItem = item }
        function comp:GetAttrs(name)
            if name == "COMPN_RenderStart" then return 100 end
            if name == "COMPN_RenderEnd" then return 500 end
        end
        function comp:GetPrefs(name)
            if name == "Comp.FrameFormat.Rate" then return "24" end
        end

        local tool = {
            _inputs = { Text = "one two", AnimationLength = 1, AnimationMode = animation_mode },
            _data = {
                GetTimelineItem = "return function(comp) return comp.__timelineItem end",
                GetDelaySpline = "return function() return {} end",
                ScaleWordTiming = scale_word_timing,
                ApplyWordTiming = "return function(comp, tool, timing) tool._wordTiming = timing end",
            },
        }
        function tool:GetInput(name) return self._inputs[name] end
        function tool:GetData(name) return self._data[name] end

        apply_word_markers(comp, tool)
        check(tool._wordTiming and tool._wordTiming[2].startFrame == expected_start,
            label .. " keeps the moved start",
            tostring(tool._wordTiming and tool._wordTiming[2].startFrame))
        check(tool._wordTiming and tool._wordTiming[1].endFrame == expected_start,
            label .. " caps the preceding end",
            tostring(tool._wordTiming and tool._wordTiming[1].endFrame))
    end

    check_marker_move(1, 38, 26, "marker move without lead-in")
    check_marker_move(2, 50, 38, "marker move with lead-in")
end

os.execute('rm -rf "' .. root .. '"')
print(format("\n%d passed, %d failed", PASS, FAIL))
os.exit(FAIL == 0 and 0 or 1)
