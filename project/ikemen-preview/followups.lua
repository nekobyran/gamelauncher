-- Read the character's own command and state files.  The preview is assembled
-- by concatenating this file before playback.lua.
-- MUGEN command syntax and state controllers are interpreted by Ikemen itself:
-- https://github.com/ikemen-engine/Ikemen-GO/blob/v1.0.0/src/input.go

local function previewFUTrim(s)
	return (s or ''):match('^%s*(.-)%s*$')
end

local function previewFURead(path)
	return main.f_fileRead(path, 'rb', true)
end

local function previewFUSections(data, visit)
	local header, lines
	for line in (data .. '\n'):gmatch('([^\r\n]*)[\r\n]+') do
		line = line:gsub(';.*$', '')
		local nextHeader = line:match('^%s*%[([^%]]+)%]')
		if nextHeader then
			if header then visit(header, lines) end
			header, lines = previewFUTrim(nextHeader):lower(), {}
		elseif lines then
			lines[#lines + 1] = line
		end
	end
	if header then visit(header, lines) end
end

local function previewFUFields(lines)
	local fields = {}
	for _, line in ipairs(lines) do
		local key, value = line:match('^%s*([%w_.]+)%s*=%s*(.-)%s*$')
		if key then
			key = key:lower()
			fields[key] = fields[key] or {}
			fields[key][#fields[key] + 1] = value
		end
	end
	return fields
end

local function previewFUOwnCommands(text)
	local commands, start = {}, 1
	while true do
		local first, last, name = text:find('[Cc][Oo][Mm][Mm][Aa][Nn][Dd]%s*=%s*"([^"]+)"', start)
		if not first then break end
		local prefix = text:sub(1, first - 1)
		local before = prefix:sub(-1)
		if not prefix:match('[%w_%)]+%s*,%s*$') and not before:match('[%w_!]') then
			commands[#commands + 1] = name:lower()
		end
		start = last + 1
	end
	return commands
end

local function previewFUStateReferences(text)
	local refs, seen = {}, {}
	local lower = text:lower()
	local start = 1
	while true do
		local first, last = lower:find('stateno%s*=%s*', start)
		if not first then break end
		local prefix = lower:sub(1, first - 1)
		if not prefix:match('[%w_%)]+%s*,%s*$') and not prefix:sub(-1):match('[%w_!]') then
			local tail = lower:sub(last + 1)
			local a, b = tail:match('^%[%s*(%-?%d+)%s*,%s*(%-?%d+)%s*%]')
			if not a then a = tail:match('^(%-?%d+)'); b = a end
			a, b = tonumber(a), tonumber(b)
			if a and b and b >= a and b - a <= 64 then
				for n = a, b do
					if n >= 0 and not seen[n] then seen[n] = true; refs[#refs + 1] = n end
				end
			end
		end
		start = last + 1
	end
	return refs
end

local function previewFUTimeRange(lines)
	local earliest, latest = 0, nil
	for _, text in ipairs(lines) do
		local lower = text:lower()
		for op, number in lower:gmatch('%f[%a]time%s*([<>]=?)%s*(%d+)') do
			local n = tonumber(number)
			if op == '>' then earliest = math.max(earliest, n + 1)
			elseif op == '>=' then earliest = math.max(earliest, n)
			elseif op == '<' then latest = math.min(latest or n - 1, n - 1)
			elseif op == '<=' then latest = math.min(latest or n, n) end
		end
		local a, b = lower:match('%f[%a]time%s*=%s*%[%s*(%d+)%s*,%s*(%d+)%s*%]')
		if not a then a = lower:match('%f[%a]time%s*=%s*(%d+)'); b = a end
		if a then earliest = math.max(earliest, tonumber(a)); latest = math.min(latest or tonumber(b), tonumber(b)) end
	end
	return earliest, latest
end

local function previewFUAddCommands(groups, expression)
	local alternatives = {}
	for part in (expression .. '||'):gmatch('(.-)||') do
		local names = previewFUOwnCommands(part)
		if #names > 0 then alternatives[#alternatives + 1] = names end
	end
	if #alternatives == 0 then return groups end
	local result = {}
	for _, group in ipairs(groups) do
		for _, extra in ipairs(alternatives) do
			local combined = {}
			for _, value in ipairs(group) do combined[#combined + 1] = value end
			for _, value in ipairs(extra) do combined[#combined + 1] = value end
			result[#result + 1] = combined
		end
	end
	return result
end

local function previewFUTriggerGroups(fields)
	local common, groups = fields.triggerall or {}, {}
	for key, values in pairs(fields) do
		local n = key:match('^trigger(%d+)$')
		if n then groups[tonumber(n)] = values end
	end
	if not next(groups) then groups[1] = {} end
	local results = {}
	for _, lines in pairs(groups) do
		local expressions, alternatives = {}, {{}}
		for _, line in ipairs(common) do expressions[#expressions + 1] = line end
		for _, line in ipairs(lines) do expressions[#expressions + 1] = line end
		for _, line in ipairs(expressions) do alternatives = previewFUAddCommands(alternatives, line) end
		local first, last = previewFUTimeRange(expressions)
		for _, names in ipairs(alternatives) do
			if #names > 0 then results[#results + 1] = {names = names, first = first, last = last} end
		end
	end
	return results
end

local function previewFUParseCommand(raw)
	local steps, buttons, holding = {}, {}, false
	for piece in (raw .. ','):gmatch('(.-),') do
		local step = {keys = {}, hold = {}, release = {}, frames = 2}
		for token in piece:gmatch('[^+]+') do
			token = previewFUTrim(token)
			local symbol = token:match('([a-zA-Z]+)%s*$')
			if not symbol then return nil end
			if symbol ~= 'F' and symbol ~= 'B' and symbol ~= 'U' and symbol ~= 'D' and
				symbol ~= 'DF' and symbol ~= 'DB' and symbol ~= 'UF' and symbol ~= 'UB' and
				symbol ~= 'a' and symbol ~= 'b' and symbol ~= 'c' and symbol ~= 'x' and
				symbol ~= 'y' and symbol ~= 'z' and symbol ~= 's' and symbol ~= 'd' and symbol ~= 'w' then
				return nil
			end
			local release = token:match('~(%d*)')
			step.keys[#step.keys + 1] = symbol
			buttons[symbol] = true
			if token:find('/', 1, true) then step.hold[symbol] = true; holding = true end
			if release then step.release[symbol] = true; step.frames = math.max(step.frames, tonumber(release) or 1) end
		end
		if #step.keys > 0 then steps[#steps + 1] = step end
	end
	if #steps == 0 then return nil end
	return {steps = steps, buttons = buttons, holding = holding}
end

local function previewFUKeyName(key, facing, bindings)
	local logical = {U = 'up', D = 'down', F = facing == 1 and 'right' or 'left',
		B = facing == 1 and 'left' or 'right', s = 'start'}
	local label = bindings[logical[key] or key]
	if label and label ~= '' and label:lower() ~= 'not used' then return label:upper() end
	return key
end

local function previewFUSequenceName(sequence, facing, bindings)
	local parts = {}
	for _, step in ipairs(sequence.steps) do
		local keys = {}
		for _, symbol in ipairs(step.keys) do
			local one = {}
			if symbol == 'DF' or symbol == 'DB' or symbol == 'UF' or symbol == 'UB' then
				one[1], one[2] = previewFUKeyName(symbol:sub(1, 1), facing, bindings), previewFUKeyName(symbol:sub(2, 2), facing, bindings)
			else one[1] = previewFUKeyName(symbol, facing, bindings) end
			local prefix = step.release[symbol] and '松开' or step.hold[symbol] and '长按' or ''
			keys[#keys + 1] = prefix .. table.concat(one, '+')
		end
		parts[#parts + 1] = table.concat(keys, '+')
	end
	return table.concat(parts, ' → ')
end

local function previewFULoad(actor)
	if actor.previewFollowupData then return actor.previewFollowupData end
	local def = actor.def and actor.def:gsub('\\', '/'):gsub('^%./', '')
	if not def then return nil, '角色未提供 DEF 路径' end
	if not def:lower():match('^chars/') then def = 'chars/' .. def end
	local contents = previewFURead(def)
	if not contents then return nil, '无法读取角色 DEF ' .. def end
	local base = def:match('^(.*)/') or 'chars'
	local paths, seen, missing = {}, {}, {}
	previewFUSections(contents, function(header, lines)
		if header ~= 'files' then return end
		local fields = previewFUFields(lines)
		for key, values in pairs(fields) do
			if key == 'cmd' or key == 'cns' or key == 'st' or key:match('^st%d+$') or key == 'stcommon' then
				for _, value in ipairs(values) do
					for part in (value .. ','):gmatch('(.-),') do
						local path = previewFUTrim(part):gsub('^"', ''):gsub('"$', ''):gsub('\\', '/')
						if path ~= '' then
							local candidates = {base .. '/' .. path, path, 'data/' .. path}
							local found, data
							for _, candidate in ipairs(candidates) do
								data = previewFURead(candidate)
								if data then found = candidate; break end
							end
							if found and not seen[found:lower()] then
								seen[found:lower()] = true; paths[#paths + 1] = {path = found, data = data}
							elseif not found and key ~= 'stcommon' then missing[#missing + 1] = path end
						end
					end
				end
			end
		end
	end)
	local parsed = {states = {}, commands = {}, cache = {}, missing = missing}
	local controllers = {}
	for _, source in ipairs(paths) do
		local state
		previewFUSections(source.data, function(header, lines)
			local id = header:match('^statedef%s+([%-]?%d+)')
			if id then state = tonumber(id); return end
			local fields = previewFUFields(lines)
			if header == 'command' then
				local name = fields.name and fields.name[1]:match('"([^"]+)"')
				local command = fields.command and fields.command[1]
				if name and command then
					local sequence = previewFUParseCommand(command)
					if sequence then
						name = name:lower(); parsed.commands[name] = parsed.commands[name] or {}
						parsed.commands[name][#parsed.commands[name] + 1] = sequence
					end
				end
			elseif state and header:match('^state[%s,]') then
				controllers[#controllers + 1] = {state = state, fields = fields}
			end
		end)
	end
	local function stateFor(id)
		if not parsed.states[id] then parsed.states[id] = {edges = {}, branches = {}} end
		return parsed.states[id]
	end
	for _, item in ipairs(controllers) do
		local fields, state = item.fields, item.state
		local kind = fields.type and previewFUTrim(fields.type[1]):lower() or ''
		local target = fields.value and tonumber(previewFUTrim(fields.value[1]))
		if state >= 0 then
			local node = stateFor(state)
			if kind == 'changestate' and target then
				for key, values in pairs(fields) do
					if key:match('^trigger') then
						for _, value in ipairs(values) do
							local text = value:lower():gsub('%s+', '')
							local power = text == 'target,power=0' or text == 'target,power<=0'
							if power or text == 'target,life<=1' then
								local first, last = previewFUTimeRange(fields.triggerall or {})
								node.resource = {kind = power and 'power' or 'life', target = target,
									first = first, last = last}
							end
						end
					end
				end
			end
			if (kind == 'changestate' or kind == 'selfstate') and target and target >= 0 then node.edges[#node.edges + 1] = target end
			for _, value in ipairs(fields.p1stateno or {}) do
				local nextState = tonumber(previewFUTrim(value))
				if nextState and nextState >= 0 then node.edges[#node.edges + 1] = nextState end
			end
		end
		local groups = previewFUTriggerGroups(fields)
		if #groups > 0 and (kind == 'changestate' or kind == 'selfstate' or kind == 'changeanim') and target then
			local sources = {state}
			if state < 0 then
				sources, seen = {}, {}
				for key, values in pairs(fields) do
					if key:match('^trigger') then
						for _, expression in ipairs(values) do
							for _, number in ipairs(previewFUStateReferences(expression)) do
								if not seen[number] then seen[number] = true; sources[#sources + 1] = number end
							end
						end
					end
				end
			end
			for _, source in ipairs(sources) do
				local node = stateFor(source)
				for _, group in ipairs(groups) do
					local combinations = {{}}
					for _, name in ipairs(group.names) do
						local variants, nextCombinations = parsed.commands[name], {}
						for _, combination in ipairs(combinations) do
							for _, variant in ipairs(variants or {}) do
								local copy = {}
								for _, old in ipairs(combination) do copy[#copy + 1] = old end
								copy[#copy + 1] = variant
								nextCombinations[#nextCombinations + 1] = copy
							end
						end
						combinations = nextCombinations
					end
					for _, combination in ipairs(combinations) do
						local sequence = {steps = {}, buttons = {}, holding = false}
						for _, part in ipairs(combination) do
							for _, step in ipairs(part.steps) do sequence.steps[#sequence.steps + 1] = step end
							for button in pairs(part.buttons) do sequence.buttons[button] = true end
							sequence.holding = sequence.holding or part.holding
						end
						node.branches[#node.branches + 1] = {from = source, target = target, first = group.first, last = group.last, sequence = sequence}
					end
				end
			end
		end
	end
	actor.previewFollowupData = parsed
	return parsed
end

local function previewFUBranches(actor, skill, current)
	local data, err = previewFULoad(actor)
	if not data then return {}, err end
	local key = tostring(skill.state) .. '/' .. tostring(current or '')
	if data.cache[key] then return data.cache[key], nil, data.missing end
	local queue, visited, result, dedup = {skill.state}, {}, {}, {}
	if current and current >= 0 then queue[#queue + 1] = current end
	local index = 1
	while index <= #queue do
		local state = queue[index]; index = index + 1
		if not visited[state] then
			visited[state] = true
			local node = data.states[state]
			if node then
				for _, branch in ipairs(node.branches) do
					local names = {}
					for _, step in ipairs(branch.sequence.steps) do
						names[#names + 1] = table.concat(step.keys, '+') .. (next(step.hold) and '/' or '') .. (next(step.release) and '~' or '')
					end
					local signature = tostring(branch.from) .. '/' .. tostring(branch.target) .. '/' .. tostring(branch.first) .. '/' .. tostring(branch.last) .. '/' .. table.concat(names, ',')
					if not dedup[signature] then dedup[signature] = true; result[#result + 1] = branch end
				end
				for _, nextState in ipairs(node.edges) do
					if nextState >= 200 and not visited[nextState] then queue[#queue + 1] = nextState end
				end
			end
		end
	end
	data.cache[key] = result
	return result, nil, data.missing
end

local function previewOptions(p, skill, state, tick, same)
	local b = p.playback
	local available, used = {}, {}
	local function add(key, label, option)
		if used[key] then return end
		used[key] = true
		option.name = label
		option.ready = true
		available[#available+1] = option
	end
	if not b.bindings then
		b.bindings = {}
		for _, button in ipairs({'a','b','c','x','y','z','d','w','start','left','right','up','down'}) do
			b.bindings[button] = gameOption('Keys_P1.' .. button)
		end
	end
	if same and state >= 200 and not b.sequence then
		local actor = p.actors[p.left]
		local branches, err = previewFUBranches(actor, skill, state)
		if err then p.status = err end
		for _, branch in ipairs(branches) do
			if branch.from == state and branch.target ~= state and tick >= branch.first
				and (not branch.last or tick <= branch.last) then
				local name = previewFUSequenceName(branch.sequence, facing(), b.bindings)
				add(name, name .. '  进入 ' .. branch.target, {sequence = branch.sequence})
			end
		end
		local node = actor.previewFollowupData and actor.previewFollowupData.states[state]
		local resource = node and node.resource
		if resource and tick >= resource.first and (not resource.last or tick <= resource.last) then
			local text = resource.kind == 'power' and '耗尽对手能量' or '对手生命降至 1'
			add(resource.kind, text .. '  进入 ' .. resource.target, {resource = resource.kind})
		end
	end
	if skill.followupInput == 1 and same and state == skill.followupFrom
		and tick >= skill.followupTick and b.tap == 0 and not b.sequence then
		local key = previewFUKeyName('a', facing(), b.bindings)
		add(key, key .. '  进入 ' .. skill.followup, {catalogue = true})
	elseif skill.followupInput == 2 and not b.holding and not b.request
		and (b.phase == 'ready' or same) then
		local key = '长按' .. previewFUKeyName('y', facing(), b.bindings)
		add(key, key .. '  蓄力', {catalogue = true})
	end
	for i, option in ipairs(available) do
		if i <= 8 then option.name = '[' .. (i + 1) .. '] ' .. option.name end
	end
	p.followups, p.followupReady = available, #available > 0
end

-- Use the engine's command interpreter. Each frame sends a chord, not
-- an unconditional jump past the character's own hit and resource checks.
local function previewSequenceInput(b)
	local pending = b.sequence
	if not pending then return 0 end
	local step = pending.steps[pending.index]
	if not step or stateNo() ~= pending.from then
		b.sequence = nil
		return 0
	end
	local pressed = {}
	for _, key in ipairs(step.keys) do
		for digit in key:gmatch('.') do pressed[digit] = true end
	end
	local mask = 0
	for index, key in ipairs({'a','b','c','x','y','z','s','d','w','U','D','F','B'}) do
		if pressed[key] then mask = mask + 2^(index-1) end
	end
	pending.elapsed = pending.elapsed + 1
	if pending.elapsed >= (next(step.hold) and 60 or step.frames) then
		pending.index, pending.elapsed = pending.index + 1, 0
	end
	return mask
end
