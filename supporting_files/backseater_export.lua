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

local function num(v, d) if type(v) == "number" then return v end return d or 0 end

-- F-16C telelight panel (eyebrow warning lights): cockpit argument numbers, from
-- Mods/aircraft/F-16C/Cockpit/Scripts/MainPanel/lamps.lua. Value is ~1 when lit, 0 when off.
local TELELIGHT_ARGS = {
    eng_fire = 126, engine = 127, hyd_oil_press = 129, flcs = 130,
    dbu_on = 131, to_ldg_config = 133, canopy = 134, oxy_low = 135,
}

-- Returns a table of lamp values, or nil if this is not the F-16 or the panel is unavailable.
local function telelights(aircraft)
    if not (aircraft and string.find(aircraft, "F-16", 1, true)) or not GetDevice then return nil end
    local panel = GetDevice(0)
    if not panel then return nil end
    pcall(function() panel:update_arguments() end)
    local out = {}
    for name, arg in pairs(TELELIGHT_ARGS) do
        local ok, v = pcall(function() return panel:get_argument_value(arg) end)
        if ok and type(v) == "number" and v == v and v ~= math.huge and v ~= -math.huge then out[name] = v end
    end
    return out
end

local function snapshot()
    local self_data = LoGetSelfData() or {}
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
        gear = LoGetMechInfo and LoGetMechInfo().gear and LoGetMechInfo().gear.value,
        telelights = telelights(self_data.Name),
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
