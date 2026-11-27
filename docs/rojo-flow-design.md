# rojo-flow: design

Status: draft, nothing built yet.

## Goal

`flow up` serves each slot with a sync server that Studio connects to on its own: open the slot's place (by hand now, by flow later) and it syncs, with no Connect button and no prompt. If the server dies, it reconnects as soon as the server is back. Nothing changes for anyone using stock Rojo.

## The pieces

| | Stock Rojo (team, manual work) | rojo-flow (flow only) |
|---|---|---|
| Binary | `rojo`, pinned per project in `rokit.toml` | `rojo-flow`, pinned once per machine with rokit, like `flow` |
| Server | `rojo serve` | `rojo-flow serve`, started only by flow |
| Studio plugin | `RojoManagedPlugin.rbxm`, with UI | `RojoFlowPlugin.rbxm`, no UI |
| Who connects | you, with the Connect button | the plugin, by itself, in flow places only |

rojo-flow is the `riesegarder/rojo` fork, renamed. Its server and plugin are built from one commit and ship in one binary (`rojo-flow plugin install` writes the plugin), so they always match each other. They never call stock Rojo, and stock Rojo never connects to them.

Both plugins load in every Studio window. They stay out of each other's way because each one only talks to its own servers (see "Keeping the two Rojos apart").

## How the plugin knows it's in a flow place

The plugin can't see which processes started Studio, so it asks flow's servers.

1. **Flow writes a places file.** `~/.flow/places.json` maps each served place to its port: `{"<placeId>": {"port": 34873, "project": "D:\\...\\wanted-opb", "slot": "s1"}}`. Flow updates it on `up`, `down`, `restart`, `ports` and when it adopts lost servers. It's a new file, so `ports.json` and older flow versions are untouched.
2. **rojo-flow servers serve it on a fixed discovery port.** Every `rojo-flow serve` tries to listen on `127.0.0.1:34870`. One of them gets the port and answers `GET /flow/places` with the file's current contents, read fresh on each request. The others retry every 5 seconds, so if the one holding the port dies, another takes over. This needs no daemon, because the servers are already long-running.
3. **The plugin looks itself up.** In Edit mode, every 3 seconds, it asks `127.0.0.1:34870/flow/places`. If its `game.PlaceId` is listed, it connects to that port. If it isn't listed (any normal place, or an unsaved place with id 0), it does nothing: no output, no UI.

Alternatives considered:
- **Scanning a port range for a server whose `servePlaceIds` include this place.** It needs no discovery port, but it's slower and noisier, and it only works if each slot's server lists only its own place. Today every slot's `default.project.json` lists every place.
- **A long-running flow process.** Flow has none today, and the servers already fill that role.

## Plugin behaviour (headless)

- **No interface.** No toolbar button, no panel, no notifications. It prints to Output, prefixed `[rojo-flow]`, only on connect, disconnect, reconnect and errors.
- **Connecting.** It applies the initial sync without asking. Flow owns slot places: they mirror the worktree, and `flow push` already assumes that. Two-way sync stays off.
- **Losing the server.** It retries forever, and looks the place up again before each attempt, so a slot moved with `flow ports` is found on its new port. This reuses the reconnect loop from `reconnect-forever`.
- **Play mode.** Not in v1. It only connects in Edit mode.
- **Code.** It keeps the stock plugin's sync engine (`ServeSession`, `Reconciler`, `ApiContext`, `ChangeBatcher`). A controller of about 120 lines (`plugin/src/Flow.lua`) is started by the entry script instead of `App/` and its Roact interface. The stock UI code stays in the tree, unused, so upstream merges almost never conflict.
- **Identity.** It installs as `RojoFlowPlugin.rbxm`, so it never overwrites the stock plugin, and Studio keeps its settings separately.

## Keeping the two Rojos apart

Stock Rojo's plugin only checks the protocol version (`ApiContext.lua`, `protocolVersion = 5`). So without changes, the stock plugin would happily connect to a rojo-flow server, and two plugins would apply the same changes to one place. To prevent that:

- **The rojo-flow server only serves the rojo-flow plugin.** Every request has to carry a `Rojo-Flow: 1` header, which only the rojo-flow plugin sends. Anything else gets an HTTP 403 with "This server is run by flow for the rojo-flow plugin. Use `rojo serve` to sync by hand." If someone presses Connect in the stock plugin on a flow port, they see that message. The stock plugin's sync reminder sees no server and stays quiet.
- **The rojo-flow plugin only connects to rojo-flow servers.** It requires `rojoFlow` (the rojo-flow version) in the `/api/rojo` response and refuses any other server.

## Changes to the fork

1. **Renaming.** Rename the GitHub repo to `riesegarder/rojo-flow` (GitHub redirects the old URL). The binary becomes `rojo-flow` (a Cargo `[[bin]]` name, plus `BIN` in `release.yml`). The plugin file becomes `RojoFlowPlugin.rbxm` (`PLUGIN_FILE_NAME` in `src/cli/plugin.rs`).
2. **Version.** rojo-flow gets its own version number, starting at `1.0.0` (Rojo's own history has `v0.x` tags but no 1.x–5.x, so those never collide), and `rojo-flow --version` prints the Rojo version it's built on too: `rojo-flow 1.0.0 (Rojo 7.7.1)`.
3. **Server.** Add the `Rojo-Flow` marker check (a header, or `?flow=1` on the WebSocket URL, where Studio can't set headers), `rojoFlow` in `/api/rojo`, and the discovery listener on 34870. All of it lives in `src/web/flow.rs`.
4. **Plugin.** The headless controller with the discovery lookup, the `Rojo-Flow` marker on every request, and the `rojoFlow` check.
5. **Leftovers.** The `reconnect-forever` branch and the `v7.7.1-reconnect.1` release stay as history; nothing uses them after the revert.

## Changes to flow

- **Serving.** `serve()` starts `rojo-flow serve --port P default.project.json` instead of `rojo serve`. `rojo_listeners()` already matches process names starting with `rojo`, which includes `rojo-flow.exe`.
- **Places file.** Write and remove entries in `~/.flow/places.json` wherever slots start, stop or move.
- **Plugin check.** Replace the fork detection in `plugin_info()`, `plugin_warnings()` and `plugin_reconnects()`:
  - if `RojoFlowPlugin.rbxm` is missing or older than `rojo-flow --version`, run `rojo-flow plugin install` and say Studio needs a restart,
  - `plugin_reconnects()` is true whenever the plugin is present.
- **Unchanged.** `rojo sourcemap` and the rest of setup keep using the project's stock `rojo`.
- **Later: opening Studio.** `flow up` opens the slot's place if Studio doesn't already have it open (the existing Studio MCP connection can tell). The plugin then connects within about 3 seconds of the place loading. Launching Studio into a place needs its universe id as well as the place id. Flow would have to store it per slot, or look it up once through Open Cloud.

## Installing and updating

- **Install.** Pin it once per machine: `rokit add --global riesegarder/rojo-flow`, then `rokit trust riesegarder/rojo-flow`. Projects' `rokit.toml` files keep stock `rojo-rbx/rojo`, so teammates never see rojo-flow.
- **Updating the plugin.** Flow installs and updates the plugin itself (see "Changes to flow"), so a new machine only needs rokit.
- **New Rojo release.** Merge the upstream tag into the fork and release a new rojo-flow version.
  - The only hard break is a protocol bump. Even then, rojo-flow's server and plugin can't disagree, because they ship together.
  - Upgrade rojo-flow when a project moves to a Rojo version whose project-file format rojo-flow's server doesn't understand yet.

## Undoing the current setup

1. wanted-opb, CB3, zgg: `rokit.toml` back to `rojo-rbx/rojo@7.7.1` (not committed yet).
2. roblox-template: drop the `rojo-rbx/rojo` → fork pin from branch `rojo-reconnect-plugin`. Keep "setup installs the plugin" if you still want it.
3. Each machine: run `rojo plugin install` with stock Rojo, then restart Studio.
4. Flow 1.2.0's fork detection is replaced by the plugin check above.

## Open questions

- **Discovery port 34870.** Is it free on every machine? Flow should also add it to the ports it never hands out (`other_ports()`).
- **Main place.** v1 serves slots only. Should the main place (`servePort`) ever be served by rojo-flow?
- **Auto-accepting the initial sync.** Is there ever Studio-only content in a slot place that this would overwrite?
- **Universe ids** for opening Studio: store them per slot, or look them up?
- **Plugin updates.** Studio only loads a new plugin on restart. Is a printed warning enough, or should `flow up` refuse to continue until Studio has restarted?
