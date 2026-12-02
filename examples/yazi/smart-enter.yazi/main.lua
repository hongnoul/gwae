--- @sync entry
return {
	entry = function()
		local h = cx.active.current.hovered
		if not h then
			return
		end
		if not h.cha.is_dir then
			ya.emit("open", { hovered = true })
		elseif os.getenv("GWAE_PANE") then
			local bin = os.getenv("GWAE_BIN") or "gwae"
			ya.emit("shell", {
				"cd " .. ya.quote(tostring(h.url)) .. " && " .. ya.quote(bin) .. " spawn --focus >/dev/null 2>&1",
				orphan = true,
			})
		else
			ya.emit("enter", {})
		end
	end,
}
