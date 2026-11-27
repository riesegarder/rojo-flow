if not plugin then
	return
end

-- Flow syncs the edit DataModel; play-mode copies get their scripts from it.
if not game:GetService("RunService"):IsEdit() then
	return
end

local Rojo = script:FindFirstAncestor("Rojo")
local Packages = Rojo.Packages

local Log = require(Packages.Log)

local Settings = require(script.Settings)
local Flow = require(script.Flow)

Log.setLogLevelThunk(function()
	return Log.Level[Settings:get("logLevel")] or Log.Level.Info
end)

-- rojo-flow has no UI: the stock App is kept in the tree only so upstream merges stay clean.
local flow = Flow.new()
flow:start()

plugin.Unloading:Connect(function()
	flow:stop()
end)
