--!strict
-- Gun Fu VISE pose worker.
--
-- Runtime::on_host_event parses the host transport as JSON. Producers therefore
-- send each ASCII packet as one JSON string; this callback receives the decoded
-- string, not a dense array/object representation of the pose rows.
-- Host event listeners run on the script tick thread with native access.

local POSE_HEADER_BYTES = 46 -- G1 + generation + handle_lo + handle_hi + row count
local POSE_ROW_BYTES = 36 -- bone index + four IEEE float32 bit patterns
local CLEAR_PACKET_BYTES = 10 -- C1 + generation
local MAX_PACKET_BYTES = 4096
local MAX_POSE_ROWS = 101
local UINT32_MAX = 4294967295
local ERROR_LOG_INTERVAL_MS = 1000
local ZERO_HANDLE = string.rep("0", 32)

type Rotation = {
    x: number,
    y: number,
    z: number,
    w: number,
}

type PoseRow = {
    bone: number,
    rot: Rotation,
}

type PosePacket = {
    generation: number,
    handle: string,
    rows: {PoseRow},
}

type ClearPacket = {
    generation: number,
}

local shared_options = {
    weight = 1.0,
    additive = false,
    ttl_ms = 250,
}

-- Only the two fixed actor lanes are retained, so packet volume cannot grow
-- this state without bound. A generation of zero is valid initially.
local latest_generation: { [string]: number } = {
    player = -1,
    target = -1,
}
local last_accepted_log: { [string]: number } = {
    player = -1,
    target = -1,
}
local invalid_before = -1
local unloading = false

local last_error_ms: number? = nil
local suppressed_error_count = 0

local function report_error(message: string)
    local now_ms = vise.perf.now_ms()
    local previous_ms = last_error_ms
    if previous_ms ~= nil and now_ms >= previous_ms and now_ms - previous_ms < ERROR_LOG_INTERVAL_MS then
        suppressed_error_count += 1
        return
    end

    local suffix = ""
    if suppressed_error_count > 0 then
        suffix = " (" .. tostring(suppressed_error_count) .. " earlier errors suppressed)"
        suppressed_error_count = 0
    end
    last_error_ms = now_ms
    -- Logging is isolated too: an error reporter must not escape into VISE's
    -- host-event dispatcher. Do not include the packet or dense row data.
    pcall(vise.log, "gunfu_pose: " .. string.sub(message, 1, 192) .. suffix)
end

local function short_error(value: any): string
    return string.sub(tostring(value), 1, 160)
end

-- Accept lowercase protocol hex only. Keeping this as byte arithmetic avoids
-- relying on bit32 and also avoids precision loss for the 64-bit handle halves.
local function hex_nibble(byte: number?): number?
    if byte == nil then
        return nil
    end
    if byte >= 48 and byte <= 57 then -- 0..9
        return byte - 48
    end
    if byte >= 97 and byte <= 102 then -- a..f
        return byte - 87
    end
    return nil
end

local function is_lower_hex(text: string, start: number, length: number): boolean
    local finish = start + length - 1
    for index = start, finish do
        if hex_nibble(string.byte(text, index)) == nil then
            return false
        end
    end
    return true
end

-- All numeric fields passed here are at most eight hex digits (uint32), which
-- Luau numbers represent exactly. The 16-digit handle halves are validated as
-- text instead and are never converted to numbers.
local function decode_hex(text: string, start: number, length: number): (boolean, number)
    if length < 1 or length > 8 then
        return false, 0
    end
    local value = 0
    local finish = start + length - 1
    for index = start, finish do
        local digit = hex_nibble(string.byte(text, index))
        if digit == nil then
            return false, 0
        end
        value = value * 16 + digit
    end
    return true, value
end

-- VISE opens Luau's string and buffer libraries. buffer.writeu32/readf32 use
-- little-endian storage, so this reinterprets the bits without numeric float
-- conversion or any bit-library assumption. Decoding is synchronous and this
-- single scratch buffer is never live across a native call.
local float_scratch = buffer.create(4)

local function decode_float(text: string, start: number): (boolean, number)
    local ok, bits = decode_hex(text, start, 8)
    if not ok then
        return false, 0
    end
    buffer.writeu32(float_scratch, 0, bits)
    return true, buffer.readf32(float_scratch, 0)
end

local function is_finite(value: number): boolean
    return value == value and value ~= math.huge and value ~= -math.huge
end

local function decode_pose(payload: any): (PosePacket?, string?)
    if type(payload) ~= "string" then
        return nil, "pose payload is not a string"
    end
    local text = payload :: string
    if #text > MAX_PACKET_BYTES then
        return nil, "pose packet exceeds 4096 bytes"
    end
    if #text < POSE_HEADER_BYTES then
        return nil, "pose packet has a truncated header"
    end
    if string.sub(text, 1, 2) ~= "G1" then
        return nil, "pose packet has bad magic"
    end

    local generation_ok, generation = decode_hex(text, 3, 8)
    if not generation_ok then
        return nil, "pose generation is not 8 lowercase hex digits"
    end
    if not is_lower_hex(text, 11, 32) then
        return nil, "pose handle is not 32 lowercase hex digits"
    end
    local handle = string.sub(text, 11, 42)
    if handle == ZERO_HANDLE then
        -- read_pose_ped rejects a zero handle; reject it before entering VISE.
        return nil, "pose handle is zero"
    end

    local count_ok, row_count = decode_hex(text, 43, 4)
    if not count_ok then
        return nil, "pose row count is not 4 lowercase hex digits"
    end
    if row_count > MAX_POSE_ROWS then
        return nil, "pose packet exceeds 101 rows"
    end
    local expected_bytes = POSE_HEADER_BYTES + row_count * POSE_ROW_BYTES
    if #text ~= expected_bytes then
        return nil, "pose packet length does not match its row count"
    end

    local rows: {PoseRow} = {}
    for row_index = 1, row_count do
        local row_start = POSE_HEADER_BYTES + 1 + (row_index - 1) * POSE_ROW_BYTES
        local bone_ok, bone = decode_hex(text, row_start, 4)
        local x_ok, x = decode_float(text, row_start + 4)
        local y_ok, y = decode_float(text, row_start + 12)
        local z_ok, z = decode_float(text, row_start + 20)
        local w_ok, w = decode_float(text, row_start + 28)
        if not (bone_ok and x_ok and y_ok and z_ok and w_ok) then
            return nil, "pose row " .. tostring(row_index) .. " contains invalid lowercase hex"
        end
        if not (is_finite(x) and is_finite(y) and is_finite(z) and is_finite(w)) then
            return nil, "pose row " .. tostring(row_index) .. " contains a non-finite rotation"
        end
        rows[row_index] = {
            bone = bone,
            rot = { x = x, y = y, z = z, w = w },
        }
    end

    return {
        generation = generation,
        handle = handle,
        rows = rows,
    }, nil
end

local function decode_clear(payload: any): (ClearPacket?, string?)
    if type(payload) ~= "string" then
        return nil, "clear payload is not a string"
    end
    local text = payload :: string
    if #text ~= CLEAR_PACKET_BYTES then
        return nil, "clear packet must be exactly 10 bytes"
    end
    if string.sub(text, 1, 2) ~= "C1" then
        return nil, "clear packet has bad magic"
    end
    local generation_ok, generation = decode_hex(text, 3, 8)
    if not generation_ok then
        return nil, "clear generation is not 8 lowercase hex digits"
    end
    return { generation = generation }, nil
end

local function clear_all_poses(context: string)
    local ok, result, message = pcall(vise.anim.pose.clear_all)
    if not ok then
        report_error(context .. " clear_all raised " .. short_error(result))
    elseif result ~= true then
        report_error(context .. " clear_all failed " .. short_error(message or result))
    end
end

local function handle_pose(actor: string, payload: any)
    if unloading then
        return
    end
    local packet, reason = decode_pose(payload)
    if packet == nil then
        report_error(actor .. " pose: " .. (reason or "malformed packet"))
        return
    end

    local generation = packet.generation
    if generation <= invalid_before then
        return
    end
    local latest = latest_generation[actor]
    if latest ~= nil and generation < latest then
        return
    end
    -- Record the newest accepted wire generation before calling out. A failed
    -- native call must not make an older packet eligible on a later event.
    latest_generation[actor] = generation

    local ok, result, message = pcall(
        vise.anim.pose.set_many,
        packet.handle, -- Preserve the exact 32-lowercase-hex lo+hi handle string.
        packet.rows,
        shared_options
    )
    if not ok then
        report_error(actor .. " set_many raised " .. short_error(result))
    elseif result ~= true then
        report_error(actor .. " set_many failed " .. short_error(message or result))
    elseif last_accepted_log[actor] ~= generation then
        -- set_many succeeds only after every row resolves and VISE accepts the
        -- batch, so this is an accepted count rather than merely a sent count.
        last_accepted_log[actor] = generation
        pcall(
            vise.log,
            "gunfu_pose: " .. actor .. " accepted " .. tostring(#packet.rows) ..
                " rows for generation " .. tostring(generation)
        )
    end
end

local function handle_clear(payload: any)
    if unloading then
        return
    end
    local packet, reason = decode_clear(payload)
    if packet == nil then
        report_error("clear: " .. (reason or "malformed packet"))
        return
    end
    -- Set the watermark before calling out so reentrant/older poses stay invalid
    -- even if the host reports a clear failure.
    invalid_before = packet.generation
    clear_all_poses("clear")
end

local player_ok, player_error = pcall(vise.events.on, "gunfu.pose.player", function(payload: any)
    handle_pose("player", payload)
end)
if not player_ok then
    report_error("player subscription failed " .. short_error(player_error))
end

local target_ok, target_error = pcall(vise.events.on, "gunfu.pose.target", function(payload: any)
    handle_pose("target", payload)
end)
if not target_ok then
    report_error("target subscription failed " .. short_error(target_error))
end

local clear_ok, clear_error = pcall(vise.events.on, "gunfu.pose.clear", function(payload: any)
    handle_clear(payload)
end)
if not clear_ok then
    report_error("clear subscription failed " .. short_error(clear_error))
end

vise.on_unload(function()
    unloading = true
    invalid_before = UINT32_MAX
    clear_all_poses("unload")
end)
