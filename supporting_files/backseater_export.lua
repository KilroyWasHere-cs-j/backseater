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
