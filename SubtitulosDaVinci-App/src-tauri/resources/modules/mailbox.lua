-- File mailbox between the desktop app and this script. The other side is
-- resolve_bridge.rs.
--
--   request.json   app -> script   one request at a time, written atomically
--   ack.json       script -> app   "I have it", then progress while it runs
--   response.json  script -> app   the result
--   cancel-<id>    app -> script   stop the request that is running
--
-- request.json and response.json hold a JSON header on the first line and the
-- JSON body on the lines after it. The body is cut anywhere, so that no line
-- reaches the 65535 bytes ReadLine returns on Resolve 21.1.2, and `bytes` in the
-- header tells whether all of it arrived. Everything is plain ASCII: the app
-- escapes non-ASCII text as \uXXXX, and this side writes each byte it can't name
-- as a \uE0xx marker (Resolve returns ANSI code page strings on Windows).
--
-- Nothing in the mailbox is trusted or run as code. A file that is not for this
-- protocol, was handled already or whose timeout passed is dropped.
--
---@diagnostic disable: undefined-global
local files = SDV_require("files")

local M = {}

M.PROTOCOL = 2

local LINE_BYTES = 32 * 1024
local MAX_BODY_BYTES = 64 * 1024 * 1024
-- A file that can't be read may be mid-write; after this many tries it is junk.
local MAX_BAD_READS = 5

local Box = {}
Box.__index = Box

-- `json` is dkjson, `fusion` is only used when a reply file can't be written.
function M.open(dir, json, fusion)
    local sep = SDV_SEP or "/"
    if dir:sub(-1) ~= sep then dir = dir .. sep end
    return setmetatable({
        json = json,
        fusion = fusion,
        dir = dir,
        request_path = dir .. "request.json",
        ack_path = dir .. "ack.json",
        response_path = dir .. "response.json",
        bad_reads = 0,
        seq = 0,
        beat = 0,
    }, Box)
end

local function is_id(value)
    return type(value) == "string" and #value <= 32 and value:match("^%d+$") ~= nil
end

local function is_positive(value)
    return type(value) == "number" and value > 0 and value < math.huge
end

local function encode_message(json, header, body)
    header.protocol = M.PROTOCOL
    header.bytes = #body
    local lines = { json.encode(header) }
    for from = 1, #body, LINE_BYTES do
        lines[#lines + 1] = body:sub(from, from + LINE_BYTES - 1)
    end
    return table.concat(lines, "\n") .. "\n"
end

-- Header table and body of a message file, or nil plus the reason.
local function decode_message(json, text)
    local first, rest = text:match("^([^\r\n]*)\r?\n(.*)$")
    if not first then return nil, "no header line" end
    local header = json.decode(first, 1, nil)
    if type(header) ~= "table" then return nil, "the header is not JSON" end
    return header, (rest:gsub("[\r\n]+", ""))
end

M.encode_message = encode_message
M.decode_message = decode_message

function Box:drop_request()
    self.bad_reads = 0
    files.remove(self.request_path)
end

--[[
    The next request, or nil when there is none to handle.

    A valid one comes back as { id, data }. One that can't be served but whose
    sender is waiting comes back as { id, error = { code, message, detail } }.
]]
function Box:take()
    if not files.exists(self.request_path) then
        self.bad_reads = 0
        return nil
    end
    local text = files.read(self.request_path)
    local header, body
    if type(text) == "string" and #text <= MAX_BODY_BYTES then
        header, body = decode_message(self.json, text)
    end
    if not header or not is_id(header.id)
        or (header.protocol == M.PROTOCOL and header.bytes ~= #body) then
        self.bad_reads = self.bad_reads + 1
        if self.bad_reads >= MAX_BAD_READS then
            print("[SubtitulosDaVinci Server] Dropping an unreadable request file")
            self:drop_request()
        end
        return nil
    end

    local id = header.id
    if id == rawget(_G, "SDV_LAST_REQUEST_ID") then
        self:drop_request()
        return nil
    end
    -- Kept in a global so a hot reload doesn't run the same request again.
    _G.SDV_LAST_REQUEST_ID = id
    self:drop_request()

    if header.protocol ~= M.PROTOCOL then
        return { id = id, error = {
            code = "bridge_protocol",
            message = "The SubtitulosDaVinci script in Resolve and the app are different versions",
            detail = "the script speaks protocol " .. M.PROTOCOL .. ", the app sent "
                .. tostring(header.protocol),
        } }
    end
    -- The app stopped waiting. Running it now would, for example, add the same
    -- captions twice after a retry. os.time() has whole seconds, rounded down.
    if not is_positive(header.created) or not is_positive(header.timeoutSecs)
        or os.time() * 1000 > header.created + header.timeoutSecs * 1000 then
        print("[SubtitulosDaVinci Server] Ignoring expired request " .. id)
        return nil
    end

    local data = self.json.decode(body, 1, nil)
    if type(data) ~= "table" or type(data.func) ~= "string" then
        return { id = id, error = {
            code = "bridge_protocol",
            message = "The app sent a request the script could not read",
            detail = "the body is not a JSON object with a func",
        } }
    end
    return { id = id, data = data }
end

local function base64(text)
    return SDV_base64(text)
end

-- Write a reply file, or put the message in Fusion.prefs when that fails: the
-- app looks there too, only less often.
function Box:write(path, pref, text)
    for _ = 1, 5 do
        local ok, done = pcall(files.write, path, text)
        if ok and done then return true end
        bmd.wait(0.05)
    end
    local fu = self.fusion
    print("[SubtitulosDaVinci Server] Could not write " .. path .. ", replying through Fusion.prefs")
    return (pcall(function()
        fu:SetPrefs("Global.SubtitulosDaVinciBridge." .. pref, base64(text))
        if type(fu.SavePrefs) == "function" then
            fu:SavePrefs()
        else
            -- Writes Fusion.prefs to disk as a side effect.
            fu:SetData("SubtitulosDaVinciBridge.Flush", tostring(os.time()))
        end
    end))
end

function Box:write_ack(id, stage, done, total)
    self.seq = self.seq + 1
    self.beat = os.time()
    local text = self.json.encode({
        protocol = M.PROTOCOL, id = id, seq = self.seq,
        stage = stage, done = done, total = total,
    }) .. "\n"
    return self:write(self.ack_path, "Ack", text)
end

function Box:ack(id)
    self.seq = 0
    return self:write_ack(id)
end

-- Tell the app the request is still being worked on. At most one write a second,
-- so callers can report every caption.
function Box:progress(id, stage, done, total)
    if os.time() == self.beat then return end
    self:write_ack(id, stage, done, total)
end

function Box:cancelled(id)
    return files.exists(self.dir .. "cancel-" .. id)
end

local function to_ascii(body)
    return (body:gsub("[\128-\255]", function(c)
        return string.format("\\u%04x", 0xE000 + c:byte())
    end))
end

-- `ok` tells whether the function ran at all; its own errors are in the body.
function Box:respond(id, ok, body)
    return self:write(self.response_path, "Response",
        encode_message(self.json, { id = id, ok = ok }, to_ascii(body)))
end

return M
