-- Layout and interaction follow the existing native preview's overlay.cpp.
-- Drawing and input use Ikemen GO v1.0.0 native Lua APIs:
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/script.go
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/rect.go
-- Preloading is queued in v1.0.0/r16 and starts automatically after modules in
-- new upstream builds; capability checks keep both paths without per-frame probes.
local previewToolbar = (function()
    local empty = {}
    local margin, gap, bar, height = 8, 6, 72, 44
    local actorColumns = 12
    local padWidth, padGap = 34, 4
    local padTotal = padWidth * 3 + padGap * 2
    local motifMenuDisabled = {menu = false}
    local motifMenuRestore = {menu = true}
    local getPreloadStatus = getCharPreloadStatus
    local queuePreload = queueCharPreload
    local getPreloadedAnim = animGetPreloadedCharData
    local colors = {
        background = {19, 14, 18, 240}, surface = {51, 38, 46, 247},
        focus = {105, 61, 77, 252}, selected = {122, 69, 87, 252},
        disabled = {36, 28, 33, 255}, primary = {240, 186, 201, 255},
        onPrimary = {71, 28, 43, 255}, onSurface = {245, 230, 232, 255},
        secondary = {204, 184, 189, 255}, muted = {140, 120, 128, 255},
    }
    local names = {'leftActor', 'rightActor', 'skill', 'stage', 'followup', 'death', 'back'}
    local weights = {16, 16, 16, 13, 10, 11, 7}
    local buttons, focusOrder = {}, {}
    local usable = 1280 - margin * 2 - padTotal - gap * (#names + 1)
    local x, remaining = margin, usable
    for i, name in ipairs(names) do
        local w = math.floor(usable * weights[i] / 100)
        buttons[name] = {x = x, y = 4, w = w, h = height, dropdown = i <= 5}
        focusOrder[#focusOrder + 1] = name
        x, remaining = x + w + gap, remaining - w
    end
    local pad = {
        left = {x = x, y = 4, w = padWidth, h = height},
        up = {x = x + padWidth + padGap, y = 4, w = padWidth, h = 20},
        down = {x = x + padWidth + padGap, y = 28, w = padWidth, h = 20},
        right = {x = x + 2 * (padWidth + padGap), y = 4, w = padWidth, h = height},
    }
    buttons.play = {x = x + padTotal + gap, y = 4, w = remaining, h = height}
    focusOrder[#focusOrder + 1] = 'pad'
    focusOrder[#focusOrder + 1] = 'play'
    local labels = {
        followup = '后续阶段', death = '测试死亡', back = '返回', play = '播放',
    }
    local labelCache = {}
    local directions = {'left', 'up', 'down', 'right'}
    local directionKeys = {left = 'L', right = 'R', up = 'U', down = 'D'}
    local movementKeys = {'L', 'R', 'U', 'D'}
    local movementDirections = {'left', 'right', 'up', 'down'}
    local hintCache = {}
    local roundedBands = {}

    local function prefixedLabel(prefix, value)
        local cached = labelCache[prefix]
        if cached and cached.value == value then return cached.text end
        local text = prefix .. value
        if cached then
            cached.value, cached.text = value, text
        else
            labelCache[prefix] = {value = value, text = text}
        end
        return text
    end

    local function exitToolbar(ui)
        motifMenuRestore.menu = ui.savedMenu
        setMotifElements(motifMenuRestore)
        if not ui.savedEscOpensMenu then
            modifyGameOption('Config.EscOpensMenu', false)
        end
        ui.active = false
        return 'exit'
    end

    local function rectangle(ui, x, y, w, h, color)
        if w <= 0 or h <= 0 then return end
        rectSetColor(ui.rect, color[1], color[2], color[3])
        rectSetAlpha(ui.rect, color[4], 255 - color[4])
        rectSetWindow(ui.rect, x, y, x + w, y + h)
        rectDraw(ui.rect)
    end

    local function getRoundedBands(r)
        local bands = roundedBands[r]
        if bands then return bands end
        bands = {}
        local row = 0
        while row < r do
            local dy = r - row - 0.5
            local inset = math.ceil(r - math.sqrt(r * r - dy * dy))
            local nextRow = row + 1
            while nextRow < r do
                local nextDy = r - nextRow - 0.5
                local nextInset = math.ceil(r - math.sqrt(r * r - nextDy * nextDy))
                if nextInset ~= inset then break end
                nextRow = nextRow + 1
            end
            bands[#bands + 1] = {row, nextRow, inset}
            row = nextRow
        end
        roundedBands[r] = bands
        return bands
    end

    local function rounded(ui, x, y, w, h, radius, color)
        local r = math.min(radius, math.floor(w / 2), math.floor(h / 2))
        if r < 2 then
            rectangle(ui, x, y, w, h, color)
            return
        end
        rectangle(ui, x, y + r, w, h - 2 * r, color)
        for _, band in ipairs(getRoundedBands(r)) do
            local row, nextRow, inset = band[1], band[2], band[3]
            rectangle(ui, x + inset, y + row, w - 2 * inset, nextRow - row, color)
            rectangle(ui, x + inset, y + h - nextRow, w - 2 * inset, nextRow - row, color)
        end
    end

    local function label(ui, value, x, y, w, h, size, color, centered)
        if w <= 0 or h <= 0 then return end
        local t = ui.text
        textImgSetText(t, tostring(value or ''))
        textImgSetColor(t, color[1], color[2], color[3])
        textImgSetScale(t, size / 36, size / 36)
        textImgSetAlign(t, centered and 0 or 1)
        textImgSetWindow(t, x, y, x + w, y + h)
        textImgSetPos(t, centered and x + w / 2 or x, y + (h + size) / 2 - 2)
        textImgDraw(t)
    end

    local function arrow(ui, x, y, w, h, direction, color)
        local cx, cy = math.floor(x + w / 2), math.floor(y + h / 2)
        local r = math.max(2, math.min(5, math.floor(math.min(w, h) / 4)))
        for i = 0, r - 1 do
            local span = i * 2 + 1
            if direction == 'up' then
                rectangle(ui, cx - i, cy - math.floor(r / 2) + i, span, 1, color)
            elseif direction == 'down' then
                rectangle(ui, cx - i, cy + math.floor(r / 2) - i, span, 1, color)
            elseif direction == 'left' then
                rectangle(ui, cx - math.floor(r / 2) + i, cy - i, 1, span, color)
            else
                rectangle(ui, cx + math.floor(r / 2) - i, cy - i, 1, span, color)
            end
        end
    end

    local function portrait(ui, actor, x, y, size)
        local cached = ui.portraits[actor.ref]
        if not cached then
            cached = {}
            ui.portraits[actor.ref] = cached
        end
        if not cached.anim and not cached.checked then
            local ready = true
            if getPreloadStatus then
                local status = getPreloadStatus(actor.ref)
                if status == 'idle' then
                    if queuePreload and not cached.queued then
                        queuePreload(actor.ref, 2)
                        cached.queued = true
                    end
                    ready = false
                elseif status ~= 'ready' then
                    ready = false
                end
            end
            if ready then
                local a = getPreloadedAnim(actor.ref, 9000, 0, true)
                cached.checked = true
                if a then
                    animSetLocalcoord(a, 1280, 720)
                    animSetLayerno(a, 2)
                    animUpdate(a)
                    local info = animGetSpriteInfo(a, 9000, 0)
                    if info and info.Size[1] > 0 and info.Size[2] > 0 then
                        cached.anim, cached.info = a, info
                    end
                end
            end
        end
        if cached.anim then
            local a, info = cached.anim, cached.info
            local scale = size / math.max(info.Size[1], info.Size[2])
            local px = x + (size - info.Size[1] * scale) / 2
            local py = y + (size - info.Size[2] * scale) / 2
            animSetScale(a, scale, scale)
            animSetPos(a, px + info.Offset[1] * scale, py + info.Offset[2] * scale)
            animSetWindow(a, x, y, x + size, y + size)
            animDraw(a)
        end
    end

    return function(p)
        p.ui = p.ui or {}
        local ui = p.ui.toolbar
        if not ui then
            local rect = rectNew()
            rectSetLocalcoord(rect, 1280, 720)
            rectSetLayerno(rect, 2)
            local font = fontNew('font/zh-ui-small.def', 36)
            local text = textImgNew()
            textImgSetFont(text, font)
            textImgSetLocalcoord(text, 1280, 720)
            textImgSetLayerno(text, 2)
            textImgSetAlign(text, 1)
            ui = {
                page = 'toolbar', focus = 'leftActor', movement = false,
                actorIndex = 1, firstRow = 0, item = 1, firstItem = 1,
                rect = rect, text = text, portraits = {},
            }
            p.ui.toolbar = ui
        end
        if not ui.active then
            ui.active = true
            ui.savedMenu = main.motif.menu ~= false
            ui.savedEscOpensMenu = gameOption('Config.EscOpensMenu')
            if not ui.savedEscOpensMenu then
                modifyGameOption('Config.EscOpensMenu', true)
            end
        end
        -- Prevent Ikemen's pause menu from consuming Escape before the Lua loop.
        setMotifElements(motifMenuDisabled)

        local actor = p.actors[p.left]
        local opponent = p.actors[p.right]
        local skills = actor and actor.skills or empty
        local skill = skills[p.skill]
        local stage = p.stages[p.stage]
        local followups = p.followups or empty
        local firstReadyFollowup
        for i, entry in ipairs(followups) do
            if entry.ready then
                firstReadyFollowup = i
                break
            end
        end
        local playback = p.playback
        local deathEnabled = not p.loading and playback and playback.phase == 'playing' and
            playback.selectedLeft == p.left and playback.selectedRight == p.right and
            playback.selectedSkill == p.skill
        if p.loading then ui.movement = false end

        rectangle(ui, 0, 0, 1280, bar, colors.background)
        if ui.page == 'toolbar' then
            labels.leftActor = prefixedLabel('左：', actor and actor.name or '—')
            labels.rightActor = prefixedLabel('右：', opponent and opponent.name or '—')
            labels.skill = prefixedLabel('招式：', skill and skill.name or '暂无招式')
            labels.stage = prefixedLabel('地图：', stage and stage.name or '暂无地图')
            for i = 1, #names do
                local name = names[i]
                local b = buttons[name]
                if b then
                    local enabled = (name ~= 'followup' or (not p.loading and firstReadyFollowup))
                        and (name ~= 'death' or deathEnabled)
                    local focused = not ui.movement and ui.focus == name
                    local fill = not enabled and colors.disabled or
                        focused and colors.focus or
                        (name == 'death' or name == 'followup') and colors.selected or colors.surface
                    if focused then rounded(ui, b.x, b.y, b.w, b.h, 12, enabled and colors.primary or colors.muted) end
                    local inset = focused and 2 or 0
                    rounded(ui, b.x + inset, b.y + inset, b.w - inset * 2, b.h - inset * 2, 10, fill)
                    local ink = enabled and colors.onSurface or colors.muted
                    local textX, textW = b.x + 9, b.w - 18
                    if b.dropdown then
                        arrow(ui, b.x + b.w - 23, b.y, 14, b.h, 'down', colors.secondary)
                        textW = textW - 18
                    end
                    label(ui, labels[name], textX, b.y, textW, b.h, 14, ink, not b.dropdown)
                end
            end
            for i = 1, #directions do
                local direction = directions[i]
                local b = pad[direction]
                local focused = ui.focus == 'pad' and not p.loading
                local held = ui.movement and getInputTime(-1, directionKeys[direction]) > 0
                if focused then rounded(ui, b.x, b.y, b.w, b.h, 7, colors.primary) end
                local inset = focused and 2 or 0
                local fill = p.loading and colors.disabled or held and colors.primary or
                    ui.movement and colors.selected or colors.surface
                rounded(ui, b.x + inset, b.y + inset, b.w - inset * 2, b.h - inset * 2, 5, fill)
                arrow(ui, b.x, b.y, b.w, b.h, direction,
                    p.loading and colors.muted or held and colors.onPrimary or colors.onSurface)
            end
            local b = buttons.play
            local playEnabled = skill ~= nil
            local playFocus = ui.focus == 'play' and not ui.movement
            local playFill = not playEnabled and colors.disabled or playFocus and colors.primary or colors.surface
            rounded(ui, b.x, b.y, b.w, b.h, 22, playFill)
            local playInk = not playEnabled and colors.muted or playFocus and colors.onPrimary or colors.onSurface
            arrow(ui, b.x + b.w / 2 - 29, b.y, 14, b.h, 'right', playInk)
            label(ui, labels.play, b.x + b.w / 2 - 10, b.y, 48, b.h, 14, playInk)
            local status = p.status or ''
            if firstReadyFollowup and not p.loading then
                local hintCount = math.min(4, #followups)
                for i = 1, hintCount do hintCache[i] = followups[i].name end
                status = '后续  ' .. table.concat(hintCache, '     ', 1, hintCount)
            end
            if not p.loading and ui.movement then
                status = '方向键或 WASD 控制右侧，Esc 返回'
            elseif not p.loading and ui.focus == 'pad' then
                status = '按 J 或小键盘 1 启用方向控制'
            end
            label(ui, status, margin, 48, 1264, 24, 12, colors.secondary)
        elseif ui.page == 'actors' then
            local count, columns = #p.actors, actorColumns
            local rows = math.min(2, math.max(1, math.ceil(count / columns)))
            local tileW = math.floor(1264 / columns)
            local tileH = math.floor(68 / rows)
            for row = 0, rows - 1 do
                for col = 0, columns - 1 do
                    local index = (ui.firstRow + row) * columns + col + 1
                    local ax, ay = margin + col * tileW, 2 + row * tileH
                    local entry = p.actors[index]
                    local selected = index == (ui.choosingLeft and p.left or p.right)
                    local focused = index == ui.actorIndex
                    local fill = not entry and colors.disabled or focused and colors.primary or
                        selected and colors.selected or colors.surface
                    rounded(ui, ax, ay, tileW - 3, tileH - 3, 4, fill)
                    if entry then
                        local size = math.min(32, tileW - 7, tileH - 7)
                        portrait(ui, entry, ax + 2, ay + (tileH - 3 - size) / 2, size)
                        local title, variant = entry.name:match('^(%S+)%s+(.+)$')
                        local ink = focused and colors.onPrimary or colors.onSurface
                        if variant then
                            local lineH = (tileH - 3) / 2
                            label(ui, title, ax + size + 5, ay, tileW - size - 10, lineH, 11, ink)
                            label(ui, variant, ax + size + 5, ay + lineH, tileW - size - 10, lineH, 10, ink)
                        else
                            label(ui, entry.name, ax + size + 5, ay, tileW - size - 10, tileH - 3, 11, ink)
                        end
                    end
                end
            end
        else
            local items = ui.page == 'skills' and skills or ui.page == 'followups' and followups or p.stages
            local count = #items
            local firstX, itemArea, visible = 113, 1085, 6
            if ui.page == 'followups' then visible = 4 end
            if count > 0 then
                ui.item = math.min(ui.item, count)
                ui.firstItem = math.min(ui.firstItem, math.max(1, count - visible + 1))
                if ui.item < ui.firstItem then ui.firstItem = ui.item end
                if ui.item >= ui.firstItem + visible then ui.firstItem = ui.item - visible + 1 end
            end
            local itemW = math.floor(itemArea / visible)
            local title = ui.page == 'skills' and '选择招式' or
                ui.page == 'followups' and '选择后续' or '选择地图'
            label(ui, title, margin, 4, 100, 64, 14, colors.primary)
            if count == 0 then
                local placeholder = ui.page == 'skills' and '暂无可展示招式' or
                    ui.page == 'followups' and '暂无后续' or '暂无地图'
                label(ui, placeholder, firstX, 4, itemArea, 64, 14, colors.secondary)
            end
            for n = 0, visible - 1 do
                local index = ui.firstItem + n
                local entry = items[index]
                if entry then
                    local bx, focused = firstX + n * itemW, index == ui.item
                    local enabled = ui.page ~= 'followups' or (not p.loading and entry.ready)
                    if focused and not enabled then rounded(ui, bx, 4, itemW - gap, 64, 7, colors.muted) end
                    local inset = focused and not enabled and 2 or 0
                    local fill = not enabled and colors.disabled or focused and colors.primary or colors.surface
                    rounded(ui, bx + inset, 4 + inset, itemW - gap - inset * 2, 64 - inset * 2, 7, fill)
                    local ink = not enabled and colors.muted or focused and colors.onPrimary or colors.onSurface
                    if ui.page == 'followups' then
                        label(ui, entry.name, bx + 7, 4, itemW - gap - 14, 40, 14, ink)
                        label(ui, enabled and '可触发' or '未就绪', bx + 7, 43,
                            itemW - gap - 14, 21, 11, ink)
                    else
                        label(ui, entry.name, bx + 7, 4, itemW - gap - 14, 64, 14, ink)
                    end
                end
            end
            rounded(ui, 1204, 4, 68, 64, 6, colors.surface)
            label(ui, '返回', 1204, 4, 68, 64, 14, colors.onSurface, true)
        end
        if p.loading and ui.page ~= 'toolbar' then
            rectangle(ui, 0, 72, 1280, 22, colors.background)
            label(ui, p.status or '', margin, 72, 1264, 22, 12, colors.secondary)
        end

        if esc() then
            esc(false)
            resetKey()
            if ui.page ~= 'toolbar' then
                ui.page, ui.movement = 'toolbar', false
                return nil
            elseif ui.movement then
                ui.movement = false
                return nil
            end
            return exitToolbar(ui)
        end
        if ui.page == 'toolbar' and ui.movement then
            for i = 1, #movementKeys do
                if getInputTime(-1, movementKeys[i]) > 0 then return movementDirections[i] end
            end
            return nil
        end

        local left = getInput(-1, 'L')
        local right = getInput(-1, 'R')
        local up = getInput(-1, 'U')
        local down = getInput(-1, 'D')
        local confirm = getInput(-1, 'a')
        if getKey('1') then
            resetKey()
            confirm = true
        end
        if ui.page == 'actors' then
            local count, columns = #p.actors, actorColumns
            if count > 0 then
                local row = math.floor((ui.actorIndex - 1) / columns)
                local col = (ui.actorIndex - 1) % columns
                local rows = math.ceil(count / columns)
                if left or right then
                    local length = math.min(columns, count - row * columns)
                    col = (col + (left and -1 or 1)) % length
                    ui.actorIndex = row * columns + col + 1
                elseif up or down then
                    row = (row + (up and -1 or 1)) % rows
                    ui.actorIndex = math.min(row * columns + col + 1, count)
                elseif confirm then
                    local changed
                    if ui.choosingLeft then
                        changed = p.left ~= ui.actorIndex
                        if changed then p.left, p.skill = ui.actorIndex, 1 end
                    else
                        changed = p.right ~= ui.actorIndex
                        if changed then p.right = ui.actorIndex end
                    end
                    ui.page = 'toolbar'
                    if changed then return 'reload' end
                end
                local selectedRow = math.floor((ui.actorIndex - 1) / columns)
                if selectedRow < ui.firstRow then ui.firstRow = selectedRow end
                if selectedRow >= ui.firstRow + 2 then ui.firstRow = selectedRow - 1 end
            end
        elseif ui.page == 'skills' or ui.page == 'stages' or ui.page == 'followups' then
            local items = ui.page == 'skills' and skills or ui.page == 'followups' and followups or p.stages
            local count = #items
            local visible = ui.page == 'followups' and 4 or 6
            if count > 0 then
                if left or up then
                    ui.item = (ui.item - 2) % count + 1
                elseif right or down then
                    ui.item = ui.item % count + 1
                elseif confirm then
                    if ui.page == 'followups' then
                        if not p.loading and items[ui.item] and items[ui.item].ready then
                            p.followupIndex = ui.item
                            ui.page = 'toolbar'
                            return 'followup'
                        end
                        return nil
                    end
                    local changed = ui.page == 'stages' and p.stage ~= ui.item
                    if ui.page == 'skills' then p.skill = ui.item else p.stage = ui.item end
                    ui.page = 'toolbar'
                    if changed then return 'reload' end
                end
                if ui.item < ui.firstItem then ui.firstItem = ui.item end
                if ui.item >= ui.firstItem + visible then ui.firstItem = ui.item - visible + 1 end
            elseif confirm then
                ui.page = 'toolbar'
            end
        else
            local step = (left or up) and -1 or (right or down) and 1 or 0
            if step ~= 0 then
                local position = 1
                for i = 1, #focusOrder do
                    if ui.focus == focusOrder[i] then position = i break end
                end
                ui.focus = focusOrder[(position - 1 + step) % #focusOrder + 1]
            elseif confirm then
                if ui.focus == 'leftActor' or ui.focus == 'rightActor' then
                    ui.choosingLeft = ui.focus == 'leftActor'
                    ui.actorIndex = ui.choosingLeft and p.left or p.right
                    local row = math.floor((ui.actorIndex - 1) / actorColumns)
                    ui.firstRow = math.max(0, math.min(row, math.max(0, math.ceil(#p.actors / actorColumns) - 2)))
                    ui.page = 'actors'
                elseif ui.focus == 'skill' or ui.focus == 'stage' then
                    ui.page = ui.focus == 'skill' and 'skills' or 'stages'
                    ui.item = ui.page == 'skills' and p.skill or p.stage
                    ui.firstItem = math.max(1, ui.item - 5)
                elseif ui.focus == 'back' then
                    return exitToolbar(ui)
                elseif ui.focus == 'death' and deathEnabled then
                    return 'death'
                elseif ui.focus == 'followup' and not p.loading and firstReadyFollowup then
                    if #followups == 1 then
                        p.followupIndex = 1
                        return 'followup'
                    end
                    ui.page, ui.item = 'followups', firstReadyFollowup
                    ui.firstItem = math.max(1, ui.item - 3)
                elseif ui.focus == 'play' and skill then
                    return 'play'
                elseif ui.focus == 'pad' and not p.loading then
                    ui.movement = true
                end
            end
        end
        return nil
    end
end)()
