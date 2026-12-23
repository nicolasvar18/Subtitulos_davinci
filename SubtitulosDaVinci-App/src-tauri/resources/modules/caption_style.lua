--[[
    Caption styling: everything that differs between the two kinds of caption.

    AutoSubs ships a Fusion macro that animates each word, and also supports any
    Text+ or Fusion title already in the user's media pool. Placing subtitles,
    restyling clips already on the timeline and rendering a preview thumbnail
    all have to handle both, and all three used to carry their own copy of the
    branch. They had already drifted: a missing SetInputValues helper was a hard
    error in one, a per-clip failure in another and a bare print in the third.

    This module owns that branch, so those three become one call each and share
    one error policy.
]]

local caption_style = {}

--- Name of the macro's root tool inside a caption comp.
local AUTOSUBS_TOOL = "AutoSubs"

--- What the bundled caption template is called in the media pool and in the UI.
--- The clip itself is versioned ("AutoSubs Caption 2026-01-01") so an upgrade
--- can sit alongside the old one, but everything outside this module deals in
--- the plain display name.
caption_style.DISPLAY_NAME = "AutoSubs Caption"
caption_style.BIN_NAME = "AutoSubs"

--- The versioned clip name for the template this build ships.
function caption_style.versioned_name(templateVersion)
    return caption_style.DISPLAY_NAME .. " " .. templateVersion
end

--- Whether a media pool clip name refers to the bundled caption template, in
--- any of its versions.
function caption_style.is_autosubs_template(templateName)
    if type(templateName) ~= "string" then return false end
    local display = caption_style.DISPLAY_NAME
    return templateName == display
        or templateName:sub(1, #display + 1) == display .. " "
end

--- TextPlus style slots, indexed as the tool names its inputs (Red1, Enabled2...).
local STYLE_INDEX = {
    Fill = 1,
    Outline = 2,
    Shadow = 3,
    Background = 4,
}

--- Channel names, matching both hex_to_rgb's keys and the TextPlus inputs.
local RGB_CHANNELS = { "Red", "Green", "Blue" }

--- UTF-8 aware character count, for word offsets into the caption text.
local function utf8len(s)
    local _, count = string.gsub(s, "[^\128-\191]", "")
    return count
end

-- loadstring is gone from newer Lua versions, load takes a string there.
local load_text = rawget(_G, "loadstring") or load

--- Read an input that holds its own value. nil when another tool or an
--- expression drives it: GetInput on one of those can freeze Resolve for good
--- (measured with the macro's StyledText, which follows its word animation).
function caption_style.read_plain(tool, name)
    local input = tool[name]
    if not input then return nil end
    local source, expression = input:GetConnectedOutput(), input:GetExpression()
    if source or expression then return nil end
    local value = tool:GetInput(name)
    return value
end

--- Whether a clip that answers `kept` has the text it was given. Only what is the same
--- in every system counts: Resolve may answer with other line ends, and on Windows with
--- the letters outside ASCII in the system's own code.
local function has_text(kept, text)
    if type(kept) ~= "string" then return true end -- nothing to compare
    local function plain(value) return (value:gsub("[^A-Za-z0-9]", "")) end
    return plain(kept) == plain(text) and (kept ~= "" or text == "")
end

--- The Text+ tool that draws a caption, in both kinds.
function caption_style.text_tool(comp)
    return comp:FindTool("Template") or comp:FindToolByID("TextPlus")
end

--- Give a Text+ tool another size and position. nil leaves each as it is.
function caption_style.place(tool, size, center)
    if size then tool:SetInput("Size", size) end
    if center then tool:SetInput("Center", center) end
end

--- Convert a hex colour to Resolve's 0-1 range. Returns nil if unparseable.
function caption_style.hex_to_rgb(hex)
    local r, g, b = hex:match("^#?(%x%x)(%x%x)(%x%x)$")
    if not r then return nil end
    return {
        Red = tonumber(r, 16) / 255,
        Green = tonumber(g, 16) / 255,
        Blue = tonumber(b, 16) / 255,
    }
end

--- Which kind of caption a comp holds: "autosubs" for the bundled macro,
--- "textplus" for anything else.
---
--- The macro's read and write helpers are Lua source carried in the comp's own
--- tool data, so this cannot rest on the tool name alone: a third-party title
--- out of the user's media pool could call its root tool "AutoSubs" and have
--- that data compiled and run. Callers name the media pool template the clip
--- came from, and only the bundled caption reaches the helper path.
function caption_style.kind_of(comp, templateName)
    if not caption_style.is_autosubs_template(templateName) then
        return "textplus"
    end
    if comp and comp:FindTool(AUTOSUBS_TOOL) then
        return "autosubs"
    end
    return "textplus"
end

--- When each word is said, in frames of the caption's own comp. `to_frame` turns
--- seconds of the transcript into those.
function caption_style.word_timing(words, to_frame)
    local result = {}
    local startIndex = 0

    for _, word in ipairs(words or {}) do
        local endIndex = startIndex + utf8len(word.word) - 1
        local startFrame = math.max(0, to_frame(word.start))
        table.insert(result, {
            startIndex = startIndex,
            endIndex   = endIndex,
            startFrame = startFrame,
            endFrame   = math.max(startFrame, to_frame(word["end"])),
        })
        startIndex = endIndex + 1
    end

    return result
end

--- Read the macro's current input values through its own GetInputValues helper.
function caption_style.read(tool)
    local getter = tool and tool:GetData("GetInputValues")
    if not getter or getter == "" then
        error("Caption macro is missing its GetInputValues helper")
    end
    return load_text(getter)()(tool)
end

-- Run one of the macro's scripts. false when this version of the macro lacks it.
local function run_script(comp, tool, name, ...)
    local source = tool:GetData(name)
    if not source or source == "" then return false end
    load_text(source)()(comp, tool, ...)
    return true
end

-- Whether the animations that are on move the words. The macro hangs each one on these
-- inputs of its follower.
local function is_animated(comp, tool)
    local follower = comp:FindTool("Follower1")
    local level = caption_style.read_plain(tool, "AnimationLevel") == 0 and "Line" or "Word"
    for control, inputs in pairs({
        PopInEnabled = { level .. "SizeX", level .. "SizeY" },
        SlideUpEnabled = { "Offset1", "Offset2", "Offset3" },
    }) do
        if follower and caption_style.read_plain(tool, control) == 1 then
            for _, name in ipairs(inputs) do
                if follower[name] and not follower[name]:GetConnectedOutput() then return false end
            end
        end
    end
    return true
end

-- Run one of the scripts that put the animations on the words. Some time after the level
-- of the animation changes Resolve runs another one by itself, and each takes away what
-- the other is adding: on 21.0.4.5 this one failed halfway, or left a part out. Then it
-- is done again.
local function animate(comp, tool, name, ...)
    local ATTEMPTS = 10
    for attempt = 1, ATTEMPTS do
        local ok, ran = pcall(run_script, comp, tool, name, ...)
        if ok and (not ran or is_animated(comp, tool)) then return ran end
        if attempt == ATTEMPTS then
            if not ok then error(ran, 0) end
            print("[SubtitulosDaVinci] The animation of a caption is incomplete")
            return ran
        end
        bmd.wait(0.05)
    end
end

-- Change a comp without Resolve drawing it again after every value.
local function locked(comp, work)
    comp:Lock()
    local ok, err = pcall(work)
    comp:Unlock()
    if not ok then error(err, 0) end
end

local function same_value(a, b)
    if type(a) == "number" and type(b) == "number" then return math.abs(a - b) < 1e-7 end
    if type(a) ~= "table" or type(b) ~= "table" then return a == b end
    for k, v in pairs(a) do if not same_value(v, b[k]) then return false end end
    return true
end

--- Whether the frame is taller than it is wide, as in TikTok, Reels and Shorts.
function caption_style.is_vertical(comp)
    local width = tonumber(comp:GetPrefs("Comp.FrameFormat.Width"))
    local height = tonumber(comp:GetPrefs("Comp.FrameFormat.Height"))
    return width ~= nil and height ~= nil and height > width
end

-- How far over the bottom edge the styles of the app put the text, as a share of the
-- frame, and how far in a vertical video. There the description and the buttons go over
-- the last 35 %, and two lines of any of those styles end right above that.
local USUAL_HEIGHT, VERTICAL_HEIGHT = 0.12, 0.4

-- A style with the text at the height `to` instead of `from`. A style with a height of
-- its own stays as it is.
local function moved(settings, from, to)
    local place = type(settings) == "table" and settings.TextPosition
    if type(place) ~= "table" or not same_value(place[2], from) then return settings end
    local out = {}
    for k, v in pairs(settings) do out[k] = v end
    out.TextPosition = { place[1], to, place[3] }
    return out
end

--- The style that the user left in the Inspector, to use in a video of any shape.
function caption_style.capture(comp, tool)
    local settings = caption_style.read(tool)
    return caption_style.is_vertical(comp) and moved(settings, VERTICAL_HEIGHT, USUAL_HEIGHT) or settings
end

-- Controls of the macro that it copies to inputs of its Text+ tool.
local COPIED = {
    HighlightExtendHorizontal = "ExtendHorizontal4",
    HighlightExtendVertical = "ExtendVertical4",
    HighlightRound = "Round4",
}

-- Write input values through the macro's own SetInputValues helper, which also
-- rebuilds the animation. Returns the ones that were written: those that stay the same
-- as in `current` are left out, since each one makes Resolve run a script of the macro
-- and a whole preset took 0.4 to 0.9 seconds per caption on 21.0.4.5.
local function write(comp, tool, settings, current)
    if caption_style.is_vertical(comp) then settings = moved(settings, USUAL_HEIGHT, VERTICAL_HEIGHT) end
    local changed = {}
    for key, value in pairs(settings or {}) do
        if not current or not same_value(value, current[key]) then changed[key] = value end
    end
    if next(changed) == nil and is_animated(comp, tool) then return changed end
    if not animate(comp, tool, "SetInputValues", changed) then
        error("Caption macro is missing its SetInputValues helper")
    end
    -- The helper leaves the rest to the scripts Resolve runs, and now and then one of
    -- those doesn't run: identical insertions came out with different styles.
    if caption_style.read_plain(tool, "HighlightEnabled") ~= 1 then run_script(comp, tool, "RemoveHighlight") end
    local template = caption_style.text_tool(comp)
    for control, input in pairs(COPIED) do
        if template and changed[control] ~= nil then template:SetInput(input, changed[control]) end
    end
    return changed
end

local function values_of(tool)
    local ok, values = pcall(caption_style.read, tool)
    return ok and values or nil
end

--- The macro looks its word timing curve up by name, and Resolve gives that curve a
--- translated one ("Follower1Retrasarporposicióndelcarácter" in Spanish). Without it
--- the words come in with the rhythm of the template's sample text. Tell the macro the
--- name it has here. `cache` keeps it for the other captions of the same template.
function caption_style.name_word_curve(comp, tool, cache)
    local name = cache and cache.word_curve
    if not name then
        local follower = comp:FindTool("Follower1")
        local input = follower and follower.DelayByCharacterPosition
        local output = input and input:GetConnectedOutput()
        local curve = output and output:GetTool()
        name = curve and curve.Name
        if not name then return end
        if cache then cache.word_curve = name end
    end
    tool:SetData("DelaySpline", name)
end

--- Change the style of a caption that already has its text.
function caption_style.restyle(comp, tool, settings)
    local current = values_of(tool)
    locked(comp, function()
        caption_style.name_word_curve(comp, tool)
        local changed = write(comp, tool, settings, current)
        -- Words that appear one by one, or the whole line at once.
        if changed.AnimationLevel ~= nil then animate(comp, tool, "ApplyAnimationLevel") end
    end)
end

--- Whether the macro has given every word its moment. It does so by itself a little
--- after the text is written: 30 to 330 ms later on 21.0.4.5.
function caption_style.is_timed(tool)
    local timing = tool:GetData("WordTiming")
    if type(timing) ~= "table" then return false end
    for _, word in ipairs(timing) do
        if word.revealFrame == nil then return false end
    end
    return true
end

--- Wait for that, and do it from here when it doesn't happen. Returns whether the words
--- have their moment, or false plus the reason.
function caption_style.finish_timing(comp, tool, deadline)
    while not caption_style.is_timed(tool) do
        if os.time() >= deadline then
            local template = caption_style.text_tool(comp)
            local text = template and caption_style.read_plain(template, "Text")
            local ok, ran = pcall(run_script, comp, tool, "UpdateTextContent", text or "")
            if not ok then return false, tostring(ran) end
            return caption_style.is_timed(tool), "the macro did not time the words"
        end
        bmd.wait(0.05)
    end
    return true
end

--- Copy a preset with another text size and position. nil leaves each as it is.
function caption_style.with_fit(settings, size, center)
    if not size and not center then return settings end
    local out = {}
    for k, v in pairs(type(settings) == "table" and settings or {}) do out[k] = v end
    out.TextSize = size or out.TextSize
    out.TextPosition = center or out.TextPosition
    return out
end

--- Copy a preset and overlay one speaker's colour, so each caption can diverge
--- without mutating the shared preset table.
function caption_style.with_speaker(settings, speaker)
    local out = {}
    if type(settings) == "table" then
        for k, v in pairs(settings) do out[k] = v end
    end

    if not speaker or not speaker.color or not speaker.style or speaker.style == "None" then
        return out
    end

    local color = caption_style.hex_to_rgb(speaker.color)
    if not color then return out end

    out[speaker.style .. "Enabled"] = 1
    for _, channel in ipairs(RGB_CHANNELS) do
        out[speaker.style .. "Color" .. channel] = color[channel]
    end

    return out
end

--- Apply a speaker's colour to a stock TextPlus tool, which has no preset
--- mechanism of its own.
function caption_style.apply_speaker_to_textplus(tool, speaker)
    if not tool or not speaker then return false end
    if not speaker.color or speaker.color == "" then return false end
    if not speaker.style or speaker.style == "None" then return false end

    local styleId = STYLE_INDEX[speaker.style]
    if not styleId then return false end

    local color = caption_style.hex_to_rgb(speaker.color)
    if not color then return false end

    for _, channel in ipairs(RGB_CHANNELS) do
        if color[channel] ~= nil then
            tool:SetInput(channel .. styleId, color[channel])
        end
    end
    tool:SetInput("Enabled" .. styleId, 1)
    return true
end

--[[
    Put text and styling into a caption comp, whichever kind it is.

    opts:
      templateName - the media pool template this clip came from, which is what
                 decides whether the bundled macro's helpers may be run
      text     - the caption's text (optional; nil leaves the text alone)
      words    - transcript words, for the per-word highlight (autosubs only)
      to_frame - turns seconds of the transcript into frames of the clip. Without it
                 the seconds count from the clip's start
      settings - macro input values (autosubs only)
      fonts    - font_fallback plan of the transcript (optional)
      language - the caption's own language, for that plan (optional)
      speaker  - speaker whose colour to overlay (optional)
      size, center - text size and position that keep the caption in the frame, see
                 caption_fit (optional)
      cache    - a table the caller keeps for the captions of one template, for what
                 is the same in all of them (optional)

    Returns the tool that carries this caption's style, which is what callers
    tag so later batch operations can find it again, and the kind of caption. The
    words of an animated one get their moment a little later: see finish_timing.
]]
function caption_style.apply(comp, opts)
    local kind = caption_style.kind_of(comp, opts.templateName)

    if kind == "textplus" then
        local tool = caption_style.text_tool(comp)
        if not tool then
            error("Caption clip has no Text+ tool")
        end
        if opts.text ~= nil then
            tool:SetInput("StyledText", opts.text)
            if not has_text(caption_style.read_plain(tool, "StyledText"), opts.text) then
                error("Resolve kept a different text in the clip")
            end
        end
        local font = opts.fonts and opts.fonts:pick(opts.text, caption_style.read_plain(tool, "Font"),
            caption_style.read_plain(tool, "Style"), opts.language)
        if font then
            tool:SetInput("Font", font.Font)
            if font.Style then tool:SetInput("Style", font.Style) end
        end
        caption_style.place(tool, opts.size, opts.center)
        caption_style.apply_speaker_to_textplus(tool, opts.speaker)
        return tool, kind
    end

    local tool = comp:FindTool(AUTOSUBS_TOOL)
    local template = caption_style.text_tool(comp)
    if not template then
        error("AutoSubs caption is missing its text tool")
    end

    local settings = opts.fonts and opts.fonts:settings_for(opts.text, opts.language) or opts.settings
    settings = caption_style.with_fit(settings, opts.size, opts.center)
    if opts.speaker then
        settings = caption_style.with_speaker(settings, opts.speaker)
    end
    local cache = opts.cache or {}
    cache.values = cache.values or values_of(tool)

    locked(comp, function()
        caption_style.name_word_curve(comp, tool, cache)
        -- The style goes first. When Text changes, a script of the macro turns
        -- WordTiming into the moment each word appears and is highlighted, which
        -- depends on the animation and the colours.
        write(comp, tool, settings, cache.values)
        if opts.text ~= nil then
            local rate = tonumber(comp:GetPrefs("Comp.FrameFormat.Rate")) or 24
            tool:SetData("WordTiming", caption_style.word_timing(opts.words, opts.to_frame
                or function(seconds) return math.floor(seconds * rate + 0.5) end))
            template:SetInput("Text", opts.text)

            -- Sync CharacterLevelStyling1.Text so the Follower1 -> CLS binding
            -- chain re-evaluates on playback. The macro's own callback does this
            -- too, but Fusion sometimes skips it.
            local cls = comp:FindTool("CharacterLevelStyling1")
            if cls then
                pcall(cls.SetInput, cls, "Text", opts.text)
            end

            -- That script is almost three times faster while the comp is locked. If it
            -- doesn't run here at all, only the first caption waits for it.
            for _ = 1, cache.late and 0 or 100 do
                if caption_style.is_timed(tool) then break end
                bmd.wait(0.005)
            end
            cache.late = not caption_style.is_timed(tool)
        end
    end)

    return tool, kind
end

return caption_style
