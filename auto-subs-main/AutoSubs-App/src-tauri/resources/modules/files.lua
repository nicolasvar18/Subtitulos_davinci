-- Text files for every Resolve version.
--
-- Up to 21.0 the script state has `io`. The 21.1 sandbox removed it, and there
-- fu:OpenFile is the one way left: ReadLine returns at most 65535 bytes of a
-- line, WriteLine takes any string, and Write silently ignores strings. It is
-- also tried when `io` can't open a file, since on Windows `io` only takes paths
-- in the system code page.
--
---@diagnostic disable: undefined-global
local M = {}

local function native_io()
    local lib = rawget(_G, "io")
    return type(lib) == "table" and type(lib.open) == "function" and lib or nil
end

local function native_os(name)
    local lib = rawget(_G, "os")
    local fn = type(lib) == "table" and lib[name]
    return type(fn) == "function" and fn or nil
end

local function fusion_object()
    return AutoSubs_require("resolve_env").get_fusion()
end

function M.exists(path)
    return bmd.fileexists(path) == true
end

-- The whole file as a string, or nil plus the reason.
function M.read(path)
    local lib = native_io()
    local file = lib and lib.open(path, "rb")
    if not file then return AutoSubs_read_text(path) end
    local text = file:read("*a")
    file:close()
    return text
end

-- Write next to the target and rename, so the file appears complete or not at
-- all. nil when `io` can't open the path.
local function write_with_io(lib, path, text)
    local rename, remove = native_os("rename"), native_os("remove")
    local target = rename and (path .. ".tmp") or path
    local file = lib.open(target, "wb")
    if not file then return nil end
    local wrote, err = file:write(text)
    file:close()
    if not wrote or target == path then return wrote and true or false, err end
    local ok
    ok, err = rename(target, path)
    if not ok and remove then
        -- Windows refuses to rename over an existing file.
        remove(path)
        ok, err = rename(target, path)
    end
    return ok and true or false, err
end

-- Replace a file's content; true, or nil/false plus the reason. `text` must end in
-- a line break and hold no line longer than ReadLine can return. Without `io` a
-- reader can catch the file half-written, so whoever reads it checks its length.
function M.write(path, text)
    local lib = native_io()
    if lib then
        local ok, err = write_with_io(lib, path, text)
        if ok ~= nil then return ok, err end
    end

    local fu = fusion_object()
    if not fu or type(fu.OpenFile) ~= "function" then
        return nil, "fu:OpenFile is not available"
    end
    -- FILE_MODE_WRITE is documented but no longer defined; its value is 2.
    local file = fu:OpenFile(path, rawget(_G, "FILE_MODE_WRITE") or 2)
    if not file then
        return nil, "could not open " .. path
    end
    for line in text:gmatch("([^\n]*)\n") do
        file:WriteLine(line)
    end
    file:Close()
    return true
end

-- Best effort: the sandbox may not offer a way to delete files. The desktop app
-- cleans up what is left.
function M.remove(path)
    local remove = native_os("remove")
    if not remove then return false end
    return remove(path) == true
end

return M
