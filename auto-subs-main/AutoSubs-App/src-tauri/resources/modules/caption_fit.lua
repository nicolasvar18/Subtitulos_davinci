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

---@diagnostic disable: undefined-global
local caption_style = AutoSubs_require("caption_style")
local font_fallback = AutoSubs_require("font_fallback")

local M = {}

local MARGIN = 0.04   -- of the frame width, kept free on each side
local SAMPLES = 2     -- captions drawn for each kind of writing
local OWN_SIZE = 0.6  -- a caption that needs less than this share of the usual size

-- Size times line units that fits, for when Resolve doesn't draw the text. Measured
-- with the default font, one of the wide ones.
local USUAL_CAPACITY = 1.37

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

-- The size at which the text of a caption reaches the margins, or nil when Resolve
-- doesn't draw it. The picture ends at the frame, so it is measured at small sizes,
-- where the text is whole, and its edges move in a straight line from there.
local function reach(comp, tool, size)
    local frame = full_text_frame(comp)
    local function edges(at)
        tool:SetInput("Size", at)
        local image = tool.Output:GetValue(frame)
        local window = image and image.DataWindow
        if not window or window[3] <= window[1] then return nil end
        return window[1] / image.Width, window[3] / image.Width
    end
    local big, left, right = size, nil, nil
    repeat
        big = big / 2
        left, right = edges(big)
        if not left then return nil end
    until (left > 0 and right < 1) or big < size / 10
    if left <= 0 or right >= 1 then return nil end

    local small = big / 2
    local small_left, small_right = edges(small)
    if not small_left then return nil end
    local limit
    local function side(room, moved)
        -- An edge that starts at the margin is where the style puts the text.
        if room <= 0 or moved <= 0 then return end
        local at = small + room * (big - small) / moved
        limit = limit and math.min(limit, at) or at
    end
    side(small_left - MARGIN, small_left - left)
    side(1 - MARGIN - small_right, right - small_right)
    return limit
end

local function rounded(size) return math.floor(size * 10000) / 10000 end

--[[
    The size for the captions of a transcript.

    texts    - the text of every caption, so that restyling some of them comes to the
               same size as all of them
    captions - the ones on the timeline: { { text, draw }, ... }. `draw()` writes the
               caption in its style and returns its comp and its Text+ tool

    Returns nil when the style's size is fine, or { from, to, own, size_of }: `own`
    counts the captions with a smaller size of their own, and size_of(text) is nil for
    a caption that keeps the style's size.
]]
function M.plan(texts, captions)
    local groups = {}
    for _, caption in ipairs(captions) do
        local units, kind = widest_line(caption.text)
        groups[kind] = groups[kind] or {}
        table.insert(groups[kind], { units = units, draw = caption.draw })
    end

    local base
    local capacity = {}
    for kind, group in pairs(groups) do
        table.sort(group, function(a, b) return a.units > b.units end)
        for n = 1, math.min(SAMPLES, #group) do
            local comp, tool = group[n].draw()
            local size = caption_style.read_plain(tool, "Size")
            -- A size driven by something else, or text that wraps in a box or follows a
            -- shape, is the template's own design.
            if type(size) ~= "number" or size <= 0
                or (caption_style.read_plain(tool, "LayoutType") or 0) ~= 0 then
                return nil
            end
            base = base or size
            if group[n].units * size < 0.6 * USUAL_CAPACITY then break end
            local ok, limit = pcall(reach, comp, tool, size)
            tool:SetInput("Size", size)
            if not ok then
                print("[AutoSubs] Could not measure a caption: " .. tostring(limit))
                limit = nil
            end
            capacity[kind] = math.min(capacity[kind] or math.huge,
                limit and limit * group[n].units or USUAL_CAPACITY)
        end
    end
    if next(capacity) == nil then return nil end

    local function fitting(text)
        local units, kind = widest_line(text)
        if units == 0 or not capacity[kind] then return base end
        return math.min(base, rounded(capacity[kind] / units))
    end
    local sizes = {}
    for n, text in ipairs(texts) do sizes[n] = fitting(text) end
    table.sort(sizes)
    if #sizes == 0 or sizes[1] >= base then return nil end
    local usual, common, own = sizes[math.floor((#sizes + 1) / 2)], base, 0
    for _, size in ipairs(sizes) do
        if size >= usual * OWN_SIZE then common = size break end
        own = own + 1
    end
    return {
        from = base,
        to = common,
        own = own,
        size_of = function(text)
            local size = math.min(common, fitting(text))
            return size < base and size or nil
        end,
    }
end

-- What the app is told about it.
function M.report(fit)
    return fit and { from = fit.from, to = fit.to, own = fit.own } or nil
end

return M
