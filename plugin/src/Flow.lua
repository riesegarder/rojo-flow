--[[
	rojo-flow's headless controller. It replaces Rojo's UI: it asks flow's
	discovery endpoint which port serves this place, syncs with it without
	prompting, and keeps retrying whenever the server is gone. Places flow
	doesn't serve are left alone.
]]

local Rojo = script:FindFirstAncestor("Rojo")
local Packages = Rojo.Packages

local Http = require(Packages.Http)

local ApiContext = require(script.Parent.ApiContext)
local ServeSession = require(script.Parent.ServeSession)

-- Studio refuses plugin HTTP to IP literals ("private/reserved IP addresses"), so this must be a hostname.
local DISCOVERY_URL = "http://localhost:34870/flow/places"
local POLL_INTERVAL = 3

local Flow = {}
Flow.__index = Flow

function Flow.new()
	return setmetatable({
		running = false,
		session = nil,
		lastNote = nil,
	}, Flow)
end

-- Polling would repeat the same message every few seconds, so only changes are printed.
function Flow:note(text: string)
	if text == self.lastNote then
		return
	end
	self.lastNote = text
	print("[rojo-flow] " .. text)
end

function Flow:lookUpPort(): number?
	if game.PlaceId == 0 then
		return nil
	end

	local ok, response = Http.get(DISCOVERY_URL):await()
	if not ok then
		return nil
	end

	local decoded, body = pcall(Http.jsonDecode, response.body)
	if not decoded or type(body) ~= "table" or type(body.places) ~= "table" then
		return nil
	end

	local entry = body.places[tostring(game.PlaceId)]
	if type(entry) == "table" and type(entry.port) == "number" then
		return entry.port
	end

	return nil
end

function Flow:startSession(port: number)
	local session = ServeSession.new({
		apiContext = ApiContext.new(("http://localhost:%d"):format(port)),
		twoWaySync = false,
	})

	-- Flow owns its places: they mirror the worktree, so the initial sync is never confirmed.
	session:setConfirmCallback(function()
		return "Accept"
	end)

	session:onStatusChanged(function(status, details)
		if self.session ~= session then
			return
		end

		if status == ServeSession.Status.Connected then
			self:note(("synced with '%s' on port %d"):format(tostring(details), port))
		elseif status == ServeSession.Status.Disconnected then
			self.session = nil
			if details ~= nil then
				self:note(
					("lost the server on port %d, reconnecting when it's back: %s"):format(port, tostring(details))
				)
			end
		end
	end)

	self.session = session
	session:start()
end

function Flow:start()
	self.running = true

	task.spawn(function()
		while self.running do
			if self.session == nil then
				local port = self:lookUpPort()
				if port ~= nil and self.running and self.session == nil then
					self:startSession(port)
				end
			end
			task.wait(POLL_INTERVAL)
		end
	end)
end

function Flow:stop()
	self.running = false

	local session = self.session
	self.session = nil
	if session ~= nil then
		session:stop()
	end
end

return Flow
