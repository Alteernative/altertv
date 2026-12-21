-- AlterTV picture-in-picture controls (macOS).
--
-- mpv draws these inside its own video window while AlterTV is in picture in
-- picture: a "back to AlterTV" button top left, and play/pause, mute and a
-- volume slider along the bottom. They appear when the pointer moves over the
-- window and fade out after a moment. The app turns them on and off with
-- `script-message altertv-pip-mode on|off`; outside picture in picture the
-- script draws nothing and binds nothing.
--
-- Clicks on the controls use mpv input sections with a mouse area, so they do
-- not start a window drag; anywhere else the window still drags, and a
-- double-click still returns to the app.

local EXIT_MESSAGE = "altertv-pip-exit"
local HIDE_AFTER = 2.5 -- seconds without pointer movement
local VOL_STEP = 5

local AMBER = "00B0FF" -- #FFB000 as ASS BGR
local WHITE = "FFFFFF"
local BLACK = "000000"

local active = false
local visible = false
local hide_timer = nil
local dragging_vol = false
local mouse = { x = -1, y = -1, hover = false }
local W, H, S = 0, 0, 1
local L = nil -- layout, in OSD pixels
local ov = mp.create_osd_overlay("ass-events")

-- geometry ------------------------------------------------------------------

local function inside(r, x, y)
    return r and x >= r[1] and x <= r[3] and y >= r[2] and y <= r[4]
end

local function layout()
    local d = mp.get_property_native("osd-dimensions") or {}
    W, H = d.w or 0, d.h or 0
    S = mp.get_property_number("display-hidpi-scale", 1) or 1
    if W <= 0 or H <= 0 then
        L = nil
        return
    end
    local s, m, b = S, 8 * S, 30 * S
    local bar_h = 42 * s
    local y0 = H - bar_h
    local cy = y0 + bar_h / 2
    L = {
        back = { m, m, m + b, m + b },
        bar = { 0, y0, W, H },
        play = { m, cy - b / 2, m + b, cy + b / 2 },
        mute = { m + b + 4 * s, cy - b / 2, m + 2 * b + 4 * s, cy + b / 2 },
    }
    -- a short slider right after the mute button (a full-width line reads as a timeline)
    local sx0 = L.mute[3] + 10 * s
    local sx1 = math.min(sx0 + 80 * s, W - 16 * s)
    if sx1 - sx0 >= 40 * s then
        L.slider = { sx0, cy - 10 * s, sx1, cy + 10 * s }
    end
    L.cy = cy
end

-- drawing -------------------------------------------------------------------

-- An event that fills `path` (ASS drawing commands in OSD pixels).
local function fill(path, color, alpha)
    return string.format("{\\an7\\pos(0,0)\\bord0\\shad0\\1c&H%s&\\1a&H%s&\\p1}%s{\\p0}", color, alpha or "00", path)
end

-- An event that strokes `path` with a line `width` pixels wide.
local function stroke(path, color, width)
    return string.format("{\\an7\\pos(0,0)\\bord%.1f\\shad0\\3c&H%s&\\1a&HFF&\\p1}%s{\\p0}", width / 2, color, path)
end

local function rect(x0, y0, x1, y1)
    return string.format("m %.1f %.1f l %.1f %.1f l %.1f %.1f l %.1f %.1f", x0, y0, x1, y0, x1, y1, x0, y1)
end

local function circle(cx, cy, r)
    local k = 0.5523 * r
    return string.format(
        "m %.1f %.1f b %.1f %.1f %.1f %.1f %.1f %.1f b %.1f %.1f %.1f %.1f %.1f %.1f b %.1f %.1f %.1f %.1f %.1f %.1f b %.1f %.1f %.1f %.1f %.1f %.1f",
        cx - r, cy,
        cx - r, cy - k, cx - k, cy - r, cx, cy - r,
        cx + k, cy - r, cx + r, cy - k, cx + r, cy,
        cx + r, cy + k, cx + k, cy + r, cx, cy + r,
        cx - k, cy + r, cx - r, cy + k, cx - r, cy)
end

-- Maps a path drawn on a 24x24 grid into the box `r`, inset to 70%.
local function icon(path, r)
    local size = (r[3] - r[1]) * 0.7
    local x0 = r[1] + (r[3] - r[1] - size) / 2
    local y0 = r[2] + (r[4] - r[2] - size) / 2
    local k = size / 24
    local out, is_x = {}, true
    for tok in path:gmatch("%S+") do
        local n = tonumber(tok)
        if n then
            out[#out + 1] = string.format("%.1f", is_x and (x0 + n * k) or (y0 + n * k))
            is_x = not is_x
        else
            out[#out + 1] = tok
            is_x = true
        end
    end
    return table.concat(out, " ")
end

local ICONS = {
    -- "back to tab" (as in Chrome and YouTube): a window frame with an arrow
    -- pointing into its top-left corner
    back_frame = "m 3 5 l 21 5 l 21 19 l 3 19",
    back_head = "m 6.5 8 l 12.5 8 l 6.5 14",
    back_shaft = "m 10.5 10 l 16.5 16 l 15 17.5 l 9 11.5",
    play = "m 7 4 l 20 12 l 7 20",
    pause_l = "m 6 4 l 10 4 l 10 20 l 6 20",
    pause_r = "m 14 4 l 18 4 l 18 20 l 14 20",
    speaker = "m 2 9 l 6 9 l 11 4 l 11 20 l 6 15 l 2 15",
    wave1 = "m 14 8.5 b 16 10.5 16 13.5 14 15.5 l 15.4 16.9 b 18.2 14.1 18.2 9.9 15.4 7.1",
    wave2 = "m 16.8 5.6 b 20.4 9.2 20.4 14.8 16.8 18.4 l 18.2 19.8 b 22.6 15.4 22.6 8.6 18.2 4.2",
    x1 = "m 14.5 9 l 15.9 7.6 l 22.4 14.1 l 21 15.5",
    x2 = "m 21 7.6 l 22.4 9 l 15.9 15.5 l 14.5 14.1",
}

local function button_bg(r, hot)
    local cx, cy = (r[1] + r[3]) / 2, (r[2] + r[4]) / 2
    return fill(circle(cx, cy, (r[3] - r[1]) / 2), BLACK, hot and "30" or "60")
end

local function render()
    if not (active and visible and L) then
        ov:remove()
        return
    end
    local mx, my = mouse.x, mouse.y
    local paused = mp.get_property_bool("pause", false)
    local muted = mp.get_property_bool("mute", false)
    local vol = mp.get_property_number("volume", 100) or 100
    local a = {}
    local function add(s) a[#a + 1] = s end
    local function col(r) return inside(r, mx, my) and AMBER or WHITE end

    -- back to the app
    add(button_bg(L.back, inside(L.back, mx, my)))
    add(stroke(icon(ICONS.back_frame, L.back), col(L.back), (L.back[3] - L.back[1]) * 0.7 / 24 * 2))
    add(fill(icon(ICONS.back_head, L.back), col(L.back)))
    add(fill(icon(ICONS.back_shaft, L.back), col(L.back)))

    -- bottom bar
    add(fill(rect(L.bar[1], L.bar[2], L.bar[3], L.bar[4]), BLACK, "70"))
    if paused then
        add(fill(icon(ICONS.play, L.play), col(L.play)))
    else
        add(fill(icon(ICONS.pause_l, L.play), col(L.play)))
        add(fill(icon(ICONS.pause_r, L.play), col(L.play)))
    end
    add(fill(icon(ICONS.speaker, L.mute), col(L.mute)))
    if muted then
        add(fill(icon(ICONS.x1, L.mute), col(L.mute)))
        add(fill(icon(ICONS.x2, L.mute), col(L.mute)))
    else
        add(fill(icon(ICONS.wave1, L.mute), col(L.mute)))
        if vol > 50 then add(fill(icon(ICONS.wave2, L.mute), col(L.mute))) end
    end

    if L.slider then
        local x0, x1, cy = L.slider[1], L.slider[3], L.cy
        local t = 1.5 * S
        local frac = math.max(0, math.min(1, vol / 100))
        local kx = x0 + (x1 - x0) * frac
        add(fill(rect(x0, cy - t, x1, cy + t), WHITE, "A0"))
        add(fill(rect(x0, cy - t, kx, cy + t), muted and WHITE or AMBER, muted and "60" or "00"))
        add(fill(circle(kx, cy, 6 * S), WHITE))
    end

    ov.res_x, ov.res_y = W, H
    ov.data = table.concat(a, "\n")
    ov:update()
end

-- showing and hiding ---------------------------------------------------------

local function over_controls()
    return L and (inside(L.back, mouse.x, mouse.y) or inside(L.bar, mouse.x, mouse.y))
end

local function schedule_hide()
    if hide_timer then hide_timer:kill() end
    hide_timer = mp.add_timeout(HIDE_AFTER, function()
        if dragging_vol or (mouse.hover and over_controls()) then
            schedule_hide()
            return
        end
        visible = false
        render()
    end)
end

local function show()
    visible = true
    render()
    schedule_hide()
end

-- actions -------------------------------------------------------------------

local function set_volume(v)
    v = math.max(0, math.min(100, math.floor(v + 0.5)))
    mp.set_property_number("volume", v)
    if v > 0 and mp.get_property_bool("mute", false) then
        mp.set_property_bool("mute", false)
    end
end

local function volume_from_x(x)
    if not (L and L.slider) then return end
    local x0, x1 = L.slider[1], L.slider[3]
    set_volume((x - x0) / (x1 - x0) * 100)
end

local function on_slider()
    return L.slider and inside({ L.slider[1] - 8 * S, L.slider[2], L.slider[3] + 8 * S, L.slider[4] }, mouse.x, mouse.y)
end

local function on_bar_down()
    if on_slider() then
        dragging_vol = true
        volume_from_x(mouse.x)
    end
end

local function on_bar_up()
    if dragging_vol then
        dragging_vol = false
        show()
        return
    end
    -- a click can arrive as one "press" with no separate button-down
    if on_slider() then
        volume_from_x(mouse.x)
    elseif inside(L.play, mouse.x, mouse.y) then
        mp.set_property_bool("pause", not mp.get_property_bool("pause", false))
    elseif inside(L.mute, mouse.x, mouse.y) then
        mp.set_property_bool("mute", not mp.get_property_bool("mute", false))
    end
    show()
end

local function noop() end

-- input sections: each has a mouse area, which also stops window dragging there
local SECTIONS = {
    back = {
        { "mbtn_left", function() mp.commandv("script-message", EXIT_MESSAGE) end, noop },
        { "mbtn_left_dbl", noop },
    },
    bar = {
        { "mbtn_left", function() on_bar_up() end, function() on_bar_down() end },
        { "mbtn_left_dbl", noop },
    },
}

local function wheel(dir)
    return function()
        set_volume((mp.get_property_number("volume", 100) or 100) + dir * VOL_STEP)
        show()
    end
end

local function update_areas()
    for name in pairs(SECTIONS) do
        local sec = "altertv-pip-" .. name
        local r = active and visible and L and L[name]
        if r then
            mp.set_mouse_area(r[1], r[2], r[3], r[4], sec)
        else
            mp.set_mouse_area(0, 0, 0, 0, sec)
        end
    end
end

local function set_active(on)
    if on == active then return end
    active = on
    for name, list in pairs(SECTIONS) do
        local sec = "altertv-pip-" .. name
        if on then
            mp.set_key_bindings(list, sec, "force")
            mp.enable_key_bindings(sec)
        else
            mp.disable_key_bindings(sec)
        end
    end
    if on then
        mp.add_forced_key_binding("WHEEL_UP", "altertv-pip-wheel-up", wheel(1))
        mp.add_forced_key_binding("WHEEL_DOWN", "altertv-pip-wheel-down", wheel(-1))
        layout()
        show()
    else
        mp.remove_key_binding("altertv-pip-wheel-up")
        mp.remove_key_binding("altertv-pip-wheel-down")
        dragging_vol = false
        visible = false
        if hide_timer then hide_timer:kill() end
        render()
    end
    update_areas()
end

-- events ----------------------------------------------------------------------

mp.register_script_message("altertv-pip-mode", function(mode)
    set_active(mode == "on")
end)

mp.observe_property("mouse-pos", "native", function(_, p)
    if not p then return end
    local moved = p.x ~= mouse.x or p.y ~= mouse.y
    mouse.x, mouse.y, mouse.hover = p.x, p.y, p.hover
    if not active then return end
    if dragging_vol then
        volume_from_x(p.x)
    end
    if p.hover and moved then
        show()
    elseif not p.hover and not dragging_vol then
        visible = false
        render()
    else
        render()
    end
    update_areas()
end)

mp.observe_property("osd-dimensions", "native", function()
    if not active then return end
    layout()
    render()
    update_areas()
end)

for _, prop in ipairs({ "pause", "mute", "volume" }) do
    mp.observe_property(prop, "native", function()
        if active then render() end
    end)
end
