-- Backseater telemetry exporter (chain-safe: wraps any existing Export hooks).
-- Install: add this line to the END of Saved Games\DCS\Scripts\Export.lua:
--   pcall(function() local l=require('lfs'); dofile(l.writedir()..[[Scripts\backseater_export.lua]]) end)
-- Sends one JSON datagram per ~0.1 s to 127.0.0.1:7779.

local socket = require("socket")
local udp = socket.udp()
udp:settimeout(0)
udp:setpeername("127.0.0.1", 7779)

local INTERVAL = 0.1
local last = 0

local prev_start, prev_after, prev_stop = LuaExportStart, LuaExportAfterNextFrame, LuaExportStop

-- Call f, returning nil instead of raising. One misbehaving DCS API must not take the
-- whole telemetry packet down with it.
local function safe(f, ...)
    if type(f) ~= "function" then return nil end
    local ok, v = pcall(f, ...)
    if ok then return v end
    return nil
end

local function num(v, d) if type(v) == "number" then return v end return d or 0 end

-- F-16C warning lamps: cockpit argument numbers, from
-- Mods/aircraft/F-16C/Cockpit/Scripts/MainPanel/lamps.lua. Value is ~1 when lit, 0 when off.
local LAMP_ARGS = {
    -- telelight panel (eyebrow warning lights)
    eng_fire = 126, engine = 127, hyd_oil_press = 129, flcs = 130,
    dbu_on = 131, to_ldg_config = 133, canopy = 134, oxy_low = 135,
    -- caution panel
    flcs_fault = 630, engine_fault = 631, avionics_fault = 632, seat_not_armed = 633,
    elec_sys = 634, sec = 635, equip_hot = 636, nws_fail = 637, probe_heat = 638,
    fuel_oil_hot = 639, radar_alt = 640, anti_skid = 641, cadc = 642, inlet_icing = 643,
    iff = 644, hook = 645, stores_config = 646, overheat = 647, nuclear = 648,
    obogs = 649, atf_not_engaged = 650, cabin_press = 653, fwd_fuel_low = 654,
    aft_fuel_low = 658,
}

-- Returns a table of lamp values, or nil if this is not the F-16 or the panel is unavailable.
local function lamps(aircraft)
    if not (aircraft and string.find(aircraft, "F-16", 1, true)) or not GetDevice then return nil end
    local panel = GetDevice(0)
    if not panel then return nil end
    pcall(function() panel:update_arguments() end)
    local out = {}
    for name, arg in pairs(LAMP_ARGS) do
        local ok, v = pcall(function() return panel:get_argument_value(arg) end)
        if ok and type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge then out[name] = v end
    end
    return out
end

-- Radar warning receiver: how many emitters are just scanning us, tracking/locking us,
-- or guiding a missile at us. nil if the aircraft doesn't report it.
local function rwr()
    if not LoGetTWSInfo then return nil end
    local ok, info = pcall(LoGetTWSInfo)
    if not ok or type(info) ~= "table" or type(info.Emitters) ~= "table" then return nil end
    local scan, lock, missile = 0, 0, 0
    for _, e in pairs(info.Emitters) do
        local s = e.SignalType
        if s == "missile_radio_guided" then missile = missile + 1
        elseif s == "lock" or s == "track_while_scan" then lock = lock + 1
        else scan = scan + 1 end
    end
    return { scan = scan, lock = lock, missile = missile }
end

-- Gun rounds left, weapons left (missiles and bombs) and other stores left (tanks, pods).
local function ordnance()
    if not LoGetPayloadInfo then return {} end
    local ok, p = pcall(LoGetPayloadInfo)
    if not ok or type(p) ~= "table" then return {} end
    local weapons, stores = 0, 0
    for _, st in pairs(p.Stations or {}) do
        local count = tonumber(st.count) or 0
        if st.container then
            stores = stores + count
        elseif st.weapon and st.weapon.level1 == 4 then
            weapons = weapons + count
        else
            stores = stores + count
        end
    end
    return { rounds = p.Cannon and p.Cannon.shells, weapons = weapons, stores = stores }
end

-- Nearby aircraft (nearest first), from the sim's ground truth. Rescanned about once a
-- second because walking every world object is not cheap; the cached list rides along
-- in every packet. Rust decides what is worth saying (range, visual limits, timing).
-- `gs` is the contact's ground speed in m/s from model-time position changes, or -1
-- until it has been seen twice, so the Rust side can ignore parked and taxiing aircraft.
local CONTACT_RANGE_M = 46300 -- ~25 nm
local CONTACT_MAX = 8
local contacts_at, contacts_cache = 0, nil
local prev_pos, prev_mt = {}, nil

local function side_of(own, other)
    if own == nil or other == nil or own == 0 or other == 0 then return "neutral" end
    if own == other then return "friend" end
    return "hostile"
end

local function contacts(self_data)
    local now = socket.gettime()
    if now - contacts_at < 1.0 then return contacts_cache end
    contacts_at = now

    local sp = self_data.Position
    local objs = LoGetWorldObjects and LoGetWorldObjects() or nil
    if type(objs) ~= "table" or type(sp) ~= "table" or not sp.x then
        contacts_cache = nil
        return nil
    end
    local mt = LoGetModelTime()
    local dt = prev_mt and (mt - prev_mt) or nil
    if dt and dt < 0.5 then return contacts_cache end -- paused: keep the last list

    local own = self_data.CoalitionID or self_data.Coalition
    local list, seen = {}, {}
    for id, o in pairs(objs) do
        local p = o.Position
        if type(o.Type) == "table" and o.Type.level1 == 1 and o.LatLongAlt and p and p.x then
            seen[id] = { x = p.x, z = p.z }
            local dx, dz = p.x - sp.x, p.z - sp.z
            local d = math.sqrt(dx * dx + dz * dz)
            if d > 3 and d <= CONTACT_RANGE_M then -- d > 3 drops our own jet
                local gs = -1
                local pp = prev_pos[id]
                if pp and dt then
                    gs = math.sqrt((p.x - pp.x) ^ 2 + (p.z - pp.z) ^ 2) / dt
                end
                list[#list + 1] = {
                    id = tostring(id),
                    type = o.Name,
                    side = side_of(own, o.CoalitionID or o.Coalition),
                    lat = o.LatLongAlt.Lat,
                    lon = o.LatLongAlt.Long,
                    alt_m = o.LatLongAlt.Alt,
                    gs = gs,
                    d = d,
                    px = p.x,
                    pz = p.z,
                }
            end
        end
    end
    prev_pos, prev_mt = seen, mt
    table.sort(list, function(a, b) return a.d < b.d end)
    for i = #list, CONTACT_MAX + 1, -1 do list[i] = nil end
    for _, c in ipairs(list) do
        -- Height above the terrain under the contact; omitted if the terrain query fails.
        local ground = safe(LoGetAltitude, c.px, c.pz)
        if type(ground) == "number" and type(c.alt_m) == "number" then c.agl_m = c.alt_m - ground end
        c.d, c.px, c.pz = nil, nil, nil
    end
    contacts_cache = (#list > 0) and list or nil -- an empty list is omitted, not sent as {}
    return contacts_cache
end

local function snapshot()
    local self_data = LoGetSelfData() or {}
    local mech = safe(LoGetMechInfo) or {}
    local ord = safe(ordnance) or {}
    local snares = safe(LoGetSnares) or {}
    local pos = self_data.Position or {}
    local adi = LoGetADIPitchBankYaw and { LoGetADIPitchBankYaw() } or {}
    local eng = LoGetEngineInfo and LoGetEngineInfo() or {}
    local fuel = eng.fuel_internal
    local vel = LoGetVectorVelocity and LoGetVectorVelocity() or {x = 0, y = 0, z = 0}
    local h = self_data.Heading or 0 -- radians clockwise from north; x = north, z = east
    local t = {
        gs_ms = math.sqrt(vel.x * vel.x + vel.z * vel.z),
        fwd_ms = vel.x * math.cos(h) + vel.z * math.sin(h),
        t = LoGetModelTime(),
        aircraft = self_data.Name,
        lat = self_data.LatLongAlt and self_data.LatLongAlt.Lat,
        lon = self_data.LatLongAlt and self_data.LatLongAlt.Long,
        alt_msl_m = LoGetAltitudeAboveSeaLevel(),
        alt_agl_m = LoGetAltitudeAboveGroundLevel(),
        ias_ms = LoGetIndicatedAirSpeed(),
        tas_ms = LoGetTrueAirSpeed(),
        mach = LoGetMachNumber(),
        aoa_deg = LoGetAngleOfAttack() and math.deg(LoGetAngleOfAttack()),
        vvi_ms = LoGetVerticalVelocity(),
        pitch_deg = adi[1] and math.deg(adi[1]),
        bank_deg = adi[2] and math.deg(adi[2]),
        heading_deg = self_data.Heading and math.deg(self_data.Heading),
        g = LoGetAccelerationUnits() and LoGetAccelerationUnits().y,
        fuel_internal = fuel,
        rpm_left = eng.RPM and eng.RPM.left,
        fuel_flow = eng.FuelConsumption and eng.FuelConsumption.left,
        gear = mech.gear and mech.gear.value,
        speedbrake = mech.speedbrakes and mech.speedbrakes.value,
        gun_rounds = ord.rounds,
        weapons = ord.weapons,
        stores = ord.stores,
        chaff = snares.chaff,
        flare = snares.flare,
        rwr = safe(rwr),
        lamps = safe(lamps, self_data.Name),
        contacts = safe(contacts, self_data),
    }
    return t
end

local function encode(v)
    local ty = type(v)
    if ty == "number" then
        if v ~= v or v == math.huge or v == -math.huge then return "null" end
        return string.format("%.6g", v)
    elseif ty == "string" then
        return '"' .. v:gsub('[%c"\\]', function(c) return string.format("\\u%04x", c:byte()) end) .. '"'
    elseif ty == "boolean" then return tostring(v)
    elseif ty == "table" then
        if v[1] ~= nil then -- a list
            local items = {}
            for i = 1, #v do items[i] = encode(v[i]) end
            return "[" .. table.concat(items, ",") .. "]"
        end
        local parts = {}
        for k, val in pairs(v) do parts[#parts + 1] = '"' .. k .. '":' .. encode(val) end
        return "{" .. table.concat(parts, ",") .. "}"
    end
    return "null"
end

local function send()
    local ok, t = pcall(snapshot)
    if not ok then return end
    local parts = {}
    for k, v in pairs(t) do parts[#parts + 1] = '"' .. k .. '":' .. encode(v) end
    udp:send("{" .. table.concat(parts, ",") .. "}")
end

local sent = 0

LuaExportStart = function()
    if prev_start then pcall(prev_start) end
    log.write("BACKSEATER", log.INFO, "telemetry exporter active -> udp 127.0.0.1:7779")
end

LuaExportAfterNextFrame = function()
    if prev_after then pcall(prev_after) end
    local now = socket.gettime()
    if now - last >= INTERVAL then
        last = now
        send()
        sent = sent + 1
        if sent == 1 then log.write("BACKSEATER", log.INFO, "first telemetry packet sent") end
    end
end

LuaExportStop = function()
    if prev_stop then pcall(prev_stop) end
    udp:close()
end

log.write("BACKSEATER", log.INFO, "backseater_export.lua loaded")
