-- Ikemen GO v1.0.0 menu interfaces
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/external/script/main.lua
local function wrapLabel(sprite, name, width)
    name = name:gsub('\n', '')
    local line, lines = '', {}
    for glyph in name:gmatch('[%z\1-\127\194-\244][\128-\191]*') do
        if textImgGetTextWidth(sprite, line .. glyph) > (width or 920) then
            table.insert(lines, line)
            line = ''
        end
        line = line .. glyph
    end
    table.insert(lines, line)
    return table.concat(lines, '\n'), #lines
end

-- Use each player's own command guide on the selection screen.
local guideFont = fontNew('font/zh-guide.def', 21)
local panels = {}
for side = 1, 2 do
    local x = 16 + (side - 1) * 632
    local label = textImgNew()
    textImgSetFont(label, guideFont)
    textImgSetLocalcoord(label, 1280, 720)
    textImgSetScale(label, 1, 1)
    textImgSetWindow(label, x + 8, 437, x + 608, 712)
    textImgSetAlign(label, 1)
    textImgSetPos(label, x + 12, 461)
    textImgSetColor(label, 255, 255, 255)
    panels[side] = {label = label, cache = {}}
    motif.select_info['p' .. side].name.num = 0
end

local function guideLines(panel, side, name)
    local lines = {}
    name = name:gsub('\\n', '\n'):gsub('｜', '\n', 1):gsub('（P1面右、P2面左）', '')
    for line in name:gmatch('[^\r\n]+') do
        local owner = line:match('^P([12])：') or line:match('^P([12]):')
        if not owner or tonumber(owner) == side then
            line = line:gsub('^P[12]：', ''):gsub('^P[12]:', '')
            local wrapped = wrapLabel(panel.label, line, #lines == 0 and 466 or 574)
            for part in wrapped:gmatch('[^\n]+') do
                table.insert(lines, part)
            end
        end
    end
    local count = math.max(1, math.ceil((#lines - 1) / 11))
    local pages = {}
    for page = 1, count do
        local first = 2 + (page - 1) * 11
        local suffix = count > 1 and ('  %d/%d'):format(page, count) or ''
        local title = ('P%d%s  %s'):format(side, suffix, lines[1] or '')
        pages[page] = title .. '\n' .. table.concat(lines, '\n', first, math.min(first + 10, #lines))
    end
    return pages
end

local shadowOffsets = {{-1,0},{1,0},{0,-1},{0,1},{1,2}}

local function drawGuide(panel, side, name)
    if name ~= panel.name then
        panel.name, panel.page, panel.ticks = name, 1, 0
        if name ~= '' then
            local pages = panel.cache[name]
            if not pages then
                pages = guideLines(panel, side, name)
                panel.cache[name] = pages
            end
            panel.pages = pages
            textImgSetText(panel.label, pages[1])
        end
    end
    if name == '' then return end
    if #panel.pages > 1 then
        panel.ticks = panel.ticks + 1
        if panel.ticks >= 480 then
            panel.page, panel.ticks = panel.page % #panel.pages + 1, 0
            textImgSetText(panel.label, panel.pages[panel.page])
        end
    end
    local x = 28 + (side - 1) * 632
    textImgSetColor(panel.label, 24, 12, 30)
    for _, offset in ipairs(shadowOffsets) do
        textImgSetPos(panel.label, x + offset[1], 461 + offset[2])
        textImgDraw(panel.label)
    end
    textImgSetColor(panel.label, 255, 255, 255)
    textImgSetPos(panel.label, x, 461)
    textImgDraw(panel.label)
end

hook.add('start.f_selectScreen', 'character_guides', function()
    for side, panel in ipairs(panels) do
        local selected = start.p[side].t_selTemp
        local member = selected[#selected]
        drawGuide(panel, side, member and start.f_getName(member.ref, side) or '')
    end
end)
