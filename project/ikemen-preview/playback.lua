-- Playback for Ikemen GO v1.0.0. Concatenate into mvp_showcase.lua.
-- preview.zss must be loaded in Common.States before the match starts.
-- API reference: https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/script.go

local function previewPBSetInput(pn, input)
	if player(pn) then
		mapSet('_mvp_input', input or 0)
	end
end

local function previewPBSelected(p)
	local actor = p.actors[p.left]
	return actor and actor.skills and actor.skills[p.skill]
end

local function previewPBFollowupKind(skill)
	if not skill then return 0 end
	local kind = skill.followupInput
	if kind == 1 or kind == 'tap_a' then return 1 end
	if kind == 2 or kind == 'hold_y' then return 2 end
	return 0
end

local function previewPBValidFollowup(skill)
	return previewPBFollowupKind(skill) ~= 0 and
		type(skill.followupFrom) == 'number' and skill.followupFrom >= 0 and
		type(skill.followup) == 'number' and skill.followup >= 0
end

local function previewPBCounter(skill)
	return skill.counter == true or (type(skill.counter) == 'number' and skill.counter ~= 0)
end

local function previewPBQueue(p, hold)
	local b = p.playback
	local skill = previewPBSelected(p)
	if not skill or type(skill.state) ~= 'number' or skill.state < 0 then
		p.status = '当前招式没有可播放状态'
		return false
	end
	b.request = {left = p.left, right = p.right, index = p.skill, skill = skill, hold = hold}
	b.holding = false
	b.sequence = nil
	b.tap = 0
	p.followupReady = false
	if b.saved then
		previewPBSetInput(1, 0)
		previewPBSetInput(2, 0)
		loadState()
		b.phase = 'restore'
		b.wait = 2
		p.status = '正在恢复角色待机'
	else
		p.status = '已预约，待机后播放'
	end
	return true
end

local function previewPBAttack(p)
	local b = p.playback
	local request = b.request
	if not request or request.left ~= p.left or request.right ~= p.right or request.index ~= p.skill then
		b.phase = 'ready'
		b.request = nil
		p.status = '选择已更改，请重新播放'
		return
	end
	if request.skill.posture == 1 and player(1) then
		changeState(11)
	end
	if not player(1) or not changeState(request.skill.state) then
		b.phase = 'ready'
		b.request = nil
		p.status = '角色没有该招式状态'
		return
	end
	b.skill = request.skill
	b.selectedLeft = request.left
	b.selectedRight = request.right
	b.selectedSkill = request.index
	b.phase = 'playing'
	b.counterDelay = previewPBCounter(b.skill) and 4 or nil
	b.holding = request.hold and b.skill.followupFrom == b.skill.state or false
	b.request = nil
	p.status = b.holding and '正在等待原游戏后续条件' or '原招式正在播放'
end

local function previewPBCounterAttack(p)
	local b = p.playback
	if not b.counterDelay then return end
	b.counterDelay = b.counterDelay - 1
	if b.counterDelay > 0 then return end
	b.counterDelay = nil
	if not player(2) then
		p.status = '无法读取右侧角色'
		return
	end
	-- These are the standard standing/crouching normal-attack state numbers.
	for _, state in ipairs({200, 210, 220, 230, 400, 410, 420}) do
		if selfStateNoExist(state) and changeState(state) then
			p.status = '已发起反击测试'
			return
		end
	end
	p.status = '右侧角色没有可用的普通攻击状态'
end

local function previewPlayback(p, action)
	if not p.playback then
		p.playback = {phase = 'initial', wait = 0, saved = false, tap = 0}
		p.status = '正在准备角色待机'
		p.followupReady = false
	end
	local b = p.playback
	if not player(1) or not player(2) then
		p.status = '正在等待角色载入'
		p.followupReady = false
		return
	end

	local selected = previewPBSelected(p)
	local same = b.phase == 'playing' and b.selectedLeft == p.left and
		b.selectedRight == p.right and b.selectedSkill == p.skill
	local followKind = previewPBValidFollowup(selected) and previewPBFollowupKind(selected) or 0
	local currentState, currentTime
	if player(1) then
		currentState, currentTime = stateNo(), time()
	end
	local chosen = action == 'followup' and p.followups and p.followups[p.followupIndex]
	previewOptions(p, selected, currentState, currentTime, same)

	if action == 'play' then
		previewPBQueue(p, false)
	elseif chosen then
		local valid = false
		for _, option in ipairs(p.followups) do
			if option.name == chosen.name then valid = true end
		end
		if not valid then
			p.status = '阶段已变化，请重新选择'
		elseif chosen.resource and player(2) then
			if chosen.resource == 'power' then setPower(0) else setLife(1) end
			p.status = chosen.name
		elseif chosen.sequence then
			b.sequence = {steps = chosen.sequence.steps, index = 1, elapsed = 0, from = currentState}
			p.status = '已发送 ' .. chosen.name
		elseif followKind == 1 then
			b.tap = 4
			p.followupReady = false
			p.status = '已发送原游戏后续按键'
		elseif same and currentState == selected.followupFrom then
			b.holding = true
			p.followupReady = false
			p.status = '正在等待原游戏后续条件'
		else
			previewPBQueue(p, true)
		end
	elseif action == 'death' then
		if same and player(2) then
			if alive() then
				setLife(0)
				p.status = '已将右侧角色生命归零'
			else
				p.status = '右侧角色已经死亡'
			end
		else
			p.status = '播放招式后可测试死亡'
		end
	end

	if b.phase == 'initial' and roundState() == 2 then
		b.wait = b.wait + 1
		player(1)
		local seen1 = map('_mvp_seen')
		local x1 = (posX() + cameraPosX()) * 320 / localCoordX()
		local scale1, facing1 = 320 / localCoordX(), facing()
		player(2)
		local seen2 = map('_mvp_seen')
		local x2 = (posX() + cameraPosX()) * 320 / localCoordX()
		local scale2, facing2 = 320 / localCoordX(), facing()
		if seen1 ~= 0 and seen2 ~= 0 then
			local quarter = (x2 - x1) / 4
			player(1)
			setAILevel(0)
			selfState(0)
			setLife(lifeMax())
			setPower(powerMax())
			mapSet('_mvp_shift', quarter / scale1 / facing1)
			mapSet('_mvp_placed', 0)
			mapSet('_mvp_place', 1)
			player(2)
			setAILevel(0)
			selfState(0)
			setLife(lifeMax())
			setPower(powerMax())
			mapSet('_mvp_shift', -quarter / scale2 / facing2)
			mapSet('_mvp_placed', 0)
			mapSet('_mvp_place', 1)
			setRoundTime(-1)
			b.phase = 'position'
		elseif b.wait >= 120 then
			p.status = '预览状态未启用，请检查模式和文件'
		end
	elseif b.phase == 'position' then
		player(1)
		local placed1 = map('_mvp_placed')
		player(2)
		if placed1 ~= 0 and map('_mvp_placed') ~= 0 then
			saveState()
			b.phase = 'save'
			b.wait = 2
		end
	elseif b.phase == 'save' then
		b.wait = b.wait - 1
		if b.wait <= 0 then
			b.saved = true
			b.phase = 'ready'
			p.status = '角色已待机，点击播放'
			if b.request then
				loadState()
				b.phase = 'restore'
				b.wait = 2
				p.status = '正在恢复角色待机'
			end
		end
	elseif b.phase == 'restore' then
		b.wait = b.wait - 1
		if b.wait <= 0 then
			local request = b.request
			if request and previewPBCounter(request.skill) then
				player(2)
				mapSet('_mvp_close', 1)
				b.phase = 'counter-position'
				p.status = '正在调整反击站位'
			elseif request and request.skill.posture == 2 then
				if player(1) and changeState(40) then
					b.phase = 'jump'
					b.wait = 180
					p.status = '正在起跳'
				else
					b.phase = 'ready'
					b.request = nil
					p.status = '角色没有起跳状态'
				end
			else
				previewPBAttack(p)
			end
		end
	elseif b.phase == 'counter-position' then
		if player(2) and map('_mvp_close') == 0 then
			previewPBAttack(p)
		end
	elseif b.phase == 'jump' then
		b.wait = b.wait - 1
		if player(1) and stateType() == 'A' and posY() < 0 then
			previewPBAttack(p)
		elseif b.wait <= 0 then
			b.phase = 'ready'
			b.request = nil
			p.status = '角色未能起跳'
		end
	elseif b.phase == 'playing' then
		previewPBCounterAttack(p)
	end

	local input1 = 0
	if b.phase == 'playing' and player(1) then
		if b.holding then
			if stateNo() == b.skill.followupFrom then
				input1 = 6
			else
				b.holding = false
				p.status = stateNo() == b.skill.followup and '已进入原游戏后续阶段' or '后续条件未满足，可重播再试'
			end
		elseif b.tap > 0 then
			input1 = 5
			b.tap = b.tap - 1
		end
	end
	if player(1) then mapSet('_mvp_chord', previewSequenceInput(b)) end
	local directions = {left = 1, right = 2, up = 3, down = 4}
	local input2 = b.phase == 'playing' and (directions[action] or 0) or 0
	previewPBSetInput(1, input1)
	previewPBSetInput(2, input2)
end
