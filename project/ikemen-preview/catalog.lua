-- Ikemen GO v1.0.0 embedded preview for the existing MVP3 catalogue.
-- The menu and per-match hooks use the engine's bundled Lua interfaces.
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/external/script/main.lua
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/external/script/start.lua

local function parseCatalog(data)
    local position = 1
    local function bytes(count)
        local last = position + count - 1
        if last > #data then error('MVP catalogue is truncated') end
        local value = data:sub(position, last)
        position = last + 1
        return value
    end
    local function u16()
        local a, b = bytes(2):byte(1, 2)
        return a + b * 256
    end
    local function i32()
        local a, b, c, d = bytes(4):byte(1, 4)
        local value = a + b * 256 + c * 65536 + d * 16777216
        if value >= 2147483648 then value = value - 4294967296 end
        return value
    end
    local function name()
        return bytes(u16())
    end
    if bytes(4) ~= 'MVP3' then error('MVP3 catalogue required') end
    local columns, rows, actorCount, stageCount = u16(), u16(), u16(), u16()
    if columns == 0 or rows == 0 then error('MVP catalogue has no selection grid') end
    local actors = {}
    for _ = 1, actorCount do
        local actor = {name = name(), cell = u16(), skills = {}}
        bytes(8) -- local width and walk speed are not needed by native training
        actor.attackState = i32()
        for _ = 1, u16() do
            local skill = {name = name(), state = i32()}
            skill.followup = i32()
            skill.followupFrom = i32()
            skill.followupTick = i32()
            skill.followupInput = u16()
            skill.counter = u16() ~= 0
            skill.posture = u16()
            table.insert(actor.skills, skill)
        end
        table.insert(actors, actor)
    end
    for _ = 1, stageCount do
        name()
        u16()
        bytes(8)
    end
    return actors
end

local function normalizedDef(path)
    return path:gsub('\\', '/'):gsub('^%./', ''):gsub('^chars/', ''):lower()
end

local function readPreviewEntries()
    local data = main.f_fileRead('data/mugen-showcase.bin', 'rb', true)
    if not data then return nil, 'missing data/mugen-showcase.bin' end
    local ok, actors = pcall(parseCatalog, data)
    if not ok then return nil, tostring(actors) end
    local mapOk, mapping = pcall(jsonDecode, 'data/mugen-ikemen-map.json')
    if not mapOk then return nil, tostring(mapping) end
    if type(mapping) ~= 'table' or type(mapping.actors) ~= 'table' then
        return nil, 'invalid data/mugen-ikemen-map.json'
    end
    local byCell = {}
    for _, entry in ipairs(mapping.actors) do
        byCell[entry.oldCell] = entry
    end
    local refs = {}
    for _, character in ipairs(main.t_selChars) do
        if character.playable and type(character.char) == 'string' and character.char_ref ~= nil then
            refs[normalizedDef(character.char)] = character.char_ref
        end
    end
    local available = {}
    for _, actor in ipairs(actors) do
        local entry = byCell[actor.cell]
        if entry then
            actor.def = entry.def
            actor.ref = refs[normalizedDef(entry.def)]
            actor.name = entry.label
        end
        if actor.ref ~= nil and #actor.skills > 0 then
            table.insert(available, actor)
        end
    end
    if #available == 0 then return nil, 'no catalogue characters match the native select.def' end
    return available
end
