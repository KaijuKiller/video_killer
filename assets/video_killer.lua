--[==========================================================================[
 video_killer.lua : control interface used by the video_killer TUI.

 Installed automatically by video_killer into VLC's user lua/intf directory
 and started with:  vlc -I luaintf --lua-intf=video_killer ...

 Environment:
   VK_CMD          path of a command file the TUI appends lines to
   VK_OSD          "1" = draw the auto-hiding progress bar on the video
   VK_OSD_TIMEOUT  seconds the progress bar stays visible after a key press

 Every ~40ms a status line is written to stdout:
   VKSTAT <time_us> <length_us> <state> <volume> <fullscreen>
 and whenever the playing item changes (and once a second):
   VKITEM <uri>
--]==========================================================================]

local cmd_path    = os.getenv("VK_CMD")
local osd_enabled = os.getenv("VK_OSD") == "1"
local osd_timeout = (tonumber(os.getenv("VK_OSD_TIMEOUT") or "3") or 3) * 1000000

local libvlc      = vlc.object.libvlc()
local offset      = 0
local show_until  = 0
local osd_visible = false
local chan_txt    = nil

local function now() return vlc.misc.mdate() end

local function fmt(us)
    local s = math.floor((us or 0) / 1000000)
    local h = math.floor(s / 3600)
    local m = math.floor((s % 3600) / 60)
    s = s % 60
    if h > 0 then return string.format("%d:%02d:%02d", h, m, s) end
    return string.format("%02d:%02d", m, s)
end

local function input() return vlc.object.input() end

local function get_time()
    local i = input()
    if not i then return 0, 0 end
    local ok_t, t = pcall(vlc.var.get, i, "time")
    local ok_l, l = pcall(vlc.var.get, i, "length")
    return (ok_t and t) or 0, (ok_l and l) or 0
end

local function show_osd()
    show_until = now() + osd_timeout
end

-- Track to play after the current one (continuous audio playback). Kept
-- pending until an item is playing: before that VLC has no "current" item
-- and the queue cannot be edited safely.
local pending_next = nil

local function apply_next()
    if pending_next == nil or not vlc.object.input() then return end
    local cur = vlc.playlist.current()
    if not cur or cur < 0 then return end
    local pl = vlc.playlist.get("playlist", false)
    if pl and pl.children then
        for _, c in ipairs(pl.children) do
            if c.id ~= cur then pcall(vlc.playlist.delete, c.id) end
        end
    end
    if pending_next ~= "" then vlc.playlist.enqueue({ { path = pending_next } }) end
    pending_next = nil
end

local function handle(line)
    local cmd, arg = line:match("^(%S+)%s*(.-)%s*$")
    if not cmd then return end
    local i = input()
    if cmd == "pause" then
        vlc.playlist.pause()
        show_osd()
    elseif cmd == "seek" and i then
        local secs = tonumber(arg)
        if secs then
            if secs < 0 then secs = 0 end
            vlc.var.set(i, "time", math.floor(secs * 1000000))
        end
        show_osd()
    elseif cmd == "vol" then
        local v = tonumber(arg)
        if v then vlc.volume.set(math.floor(v)) end
        show_osd()
    elseif cmd == "eq" then
        local b, v = arg:match("^(%S+)%s+(%S+)$")
        if b and v then pcall(vlc.equalizer.equalizerset, tonumber(b), tonumber(v)) end
    elseif cmd == "preamp" then
        local v = tonumber(arg)
        if v then pcall(vlc.equalizer.preampset, v) end
    elseif cmd == "fullscreen" then
        pcall(vlc.video.fullscreen)
        show_osd()
    elseif cmd == "zoom" then
        local z = tonumber(arg)
        local vo = vlc.object.vout()
        if z and vo then
            pcall(vlc.var.set, vo, "autoscale", false)
            pcall(vlc.var.set, vo, "zoom", z)
        end
    elseif cmd == "osd" then
        show_osd()
    elseif cmd == "setnext" then
        -- Applied once VLC is really playing an item (see apply_next).
        pending_next = arg
    elseif cmd == "next" then
        vlc.playlist.next()
        show_osd()
    elseif cmd == "prev" then
        vlc.playlist.prev()
        show_osd()
    elseif cmd == "random" then
        -- VLC 3 takes the strings "on" / "off" here (not booleans)
        pcall(vlc.playlist.random, arg == "on" and "on" or "off")
    elseif cmd == "loop" then
        -- off | all | one
        pcall(vlc.playlist.loop, arg == "all" and "on" or "off")
        pcall(vlc.playlist.repeat_, arg == "one" and "on" or "off")
    elseif cmd == "quit" then
        vlc.misc.quit()
    end
end

local function read_commands()
    if not cmd_path then return end
    local f = io.open(cmd_path, "r")
    if not f then return end
    f:seek("set", offset)
    local data = f:read("*a")
    f:close()
    if not data or #data == 0 then return end
    local last = data:match(".*\n()")
    if not last then return end
    local complete = data:sub(1, last - 1)
    offset = offset + #complete
    for line in complete:gmatch("[^\n]+") do
        local ok, err = pcall(handle, line)
        if not ok then vlc.msg.warn("video_killer: " .. tostring(err)) end
    end
end

-- Any key pressed inside the video window makes the progress bar re-appear.
-- VLC stores the last key in the libvlc "key-pressed" variable; we read it
-- and reset it to 0 (key 0 maps to no action) so repeated keys are seen too.
local function poll_keys()
    local ok, k = pcall(vlc.var.get, libvlc, "key-pressed")
    if ok and k and k ~= 0 then
        show_osd()
        pcall(vlc.var.set, libvlc, "key-pressed", 0)
    end
end

-- Bar length in characters; the TUI picks it from the video aspect ratio so
-- VLC never wraps the line.
local BAR_CELLS = math.max(8, math.min(60, tonumber(os.getenv("VK_BAR_CELLS") or "30") or 30))

local function progress_text(t, l)
    local frac = 0
    if l and l > 0 then frac = math.min(1, math.max(0, t / l)) end
    local k = math.floor(frac * (BAR_CELLS - 1) + 0.5)
    local bar = string.rep("━", k) .. "●" .. string.rep("─", BAR_CELLS - 1 - k)
    local state = vlc.playlist.status()
    local icon = (state == "paused") and "❚❚" or "▶"
    if BAR_CELLS < 18 then
        -- narrow (portrait) video: stack elapsed, bar and length
        return string.format("%s %s\n%s\n%s", icon, fmt(t), bar, fmt(l))
    end
    return string.format("%s  %s / %s\n%s", icon, fmt(t), fmt(l), bar)
end

local function draw_osd()
    if not vlc.object.vout() then
        chan_txt, osd_visible = nil, false
        return
    end
    if not chan_txt then
        chan_txt = vlc.osd.channel_register()
        show_osd() -- show the bar when the video window first appears
    end
    poll_keys()
    if now() < show_until then
        local t, l = get_time()
        pcall(vlc.osd.channel_clear, chan_txt)
        pcall(vlc.osd.message, progress_text(t, l), chan_txt, "bottom", 400000)
        osd_visible = true
    elseif osd_visible then
        pcall(vlc.osd.channel_clear, chan_txt)
        osd_visible = false
    end
end

local function fullscreen_state()
    local vout = vlc.object.vout()
    if not vout then return 0 end
    local ok, fs = pcall(vlc.var.get, vout, "fullscreen")
    return (ok and fs) and 1 or 0
end

local function current_uri()
    local ok, it = pcall(vlc.input.item)
    if not ok or not it then return nil end
    local ok2, u = pcall(it.uri, it)
    if ok2 then return u end
    return nil
end

local last_uri = nil
local tick = 0
local should_die = vlc.misc.should_die or function() return false end
while not should_die() do
    read_commands()
    pcall(apply_next)
    local uri = current_uri()
    if uri and (uri ~= last_uri or tick % 25 == 0) then
        if uri ~= last_uri and last_uri ~= nil then show_osd() end
        last_uri = uri
        io.stdout:write("VKITEM " .. uri .. "\n")
    end
    if osd_enabled then
        -- the OSD is redrawn every 200ms; the status line every 40ms
        if tick % 5 == 0 then pcall(draw_osd) else pcall(poll_keys) end
    end
    local t, l = get_time()
    local state = vlc.playlist.status() or "stopped"
    local vol = vlc.volume.get() or 0
    io.stdout:write(string.format("VKSTAT %d %d %s %d %d\n",
        math.floor(t), math.floor(l), state, math.floor(vol), fullscreen_state()))
    io.stdout:flush()
    tick = tick + 1
    vlc.misc.mwait(now() + 40000)
end
