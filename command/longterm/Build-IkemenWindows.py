"""Apply native Windows settings to an existing Ikemen GO 1.0.0 bundle."""
import os
import json
import zipfile
from pathlib import Path
import re
import shutil
import sys
import subprocess

source = Path(sys.argv[1])
dest = Path(os.environ["CODEXMAX_RELEASE_DIR"])
with zipfile.ZipFile(source / "analysis/ikemen-go-v1.0.0/Ikemen_GO-v1.0.0-windows.zip") as archive:
    archive.extractall(dest)
for manifest in ("overlays-full.json", "overlays-full-r2.json"):
    for directory in json.loads((source / "ikemen-migration" / manifest).read_text(encoding="utf-8-sig")):
        shutil.copytree(directory, dest, dirs_exist_ok=True)
shutil.copytree(sys.argv[3], dest / "save", dirs_exist_ok=True)
for overlay in sys.argv[6:]:
    shutil.copytree(overlay, dest, dirs_exist_ok=True)


def settings(path, sections):
    text = path.read_text(encoding="utf-8-sig")
    for section, changes in sections.items():
        header = re.search(r"(?im)^\[" + re.escape(section) + r"\].*$", text)
        start = header.end()
        end = text.find("\n[", start)
        if end < 0:
            end = len(text)
        block = text[start:end]
        for key, value in changes.items():
            pattern = r"(?im)^(" + re.escape(key) + r"[ \t]*=[ \t]*)[^;\n]*"
            block, count = re.subn(pattern, lambda match: match[1] + value, block)
            if count != 1:
                raise ValueError(f"{section} {key} matched {count} entries")
        text = text[:start] + block + text[end:]
    path.write_text(text, encoding="utf-8")


# Ikemen GO SDL key names follow upstream src/input_sdl.go.
keys = "up down left right a b c x y z start".split()
settings(dest / "save/config.ini", {
    "Config": {"WindowTitle": "Touhu Vore", "Language": "zh", "VsScreenLoading": "1"},
    "Keys_P1": dict(zip(keys, "w s a d j k l u i o p".split()), w="e"),
    "Keys_P2": dict(zip(keys, "UP DOWN LEFT RIGHT KP_1 KP_2 KP_3 KP_4 KP_5 KP_6 KP_7".split()), d="KP_8", w="KP_9"),
})
sdl = Path(sys.argv[2])
shutil.copy2(sdl / "build/SDL2.dll", dest / "lib/SDL2.dll")
shutil.copy2(sdl / "SDL2-2.32.10/LICENSE.txt", dest / "lib/SDL2-LICENSE.txt")
font = dest / "font/zh-character-name.def"
font.with_name("zh-guide.def").write_text(
    font.read_text(encoding="utf-8").replace("18,18", "21,21"), encoding="utf-8")
system = dest / "data/big/system.def"
settings(system, {
    "Select Info": {"rows": "8", "columns": "12", "pos": "365,60",
                    "showemptyboxes": "0", "p2.cursor.startcell": "0,11",
                    "stage.pos": "1040,47"},
})
theme = system.read_text(encoding="utf-8")
theme = theme.replace("[Title Info]", """[Title Info]
menu.boxbg.visible = 0
menu.boxbg.col = 24, 15, 35
menu.boxbg.alpha = 218, 37""", 1)
theme = theme.replace("[Select Info]", """[Select Info]
title.arcade.text = 单人闯关
title.teamarcade.text = 组队闯关
title.teamcoop.text = 合作闯关
title.versus.text = 玩家对战
title.teamversus.text = 组队对战
title.versuscoop.text = 合作对战
title.training.text = 练习模式
title.survival.text = 生存模式
title.survivalcoop.text = 合作生存
title.watch.text = 观战模式
stage.random.text = 随机场景  按攻击键确认
stage.text = 场景 %i  %s  按攻击键确认""", 1)
theme = theme.replace("[VS Screen]", """[SelectBG Left Guide]
type = normal
spriteno = 905,0
start = -624,437
mask = 0

[SelectBG Right Guide]
type = normal
spriteno = 905,1
start = 8,437
mask = 0

[VS Screen]
loading.font = 7,0,0,255,255,255
loading.offset = 640,696
loading.text = "正在载入对战…"
loading.done.font = 7,0,0,255,255,255
loading.done.offset = 640,696
loading.done.text = "准备就绪"
loading.wait.font = 7,0,0,255,255,255
loading.wait.offset = 640,368
loading.wait.text = "正在载入对战…"
p1.name.num = 0
p2.name.num = 0""", 1)
system.write_text(theme, encoding="utf-8")
layout = r'''
-- Ikemen GO v1.0.0 menu interfaces
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/external/script/main.lua
local menu = motif[main.group].menu
local item = menu.item
local labels = {item, item.active, item.selected, item.selected.active}
local regular = fontNew('font/zh-ui-small.def', 36)
local large = fontNew('font/zh-ui-large.def', 48)
local original = {spacing = item.spacing[2], count = menu.window.visibleitems,
    cursor = menu.boxcursor.coords, margins = menu.window.margins.y}
local current
local draw = main.f_menuCommonDraw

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

local function layout(rows, preview)
    local height = 1
    for _, style in ipairs(labels) do
        textImgSetFont(style.TextSpriteData, preview and large or regular)
    end
    if preview then
        for _, row in ipairs(rows) do
            local name, lines = wrapLabel(item.TextSpriteData, row.displayname)
            row.displayname = name
            height = math.max(height, lines)
        end
    end
    local step = 60 + (height - 1) * 49
    item.spacing[2] = preview and step or original.spacing
    menu.window.visibleitems = preview and math.floor(590 / step) or original.count
    menu.window.margins.y = preview and {44, step - 44} or original.margins
    menu.boxcursor.coords = preview and {-485, -44, 485, step - 45} or original.cursor
    menu.boxbg.visible = preview
    local w = main.f_menuWindow(menu)
    for _, style in ipairs(labels) do
        textImgSetWindow(style.TextSpriteData, w[1], w[2], w[3], w[4])
    end
end

function main.f_menuCommonDraw(rows, index, cursor, scroll, section, bg, skip, opts)
    if section.menu == menu then
        local preview = rows[1] ~= nil and rows[1].itemname:match('^mvp[as]%d+$') ~= nil
        if current ~= rows then
            layout(rows, preview)
            current = rows
        end
        if preview then opts = {offx = 640 - menu.pos[1]} end
    end
    return draw(rows, index, cursor, scroll, section, bg, skip, opts)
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
    panels[side] = {label = label}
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
    panel.lines, panel.page, panel.ticks = lines, 1, 0
end

hook.add('start.f_selectScreen', 'character_guides', function()
    for side, panel in ipairs(panels) do
        local selected = start.p[side].t_selTemp
        local member = selected[#selected]
        local name = member and start.f_getName(member.ref, side) or ''
        if name ~= '' then
            if panel.name ~= name then guideLines(panel, side, name) end
            local lines = panel.lines
            local pages = math.max(1, math.ceil((#lines - 1) / 11))
            if pages > 1 then
                panel.ticks = panel.ticks + 1
                if panel.ticks >= 480 then
                    panel.page, panel.ticks = panel.page % pages + 1, 0
                end
            end
            local first = 2 + (panel.page - 1) * 11
            local page = pages > 1 and ('  %d/%d'):format(panel.page, pages) or ''
            local title = ('P%d%s  %s'):format(side, page, lines[1])
            local text = title .. '\n' .. table.concat(lines, '\n', first, math.min(first + 10, #lines))
            local x = 28 + (side - 1) * 632
            textImgSetText(panel.label, text)
            textImgSetColor(panel.label, 24, 12, 30)
            for _, offset in ipairs({{-1,0},{1,0},{0,-1},{0,1},{1,2}}) do
                textImgSetPos(panel.label, x + offset[1], 461 + offset[2])
                textImgDraw(panel.label)
            end
            textImgSetColor(panel.label, 255, 255, 255)
            textImgSetPos(panel.label, x, 461)
            textImgDraw(panel.label)
        end
        panel.name = name
    end
end)

'''
module = dest / "external/mods/mvp_showcase.lua"
source_lua = module.read_text(encoding="utf-8")
source_lua = source_lua.replace("local byCell = {}", "local byCell, names = {}, {}")
source_lua = source_lua.replace("byCell[entry.oldCell] = normalizedDef(entry.def)",
    "byCell[entry.oldCell] = normalizedDef(entry.def)\n        names[entry.oldCell] = entry.label")
source_lua = source_lua.replace("actor.ref = path and refs[path] or nil",
    "actor.ref = path and refs[path] or nil\n        actor.name = names[actor.cell] or actor.name")
module.write_text(source_lua + layout, encoding="utf-8")

subprocess.run([sys.argv[4], dest / "data/big/touhu-vore-fullheight.sff"], check=True)
for script in ("Label-IkemenRoster.py", "Localize-IkemenSettings.py"):
    subprocess.run([sys.executable, Path(__file__).with_name(script), dest], check=True)
subprocess.run([Path(sys.argv[4]).with_name("split-portraits.exe"), sys.argv[5]], check=True)
subprocess.run([sys.executable, Path(__file__).with_name("Install-IkemenPortraits.py"), dest, sys.argv[5]], check=True)
