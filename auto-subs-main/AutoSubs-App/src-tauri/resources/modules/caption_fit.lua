-- Keeps the captions inside the frame.
--
-- Text+ neither breaks nor shrinks a line that is too long: it runs off both sides.
-- Sizes are a share of the frame width, so a vertical video has the same limit. On
-- 21.0.4.5 the default style (Arial Rounded MT Bold at 0.07) needs 1.05 frames for a
-- line of 42 characters, which is what the Standard style allows.
--
-- So Resolve draws the widest captions small first, and the edges of that picture
-- tell the size that still fits. All captions share it: text that changes size from
-- one caption to the next looks broken. A caption far wider than the others gets a
-- smaller size of its own instead of shrinking them all. Nothing is made larger.
--
-- Text+ centres its lines on one point. A single line of the default style ends 8 % above
-- the bottom edge of a 16:9 frame, two lines 1 %, and three don't fit. When the tallest
-- caption comes too close to an edge, all of them move away from it by the same amount.

---@diagnostic disable: undefined-global
local caption_style = AutoSubs_require("caption_style")
local font_fallback = AutoSubs_require("font_fallback")

local M = {}

local MARGIN = 0.05   -- of the frame, kept free on every side: the safe area for text in EBU R 95
local BUTTONS = 0.11  -- the same for the sides of a vertical video, where TikTok has buttons
local LINE = 0.8      -- from one line to the next, in units of size times frame width
local SAMPLES = 2     -- captions drawn for each kind of writing
local OWN_SIZE = 0.6  -- a caption that needs less than this share of the usual size

-- Size times line units that take the whole width, for when Resolve doesn't draw the
-- text. Measured with the default font, one of the wide ones.
local USUAL_CAPACITY = 1.52

-- Rough widths of the characters in caption fonts. They tell which captions are the
-- widest, and what a measured one means for the others.
local NARROW, WIDE = {}, {}
for c in (" iljtfr.,:;'!|()[]/-\""):gmatch(".") do NARROW[c:byte()] = true end
for c in ("mwMW@%"):gmatch(".") do WIDE[c:byte()] = true end

local function character(cp)
    if cp < 0x80 then
        local width = NARROW[cp] and 0.33 or WIDE[cp] and 0.9 or cp >= 0x41 and cp <= 0x5A and 0.7 or 0.58
        return width, cp >= 0x41 and "latin" or nil
    end
    if cp >= 0x300 and cp <= 0x36F then return 0 end -- accents over the letter before
    if (cp >= 0x1100 and cp <= 0x11FF) or (cp >= 0x2E80 and cp <= 0xD7FF) or (cp >= 0xF900 and cp <= 0xFAFF)
        or (cp >= 0xFF00 and cp <= 0xFF60) or cp >= 0x1F000 then
        return 1, "square"
    end
    return 0.6, cp < 0x370 and "latin" or cp < 0x530 and "greek" or cp < 0x2000 and "other" or nil
end

-- Units of the widest line of a text, and the kind of writing it is in.
local function widest_line(text)
    local widest, kind = 0, "latin"
    for line in ((type(text) == "string" and text or "") .. "\n"):gmatch("(.-)\r?\n") do
        local units, by_kind = 0, {}
        for cp in font_fallback.each_codepoint(line) do
            local width, writing = character(cp)
            units = units + width
            if writing then by_kind[writing] = (by_kind[writing] or 0) + width end
        end
        if units > widest then
            widest, kind = units, "latin"
            for writing, sum in pairs(by_kind) do
                if sum > (by_kind[kind] or 0) then kind = writing end
            end
        end
    end
    return widest, kind
end

-- A frame with the whole text on screen. The words of the bundled caption come in
-- one by one and can leave together at the end.
local function full_text_frame(comp)
    local attrs = comp:GetAttrs() or {}
    local first, last = tonumber(attrs.COMPN_RenderStart) or 0, tonumber(attrs.COMPN_RenderEnd) or 0
    local macro = comp:FindTool("AutoSubs")
    local mode = macro and caption_style.read_plain(macro, "AnimationMode")
    if not mode then return math.floor((first + last) / 2) end
    if mode == 0 then return last end
    local length = tonumber(caption_style.read_plain(macro, "AnimationLength")) or 0
    local rate = tonumber(comp:GetPrefs("Comp.FrameFormat.Rate")) or 24
    return math.max(first, last - math.ceil(length * rate) - 1)
end

-- The edges of a caption at two small sizes, as shares of the frame, or nil when Resolve
-- doesn't draw it. The picture ends at the frame, so it is measured at sizes where the
-- text is whole, and its edges move in a straight line from there.
local function measure(comp, tool, size)
    local frame = full_text_frame(comp)
    local function edges(at)
        tool:SetInput("Size", at)
        local image = tool.Output:GetValue(frame)
        local window = image and image.DataWindow
        if not window or window[3] <= window[1] then return nil end
        return {
            size = at, shape = image.Width / image.Height,
            left = window[1] / image.Width, right = window[3] / image.Width,
            bottom = window[2] / image.Height, top = window[4] / image.Height,
        }
    end
    local big = { size = size }
    repeat
        big = edges(big.size / 2)
        if not big then return nil end
    until (big.left > 0 and big.right < 1) or big.size < size / 10
    if big.left <= 0 or big.right >= 1 then return nil end
    local small = edges(big.size / 2)
    return small and { small = small, big = big }
end

-- The size at which a measured caption reaches `margin` at its sides.
local function widest_size(measured, margin)
    local small, big = measured.small, measured.big
    local limit
    local function side(room, moved)
        -- An edge that starts at the margin is where the style puts the text.
        if room <= 0 or moved <= 0 then return end
        local at = small.size + room * (big.size - small.size) / moved
        limit = limit and math.min(limit, at) or at
    end
    side(small.left - margin, small.left - big.left)
    side(1 - margin - small.right, big.right - small.right)
    return limit
end

-- How far up a measured caption of several lines has to go at a size, negative for down.
-- It may come as close to an edge as a single line of that style does: that is where the
-- style puts the text.
local function lift(measured, size, lines)
    local small, big = measured.small, measured.big
    if big.bottom <= 0 or big.top >= 1 then return 0 end
    local function at(edge)
        return small[edge] + (big[edge] - small[edge]) * (size - small.size) / (big.size - small.size)
    end
    local bottom, top = at("bottom"), at("top")
    local others = (lines - 1) / 2 * LINE * size * big.shape
    local lowest = math.min(MARGIN, bottom + others)
    local highest = math.max(1 - MARGIN, top - others)
    if bottom < lowest then return math.min(lowest - bottom, math.max(0, highest - top)) end
    if top > highest then return math.max(highest - top, math.min(0, lowest - bottom)) end
    return 0
end

local function rounded(size) return math.floor(size * 10000) / 10000 end

local function line_count(text)
    local _, breaks = (type(text) == "string" and text or ""):gsub("\n", "")
    return breaks + 1
end

--[[
    The size and the place for the captions of a transcript.

    texts    - the text of every caption, so that restyling some of them comes to the
               same size as all of them
    captions - the ones on the timeline: { { text, draw }, ... }. `draw()` writes the
               caption in its style and returns its comp and its Text+ tool

    Returns nil when those of the style are fine, or { from, to, own, size_of, center }:
    `own` counts the captions with a smaller size of their own, size_of(text) is nil for
    a caption that keeps the style's size, and `center` is the position for all of them,
    or nil when they stay where the style puts them.
]]
function M.plan(texts, captions)
    local groups = {}
    for _, caption in ipairs(captions) do
        local units, kind = widest_line(caption.text)
        groups[kind] = groups[kind] or {}
        table.insert(groups[kind], { units = units, lines = line_count(caption.text), text = caption.text,
            draw = caption.draw })
    end

    local base
    -- Writes the caption and says whether its size is ours to change: one driven by
    -- something else, or text that wraps in a box or follows a shape, is the template's
    -- own design.
    local function draw(caption)
        if not caption.tool then caption.comp, caption.tool = caption.draw() end
        local size = caption_style.read_plain(caption.tool, "Size")
        if type(size) ~= "number" or size <= 0
            or (caption_style.read_plain(caption.tool, "LayoutType") or 0) ~= 0 then
            return false
        end
        base = base or size
        return true
    end
    local function measured(caption)
        if caption.measured == nil then
            local ok, result = pcall(measure, caption.comp, caption.tool, base)
            caption.tool:SetInput("Size", base)
            if not ok then
                print("[AutoSubs] Could not measure a caption: " .. tostring(result))
                result = nil
            end
            caption.measured = result or false
        end
        return caption.measured or nil
    end

    local capacity = {}
    for kind, group in pairs(groups) do
        table.sort(group, function(a, b) return a.units > b.units end)
        for n = 1, math.min(SAMPLES, #group) do
            if not draw(group[n]) then return nil end
            local margin = caption_style.is_vertical(group[n].comp) and BUTTONS or MARGIN
            local usual = USUAL_CAPACITY * (1 - 2 * margin)
            if group[n].units * base < 0.6 * usual then break end
            local limit = measured(group[n])
            limit = limit and widest_size(limit, margin)
            capacity[kind] = math.min(capacity[kind] or math.huge, limit and limit * group[n].units or usual)
        end
    end
    if not base then return nil end

    local function fitting(text)
        local units, kind = widest_line(text)
        if units == 0 or not capacity[kind] then return base end
        return math.min(base, rounded(capacity[kind] / units))
    end
    local sizes = {}
    for n, text in ipairs(texts) do sizes[n] = fitting(text) end
    table.sort(sizes)
    local usual, common, own = sizes[math.floor((#sizes + 1) / 2)] or base, base, 0
    for _, size in ipairs(sizes) do
        if size >= usual * OWN_SIZE then common = size break end
        own = own + 1
    end
    local function final_size(text) return math.min(common, fitting(text)) end

    -- The tallest caption of each kind of writing says whether they have to move.
    local center, moved = nil, 0
    for _, group in pairs(groups) do
        local tallest, height
        for _, caption in ipairs(group) do
            local tall = caption.lines * final_size(caption.text)
            -- The last line reaches lower with one of these letters.
            if (caption.text:match("[^\n]*$")):find("[gjpqy,;]") then tall = tall * 1.01 end
            if caption.lines > 1 and tall > (height or 0) then tallest, height = caption, tall end
        end
        if tallest and draw(tallest) then
            local place = caption_style.read_plain(tallest.tool, "Center")
            local edges = type(place) == "table" and measured(tallest)
            local by = edges and lift(edges, final_size(tallest.text), tallest.lines) or 0
            if math.abs(by) > math.abs(moved) then
                center, moved = { place[1], place[2] + by, place[3] }, by
            end
        end
    end

    if common >= base and own == 0 and not center then return nil end
    return {
        from = base,
        to = common,
        own = own,
        center = center,
        size_of = function(text)
            local size = final_size(text)
            return size < base and size or nil
        end,
    }
end

-- What the app is told about the size.
function M.report(fit)
    if not fit or (fit.to >= fit.from and fit.own == 0) then return nil end
    return { from = fit.from, to = fit.to, own = fit.own }
end

return M
