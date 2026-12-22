-- Picks a caption font that can draw the text.
--
-- Resolve draws an empty box for every character the font lacks; it never looks
-- for another font by itself. The bundled captions use Arial Rounded MT Bold,
-- which has Western European letters and nothing else: no Polish, Czech, Turkish,
-- Romanian or Vietnamese letters, no Cyrillic, Greek or any other script. The
-- fonts of the built-in presets have gaps too. While a caption is on one of
-- those, its text is checked character by character and another family takes over
-- when something is missing. Any other font is the user's choice and stays,
-- unless it isn't installed.
--
-- The decision is for the whole transcript first, so captions don't switch
-- between fonts, and per caption only when a caption has a script of its own.

---@diagnostic disable: undefined-global
local resolve_env = AutoSubs_require("resolve_env")

local M = {}

-- Keep this in sync with the Font default of both bundled templates.
M.DEFAULT_FONT = "Arial Rounded MT Bold"

-- Substitutes for fonts that ship on macOS / Linux but NOT on Windows.
-- Used when a preset references one of these and it isn't installed.
-- Each entry is an ordered list; the first installed candidate wins.
M.FONT_SUBSTITUTES = {
    -- Futura (macOS geometric sans) → Century Gothic is the closest Windows match
    ["futura"]                 = { "Century Gothic", "Trebuchet MS", "Segoe UI", "Arial" },
    ["futura pt"]              = { "Century Gothic", "Trebuchet MS", "Segoe UI", "Arial" },
    ["futura condensed"]       = { "Century Gothic", "Trebuchet MS", "Arial Narrow", "Arial" },
    -- Chalkboard (macOS chalk/handwritten) → Comic Sans is the standard Windows alt
    ["chalkboard"]             = { "Comic Sans MS", "Segoe Print", "Segoe Script", "Arial" },
    ["chalkboard se"]          = { "Comic Sans MS", "Segoe Print", "Segoe Script", "Arial" },
    -- Menlo (macOS monospace) → Consolas is the standard Windows monospace
    ["menlo"]                  = { "Consolas", "Courier New", "Lucida Console", "Arial" },
    -- Monaco (macOS monospace fallback)
    ["monaco"]                 = { "Consolas", "Courier New", "Lucida Console", "Arial" },
    -- Optima (macOS humanist serif)
    ["optima"]                 = { "Segoe UI", "Calibri", "Arial", "Tahoma" },
    -- Helvetica Neue (macOS system sans) → Arial is the Windows default
    ["helvetica neue"]         = { "Arial", "Calibri", "Segoe UI" },
    ["helvetica"]              = { "Arial", "Calibri", "Segoe UI" },
    -- Gill Sans (macOS humanist)
    ["gill sans"]              = { "Trebuchet MS", "Segoe UI", "Calibri", "Arial" },
    ["gill sans mt"]           = { "Trebuchet MS", "Segoe UI", "Calibri", "Arial" },
    -- SF Pro (Apple system font)
    ["sf pro display"]         = { "Segoe UI", "Calibri", "Arial" },
    ["sf pro text"]            = { "Segoe UI", "Calibri", "Arial" },
    ["sf pro"]                 = { "Segoe UI", "Calibri", "Arial" },
    -- Avenir (macOS geometric)
    ["avenir"]                 = { "Century Gothic", "Trebuchet MS", "Segoe UI", "Arial" },
    ["avenir next"]            = { "Century Gothic", "Trebuchet MS", "Segoe UI", "Arial" },
    -- Rockwell (present on some but not all Windows installs)
    ["rockwell"]               = { "Rockwell", "Courier New", "Georgia", "Arial" },
    -- Didot (macOS serif)
    ["didot"]                  = { "Bodoni MT", "Georgia", "Times New Roman", "Arial" },
    -- American Typewriter
    ["american typewriter"]    = { "Courier New", "Consolas", "Lucida Console", "Arial" },
    -- Marker Felt (macOS marker)
    ["marker felt"]            = { "Comic Sans MS", "Segoe Print", "Arial" },
    -- Zapf Dingbats / Symbol (special glyph fonts)
    ["zapf dingbats"]          = { "Wingdings", "Symbol", "Arial" },
    -- Apple Chancery / Zapfino (calligraphic)
    ["apple chancery"]         = { "Segoe Script", "Comic Sans MS", "Arial" },
    ["zapfino"]                = { "Segoe Script", "Comic Sans MS", "Arial" },
}

-- ---------------------------------------------------------------------------
-- Which characters belong to which script
-- ---------------------------------------------------------------------------

-- What the fonts of the bundled captions and presets can draw, read from their
-- character maps. `instead` names families with the same look and more letters.
local SIGNS = { 0x192, 0x192, 0x2C6, 0x2DD, 0x3C0, 0x3C0, 0x2013, 0x2022, 0x2026, 0x203A, 0x20AC, 0x20AC,
    0x2122, 0x2126, 0x2200, 0x22FF, 0x25CA, 0x25CA }
local KNOWN_FONTS = {
    ["arial rounded mt bold"] = {
        0x00, 0xB6, 0xB8, 0xFF, 0x131, 0x131, 0x152, 0x153, 0x160, 0x161, 0x178, 0x178,
    },
    ["futura"] = { 0x00, 0x149, 0x14C, 0x17E, 0x218, 0x21B },
    ["menlo"] = {
        0x00, 0x221, 0x250, 0x2FF, 0x374, 0x45F, 0x490, 0x49B, 0x10D0, 0x10FC,
        0x1E00, 0x1EA1, 0x1EAC, 0x1EAD, 0x1EB6, 0x1EB9, 0x1ED8, 0x1EDD, 0x1EE8, 0x1EEB, 0x1F00, 0x1FFE,
        0x2010, 0x205F,
    },
    ["chalkboard"] = {
        0x00, 0xA3, 0xA5, 0xA5, 0xA7, 0xAC, 0xAE, 0xB1, 0xB4, 0xB8, 0xBA, 0xBB, 0xBF, 0xCF, 0xD1, 0xD6,
        0xD8, 0xDD, 0xDF, 0xEF, 0xF1, 0xFD, 0xFF, 0xFF, 0x106, 0x109, 0x122, 0x125, 0x130, 0x131,
        0x139, 0x13C, 0x143, 0x146, 0x152, 0x157, 0x15A, 0x15F, 0x162, 0x163, 0x16E, 0x16F, 0x178, 0x17A,
        0x218, 0x21B, instead = { "Chalkboard SE", "Comic Sans MS" },
    },
}

local function in_ranges(cp, list)
    for i = 1, #list, 2 do
        if cp >= list[i] and cp <= list[i + 1] then return true end
    end
    return false
end

local EUROPEAN_SCRIPTS = { latin = true, greek = true, cyrillic = true }

-- Ranges in ascending order. "latin" is any letter for European languages. Han
-- characters are shared by several languages; see han_script. Signs and emoji
-- are not listed: no text font covers them all and Resolve draws emoji anyway.
local RANGES = {
    { 0x00B7, 0x024F, "latin" }, { 0x0250, 0x02FF, "latin" }, { 0x0370, 0x03FF, "greek" },
    { 0x0400, 0x052F, "cyrillic" }, { 0x0530, 0x058F, "armenian" }, { 0x0590, 0x05FF, "hebrew" },
    { 0x0600, 0x06FF, "arabic" }, { 0x0750, 0x077F, "arabic" }, { 0x08A0, 0x08FF, "arabic" },
    { 0x0900, 0x097F, "devanagari" }, { 0x0980, 0x09FF, "bengali" }, { 0x0A00, 0x0A7F, "gurmukhi" },
    { 0x0A80, 0x0AFF, "gujarati" }, { 0x0B00, 0x0B7F, "oriya" }, { 0x0B80, 0x0BFF, "tamil" },
    { 0x0C00, 0x0C7F, "telugu" }, { 0x0C80, 0x0CFF, "kannada" }, { 0x0D00, 0x0D7F, "malayalam" },
    { 0x0D80, 0x0DFF, "sinhala" }, { 0x0E00, 0x0E7F, "thai" }, { 0x0E80, 0x0EFF, "lao" },
    { 0x0F00, 0x0FFF, "tibetan" }, { 0x1000, 0x109F, "myanmar" }, { 0x10A0, 0x10FF, "georgian" },
    { 0x1100, 0x11FF, "korean" }, { 0x1200, 0x139F, "ethiopic" }, { 0x1780, 0x17FF, "khmer" },
    { 0x1C90, 0x1CBF, "georgian" }, { 0x1E00, 0x1EFF, "latin" }, { 0x1F00, 0x1FFF, "greek" },
    { 0x2010, 0x2015, "latin" }, { 0x2D00, 0x2D2F, "georgian" }, { 0x3001, 0x303F, "han" },
    { 0x3040, 0x30FF, "japanese" }, { 0x3130, 0x318F, "korean" }, { 0x31F0, 0x31FF, "japanese" },
    { 0x3400, 0x4DBF, "han" }, { 0x4E00, 0x9FFF, "han" }, { 0xAC00, 0xD7FF, "korean" },
    { 0xF900, 0xFAFF, "han" }, { 0xFB1D, 0xFB4F, "hebrew" }, { 0xFB50, 0xFDFF, "arabic" },
    { 0xFE70, 0xFEFF, "arabic" }, { 0xFF01, 0xFF60, "han" }, { 0xFF66, 0xFF9F, "japanese" },
    { 0xFFA0, 0xFFDC, "korean" }, { 0x20000, 0x3FFFF, "han" },
}

local function script_of(cp)
    local low, high = 1, #RANGES
    while low <= high do
        local mid = math.floor((low + high) / 2)
        local range = RANGES[mid]
        if cp < range[1] then
            high = mid - 1
        elseif cp > range[2] then
            low = mid + 1
        else
            return range[3]
        end
    end
    return nil
end

-- Code points of a UTF-8 string; bytes that are not valid UTF-8 are skipped.
function M.each_codepoint(text)
    local i, n = 1, #text
    return function()
        while i <= n do
            local b = text:byte(i)
            local size = b < 0x80 and 1 or b >= 0xF0 and b < 0xF5 and 4 or b >= 0xE0 and b < 0xF0 and 3
                or b >= 0xC2 and b < 0xE0 and 2 or nil
            if size == nil then
                i = i + 1
            else
                local cp = size == 1 and b or b % 2 ^ (7 - size)
                for k = 1, size - 1 do
                    local c = text:byte(i + k)
                    if not c or c < 0x80 or c > 0xBF then cp = nil break end
                    cp = cp * 64 + c - 0x80
                end
                i = i + (cp and size or 1)
                if cp then return cp end
            end
        end
        return nil
    end
end

-- Characters a font can't draw, counted per script, and whether the text has plain
-- Latin letters, and digits or punctuation, too. `covers` tells which characters the
-- font has.
function M.missing_scripts(text, covers)
    local counts, has_latin, has_signs = {}, false, false
    if type(text) ~= "string" then return counts, false, false end
    for cp in M.each_codepoint(text) do
        if cp < 0x80 then
            if (cp >= 0x41 and cp <= 0x5A) or (cp >= 0x61 and cp <= 0x7A) then
                has_latin = true
            elseif cp > 0x20 then
                has_signs = true
            end
        elseif not covers(cp) then
            local script = script_of(cp)
            if script then counts[script] = (counts[script] or 0) + 1 end
        end
    end
    return counts, has_latin, has_signs
end

-- Japanese, Chinese and Korean draw the same Han characters differently. Kana or
-- hangul next to them settle it, then the language.
local function han_script(counts, language)
    if (counts.japanese or 0) > 0 then return "japanese" end
    if (counts.korean or 0) > 0 then return "korean" end
    local lang = type(language) == "string" and language:lower() or ""
    local primary = lang:match("^%a+") or ""
    if primary == "ja" then return "japanese" end
    if primary == "ko" then return "korean" end
    if primary == "yue" or lang:find("hant", 1, true) or lang:find("%-tw") or lang:find("%-hk") then
        return "chinese_tc"
    end
    if primary == "zh" then return "chinese_sc" end
    return nil
end

-- ---------------------------------------------------------------------------
-- Families per script
-- ---------------------------------------------------------------------------

-- First installed family wins, starting with the ones of the running system.
-- Every macOS entry was checked against the font's own character map.
local EUROPEAN = {
    OSX = { "Arial", "Helvetica Neue", "Arial Unicode MS" },
    Windows = { "Arial", "Segoe UI", "Verdana", "Tahoma" },
    Linux = { "Noto Sans", "DejaVu Sans", "Liberation Sans", "Open Sans", "FreeSans" },
}
local INDIC_WINDOWS = { "Nirmala UI", "Nirmala Text" }

local function indic(macos, name, extra)
    return { OSX = macos, Windows = INDIC_WINDOWS,
        Linux = { "Noto Sans " .. name, "Lohit " .. name, extra } }
end

M.CANDIDATES = {
    latin      = EUROPEAN,
    greek      = EUROPEAN,
    cyrillic   = EUROPEAN,
    japanese   = {
        OSX = { "Hiragino Sans", "Hiragino Kaku Gothic ProN", "Hiragino Maru Gothic ProN", "Arial Unicode MS" },
        Windows = { "Yu Gothic UI", "Meiryo", "Yu Gothic", "BIZ UDGothic", "MS Gothic" },
        Linux = { "Noto Sans CJK JP", "Noto Sans JP", "Source Han Sans JP", "IPAexGothic", "IPAGothic",
            "TakaoPGothic", "VL PGothic", "Droid Sans Fallback" },
    },
    korean     = {
        OSX = { "Apple SD Gothic Neo", "AppleGothic", "Arial Unicode MS" },
        Windows = { "Malgun Gothic", "Gulim" },
        Linux = { "Noto Sans CJK KR", "Noto Sans KR", "Source Han Sans KR", "NanumGothic", "UnDotum",
            "Droid Sans Fallback" },
    },
    chinese_sc = {
        OSX = { "PingFang SC", "Hiragino Sans GB", "Heiti SC", "Songti SC", "Arial Unicode MS" },
        Windows = { "Microsoft YaHei UI", "Microsoft YaHei", "DengXian", "SimHei" },
        Linux = { "Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC", "WenQuanYi Micro Hei",
            "WenQuanYi Zen Hei", "Droid Sans Fallback" },
    },
    chinese_tc = {
        OSX = { "PingFang TC", "PingFang HK", "Heiti TC", "Songti TC", "Arial Unicode MS" },
        Windows = { "Microsoft JhengHei UI", "Microsoft JhengHei", "PMingLiU" },
        Linux = { "Noto Sans CJK TC", "Noto Sans TC", "Source Han Sans TC", "Noto Sans CJK SC",
            "WenQuanYi Micro Hei", "WenQuanYi Zen Hei", "Droid Sans Fallback" },
    },
    arabic     = {
        OSX = { "Geeza Pro", "Arial", "Tahoma", "Arial Unicode MS" },
        Windows = { "Segoe UI", "Tahoma", "Arial" },
        Linux = { "Noto Sans Arabic", "Noto Naskh Arabic", "DejaVu Sans", "KacstOne", "FreeSans" },
    },
    hebrew     = {
        OSX = { "Arial Hebrew", "Arial", "Tahoma", "Arial Unicode MS" },
        Windows = { "Segoe UI", "Arial", "Tahoma" },
        Linux = { "Noto Sans Hebrew", "DejaVu Sans", "Liberation Sans", "FreeSans" },
    },
    thai       = {
        OSX = { "Thonburi", "Sukhumvit Set", "Arial Unicode MS" },
        Windows = { "Leelawadee UI", "Leelawadee", "Tahoma" },
        Linux = { "Noto Sans Thai", "Loma", "Garuda", "Waree" },
    },
    devanagari = indic({ "Kohinoor Devanagari", "Devanagari Sangam MN", "Arial Unicode MS" }, "Devanagari", "Mangal"),
    bengali    = indic({ "Kohinoor Bangla", "Bangla Sangam MN", "Arial Unicode MS" }, "Bengali", "Mukti Narrow"),
    gurmukhi   = indic({ "Mukta Mahee", "Gurmukhi Sangam MN", "Arial Unicode MS" }, "Gurmukhi", "Saab"),
    gujarati   = indic({ "Gujarati Sangam MN", "Kohinoor Gujarati", "Arial Unicode MS" }, "Gujarati", "Rekha"),
    oriya      = indic({ "Oriya Sangam MN", "Noto Sans Oriya", "Arial Unicode MS" }, "Oriya", "Noto Sans Odia"),
    tamil      = indic({ "Tamil Sangam MN", "Arial Unicode MS" }, "Tamil", "FreeSans"),
    telugu     = indic({ "Kohinoor Telugu", "Telugu Sangam MN", "Arial Unicode MS" }, "Telugu", "Pothana2000"),
    kannada    = indic({ "Kannada Sangam MN", "Noto Sans Kannada", "Arial Unicode MS" }, "Kannada", "Kedage"),
    malayalam  = indic({ "Malayalam Sangam MN", "Arial Unicode MS" }, "Malayalam", "Meera"),
    sinhala    = indic({ "Sinhala Sangam MN", "Arial Unicode MS" }, "Sinhala", "LKLUG"),
    armenian   = {
        OSX = { "Noto Sans Armenian", "Mshtakan", "Arial Unicode MS" },
        Windows = { "Segoe UI", "Sylfaen" },
        Linux = { "Noto Sans Armenian", "DejaVu Sans", "FreeSans" },
    },
    georgian   = {
        OSX = { "Helvetica Neue", "Helvetica", "Arial Unicode MS" },
        Windows = { "Segoe UI", "Sylfaen" },
        Linux = { "Noto Sans Georgian", "DejaVu Sans", "FreeSans" },
    },
    ethiopic   = {
        OSX = { "Kefa III", "Kefa" },
        Windows = { "Ebrima", "Nyala" },
        Linux = { "Noto Sans Ethiopic", "Abyssinica SIL", "FreeSerif" },
    },
    khmer      = {
        OSX = { "Khmer Sangam MN", "Khmer MN" },
        Windows = { "Leelawadee UI", "Khmer UI" },
        Linux = { "Noto Sans Khmer", "Khmer OS" },
    },
    lao        = {
        OSX = { "Lao Sangam MN", "Lao MN" },
        Windows = { "Leelawadee UI", "Lao UI" },
        Linux = { "Noto Sans Lao", "Phetsarath OT", "DejaVu Sans" },
    },
    myanmar    = {
        OSX = { "Noto Sans Myanmar", "Myanmar Sangam MN", "Myanmar MN" },
        Windows = { "Myanmar Text" },
        Linux = { "Noto Sans Myanmar", "Padauk" },
    },
    tibetan    = {
        OSX = { "Kailasa", "Kokonor" },
        Windows = { "Microsoft Himalaya" },
        Linux = { "Noto Serif Tibetan", "Noto Sans Tibetan", "Jomolhari" },
    },
}

-- What these can't draw besides their own script: "letters" is A to Z, "signs" also
-- the digits and the full stop, comma and the like. They are skipped when the captions
-- have those, unless nothing else is installed. The macOS ones were read from their
-- character maps; for the Noto fonts of a Linux system the worst is assumed.
local LACKS = {
    ["arial hebrew"] = "letters", ["kohinoor gujarati"] = "letters", ["mshtakan"] = "letters",
    ["noto sans kannada"] = "letters", ["noto sans oriya"] = "letters",
    ["geeza pro"] = "signs", ["kailasa"] = "signs", ["kokonor"] = "signs",
}
for _, name in ipairs({ "armenian", "myanmar", "arabic", "hebrew", "thai", "devanagari", "bengali", "gurmukhi",
    "gujarati", "tamil", "telugu", "malayalam", "sinhala", "georgian", "ethiopic", "khmer", "lao", "tibetan" }) do
    LACKS["noto sans " .. name] = "signs"
end
LACKS["noto naskh arabic"], LACKS["noto serif tibetan"] = "signs", "signs"

local PLATFORMS = { "OSX", "Windows", "Linux" }

-- ---------------------------------------------------------------------------
-- Installed fonts
-- ---------------------------------------------------------------------------

local cached_fonts = nil

-- Installed families by lower-case name: { canonical, styles }. SetInput doesn't
-- correct the Style after a font change the way the Inspector does, so the
-- styles matter too.
function M.get_installed_fonts()
    if cached_fonts then return cached_fonts end
    local list = nil
    pcall(function()
        local fu = resolve_env.get_fusion()
        list = fu.FontManager:GetFontList()
    end)
    -- Cached even when empty: asking again on every caption stalls Resolve.
    cached_fonts = {}
    for name, weights in pairs(type(list) == "table" and list or {}) do
        if type(name) == "string" and name ~= "" then
            local styles = {}
            for style in pairs(type(weights) == "table" and weights or {}) do
                if type(style) == "string" and style ~= "" then styles[style] = true end
            end
            cached_fonts[name:lower()] = { canonical = name, styles = styles }
        end
    end
    return cached_fonts
end

-- Forget the font list, so a font installed meanwhile is found.
function M.refresh()
    cached_fonts = nil
end

-- The default font is a bold one, so its replacement should be too. Hiragino
-- counts its weights from W0 to W9.
local BOLD_STYLES = { "Bold", "W6", "Semibold", "SemiBold", "Semi Bold", "DemiBold", "Demi", "W7", "W8",
    "Medium", "W4", "W5", "Regular", "Normal", "Book", "W3", "Roman", "Light" }
local PLAIN_STYLES = { "Regular", "Normal", "Book", "Medium", "W3", "W4", "Roman", "Bold" }

local function pick_style(font, wanted, order)
    if type(wanted) == "string" and font.styles[wanted] then return wanted end
    if type(wanted) == "string" and (wanted:lower():find("bold") or wanted:lower():find("black")) then
        order = BOLD_STYLES
    end
    for _, style in ipairs(order) do
        if font.styles[style] then return style end
    end
    return next(font.styles)
end

local function first_installed(names, installed)
    for _, name in ipairs(names) do
        local font = installed[name:lower()]
        if font then return font end
    end
    return nil
end

-- The family for a script, or nil when none is installed.
local function family_for(script, needs, installed)
    local by_platform = M.CANDIDATES[script]
    if not by_platform then return nil end
    local own = rawget(_G, "AUTOSUBS_PLATFORM") or "OSX"
    local names, incomplete = {}, {}
    local function add(list)
        for _, name in ipairs(list or {}) do
            local lacks = LACKS[name:lower()]
            local gaps = lacks and (needs.latin or (needs.signs and lacks == "signs"))
            table.insert(gaps and incomplete or names, name)
        end
    end
    add(by_platform[own])
    for _, platform in ipairs(PLATFORMS) do
        if platform ~= own then add(by_platform[platform]) end
    end
    return first_installed(names, installed) or first_installed(incomplete, installed)
end

-- A stand-in for a font the preset names but this computer doesn't have.
local function find_substitute(name, installed)
    local key = name:lower()
    local names = M.FONT_SUBSTITUTES[key]
    if not names then
        local base = key
        for _, word in ipairs({ "bold", "italic", "oblique", "light", "medium", "regular", "condensed" }) do
            base = base:gsub("%s*" .. word .. "$", "")
        end
        names = M.FONT_SUBSTITUTES[base]
    end
    return names and first_installed(names, installed) or nil
end

-- ---------------------------------------------------------------------------
-- Decisions for one transcript
-- ---------------------------------------------------------------------------

local Plan = {}
Plan.__index = Plan

local function top_script(counts)
    local best, most = nil, 0
    for script, count in pairs(counts) do
        if count > most or (count == most and best and script < best) then best, most = script, count end
    end
    return best, most
end

-- Move the shared Han count to the script it belongs to here.
local function settle_han(counts, script)
    local out = {}
    for name, count in pairs(counts) do
        local key = name == "han" and script or name
        out[key] = (out[key] or 0) + count
    end
    return out
end

--[[
    Decide the fonts of a transcript.

    segments - { { text }, ... }
    settings - the preset's macro inputs, may be nil
    language - the transcript's language, a hint for Han characters
    animated - true for the bundled macro, whose font comes from `settings`
]]
function M.plan(segments, settings, language, animated)
    return setmetatable({
        segments = segments or {}, settings = settings, language = language,
        animated = animated == true, installed = M.get_installed_fonts(),
        profiles = {}, families = {}, used = {},
    }, Plan)
end

-- What the transcript needs when its captions are on `name`. nil when that font
-- can stay whatever the text is.
function Plan:profile(name)
    local key = name:lower()
    if self.profiles[key] ~= nil then return self.profiles[key] or nil end
    self.profiles[key] = false

    local known = KNOWN_FONTS[key]
    local present = self.installed[key] ~= nil
    -- Without a font list nothing can be said about a font we don't know.
    if not known and (present or next(self.installed) == nil) then return nil end

    local profile = { bold = key == M.DEFAULT_FONT:lower(), instead = known and known.instead or {} }
    if present or (known and next(self.installed) == nil) then
        profile.covers = function(cp) return in_ranges(cp, known) or in_ranges(cp, SIGNS) end
    else
        -- The stand-ins all have the European alphabets.
        profile.substitute = find_substitute(name, self.installed)
            or first_installed(M.CANDIDATES.latin.OSX, self.installed)
            or first_installed(M.CANDIDATES.latin.Windows, self.installed)
            or first_installed(M.CANDIDATES.latin.Linux, self.installed)
        profile.covers = function(cp) return cp < 0x530 or (cp >= 0x1E00 and cp < 0x2060) or in_ranges(cp, SIGNS) end
        if not profile.substitute then self:note("font_substitute", name, nil) end
    end

    local characters, captions, with_text = {}, {}, 0
    for _, segment in ipairs(self.segments) do
        local counts, has_latin, has_signs = M.missing_scripts(segment.text, profile.covers)
        profile.latin, profile.signs = profile.latin or has_latin, profile.signs or has_signs
        with_text = with_text + 1
        for script, count in pairs(counts) do
            characters[script] = (characters[script] or 0) + count
            captions[script] = (captions[script] or 0) + 1
        end
    end
    profile.han = han_script(characters, self.language) or "chinese_sc"
    -- Every caption gets the new font when most need it. One Czech name in a
    -- Spanish transcript, or a few Japanese lines, only change their own.
    local script, count = top_script(settle_han(captions, profile.han))
    if script and count >= with_text * (EUROPEAN_SCRIPTS[script] and 0.1 or 0.5) then
        profile.main = script
    end
    self.profiles[key] = profile
    return profile
end

-- A new font for a text that is on `current`, or nil to leave it: { Font, Style }.
function Plan:pick(text, current, current_style, language)
    current = type(current) == "string" and current ~= "" and current or M.DEFAULT_FONT
    local profile = self:profile(current)
    if not profile then return nil end

    local counts = M.missing_scripts(text, profile.covers)
    local script = top_script(settle_han(counts, han_script(counts, language) or profile.han)) or profile.main
    local font
    if script then
        local key = current:lower() .. "/" .. script
        if self.families[key] == nil then
            self.families[key] = EUROPEAN_SCRIPTS[script] and first_installed(profile.instead, self.installed)
                or family_for(script, profile, self.installed) or false
        end
        font = self.families[key] or nil
        self:note(script, current, font)
    end
    if not font and profile.substitute then
        font = profile.substitute
        self:note("font_substitute", current, font)
    end
    if not font then return nil end
    return {
        Font = font.canonical,
        Style = pick_style(font, not profile.bold and current_style or nil, profile.bold and BOLD_STYLES or PLAIN_STYLES),
    }
end

function Plan:note(script, from, font)
    local entry = self.used[script] or { count = 0 }
    entry.count, entry.from, entry.font = entry.count + 1, from, font
    self.used[script] = entry
end

-- Forget what was changed so far, after writing captions that will be written again.
function Plan:start_count()
    self.used = {}
end

-- Macro inputs for one caption: the preset's own, with another font if needed.
function Plan:settings_for(text, language)
    if not self.animated then return self.settings end
    local settings = self.settings or {}
    local font = self:pick(text, settings.Font, settings.Style, language)
    if not font then return self.settings end
    local copy = {}
    for key, value in pairs(settings) do copy[key] = value end
    copy.Font, copy.Style = font.Font, font.Style or copy.Style
    return copy
end

-- What was changed, for the app to tell the user, or nil. `to` is missing when
-- no installed font has the script.
function Plan:swap()
    local best
    for script, entry in pairs(self.used) do
        if not best or entry.count > best.count or (entry.count == best.count and script < best.script) then
            best = { script = script, count = entry.count, from = entry.from, font = entry.font }
        end
    end
    if not best then return nil end
    return {
        from = best.from,
        to = best.font and best.font.canonical or nil,
        language = self.language or "",
        script = best.script,
        captions = best.count,
        missing = best.font == nil,
    }
end

return M
