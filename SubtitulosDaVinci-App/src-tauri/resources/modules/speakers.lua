-- Which speaker settings a caption gets. The app sends `speakers` as a list and
-- each caption with the raw id the diarizer gave it.
local M = {}

local function normalize(id)
    if id == nil then return nil end
    local text = tostring(id):match("^%s*(.-)%s*$")
    if text == "" or text == "?" then return nil end
    local without_prefix = text:match("^Speaker%s+(.+)$")
    return without_prefix and without_prefix:match("^%s*(.-)%s*$") or text
end

-- The app lists speaker N at position N - base, where base is 0 when some
-- caption uses id "0" and 1 otherwise. Follow that numbering whenever every id
-- fits it, so reassigning one caption's speaker cannot change which settings
-- the other captions get.
local function numeric_index(subtitles, count)
    if count < 1 then return nil end
    local ids, base = {}, 1
    for _, subtitle in ipairs(subtitles) do
        local id = normalize(subtitle.speaker_id)
        if id then
            local n = id:match("^%d+$") and tonumber(id)
            if not n then return nil end
            if n == 0 then base = 0 end
            ids[id] = n
        end
    end
    local index_by_id = {}
    for id, n in pairs(ids) do
        local index = n - base + 1
        if index < 1 or index > count then return nil end
        index_by_id[id] = index
    end
    return index_by_id
end

-- Speaker id -> position in `speakers`: by number where that works, otherwise in
-- order of first appearance.
function M.index(subtitles, count)
    subtitles = subtitles or {}
    local numeric = numeric_index(subtitles, count or 0)
    if numeric then return numeric end
    local index_by_id, next_index = {}, 1
    for _, subtitle in ipairs(subtitles) do
        local id = normalize(subtitle.speaker_id)
        if id and index_by_id[id] == nil then
            index_by_id[id] = next_index
            next_index = next_index + 1
        end
    end
    return index_by_id
end

function M.find(speakers, id, index_by_id)
    local normalized = normalize(id)
    if normalized == nil or type(speakers) ~= "table" then return nil end
    local index = index_by_id and index_by_id[normalized]
    if index and speakers[index] ~= nil then
        return speakers[index]
    end
    -- Documents from before the app aggregated speakers.
    local n = tonumber(normalized)
    if n == nil then return nil end
    return speakers[n + 1] or speakers[n]
end

return M
