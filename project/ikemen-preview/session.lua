-- In-window preview for Ikemen GO 1.0.0. The match and the loading screen
-- share a single toolbar. No character state is changed in normal matches.
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/external/script/main.lua
local activePreview
local titleMenu = motif[main.group].menu
local titleFont = fontNew('font/zh-ui-small.def', 36)
local item = titleMenu.item
for _, style in ipairs({item, item.active, item.selected, item.selected.active}) do
    textImgSetFont(style.TextSpriteData, titleFont)
end

local function readStages()
    local stages = {}
    for _, ref in ipairs(main.t_selectableStages) do
        local stage = main.t_selStages[ref]
        stages[#stages + 1] = {name = stage.name, ref = ref}
    end
    return stages
end

local function previewFrame(p)
    local action = previewToolbar(p)
    if not action and not p.loading and p.followups then
        local key = tonumber(getKey())
        if key and key >= 2 and key <= 9 and p.followups[key-1] then
            resetKey()
            p.followupIndex, action = key-1, 'followup'
            p.ui.toolbar.page = 'toolbar'
        end
    end
    -- The toolbar owns Escape even when it just closed an open picker.
    esc(false)
    if action == 'exit' or action == 'reload' then
        p.transition = action
        p.queued = false
        if p.loading then
            loadCancel()
        else
            endMatch()
        end
    elseif p.loading then
        if action == 'play' then
            p.queued = true
            p.status = '已预约播放，载入完成后自动开始'
        end
    else
        if p.queued and roundState() == 2 then
            action, p.queued = 'play', false
        end
        previewPlayback(p, action)
    end
end

hook.add('loop#mvp_preview', 'embedded_preview', function()
    local p = activePreview
    if p and not p.transition then previewFrame(p) end
end)

local function loadPair(p)
    p.transition, p.playback, p.followupReady = nil, nil, false
    p.followups, p.followupIndex = {}, nil
    p.loading, p.status = true, '正在载入角色和地图'
    clearSelected()
    setGameMode('mvp_preview')
    setMatchNo(1)
    setRoundTime(-1)
    selectStage(p.stages[p.stage].ref)
    for side = 1, 2 do
        setTeamMode(side, 0, 1)
        setMatchWins(side, 1)
        setCom(side, 0)
    end
    local params = 'pausemenu=true, vsscreen=false, victoryscreen=false, winscreen=false, continue=false'
    local background = gameOption('Config.VsScreenLoading')
    if background then loadStart(params) end
    selectChar(1, p.actors[p.left].ref, 1)
    selectChar(2, p.actors[p.right].ref, p.left == p.right and 2 or 1)
    if not background then loadStart(params) end
    local bg = motif[main.background]
    while loading() do
        clearColor(bg.bgclearcolor[1], bg.bgclearcolor[2], bg.bgclearcolor[3])
        bgDraw(bg.BGDef, 0)
        previewFrame(p)
        refresh()
        if p.transition then return end
    end
    p.loading, p.status = false, '准备中'
    game()
end

local function openPreview()
    local actors, err = readPreviewEntries()
    if not actors then error(err) end
    local stages = readStages()
    if #stages == 0 then error('预览没有可用地图') end
    local p = {actors = actors, stages = stages, left = 1, right = 1,
        skill = 1, stage = 1, queued = false}
    for i, actor in ipairs(actors) do
        if actor.cell == 56 then p.right = i end
    end
    activePreview = p
    local escMenu = gameOption('Config.EscOpensMenu')
    -- Route the two keyboards to UI-only slots; the actors receive the
    -- preview's explicit directional and follow-up commands.
    if gameOption('Config.Players') >= 4 then
        remapInput(1, 3)
        remapInput(2, 4)
        remapInput(3, 1)
        remapInput(4, 2)
    end
    -- Match Lua paints once per simulation tick. Keep the toolbar present
    -- on every preview frame, without changing normal match rendering.
    local rate = gameOption('Video.Framerate')
    modifyGameOption('Video.Framerate', 60 + gameOption('Options.GameSpeed') * gameOption('Options.GameSpeedStep'))
    setMotifElements({menu = false, dialogue = false, challenger = false,
        victoryscreen = false, winscreen = false, continuescreen = false})
    stopBgm()
    resetKey()
    esc(false)
    repeat
        loadPair(p)
    until p.transition ~= 'reload' or shutdown()
    activePreview = nil
    clearSelected()
    resetRemapInput()
    setMotifElements({menu = main.motif.menu})
    modifyGameOption('Config.EscOpensMenu', escMenu)
    modifyGameOption('Video.Framerate', rate)
    if shutdown() then return end
    resetKey()
    esc(false)
    bgReset(motif[main.background].BGDef)
    playBgm({source = 'motif.title', interrupt = true})
    fadeInInit(motif[main.group].fadein.FadeData)
end

main.t_itemname.mvp = function() return openPreview end
main.f_appendItemname(titleMenu, '', 'mvp', '丸吞预览', 'exit')
print('[MVP] Embedded preview loaded')
