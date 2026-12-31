-- Gun Fu test-scenario worker. Native Gun Fu sends one-way commands only.
-- This worker is the sole owner of practice-ped handles and tracked requests.

local SPAWN_EVENT = "gunfu.dummy.spawn"
local DELETE_EVENT = "gunfu.dummy.delete"
local PACKET_BYTES = 58 -- D1 + id[8] + model[16] + four float32 bit fields[8]
local TIMEOUT_MS = 10000
local MAINTENANCE_MS = 250
local ZERO_RAW_HANDLE = string.rep("\0", 16)
local DECOR_HASH = vise.joaat("gunfu_test_dummy")
local SERIAL_DECOR_HASH = vise.joaat("gunfu_test_dummy_serial")
local DECOR_VALUE = 0x47554e31
local MAX_SERIAL = 2147483647

local pending = {}
local dummy_handle: any = nil
local dummy_id = 0
local dummy_delete_pending = false
local unloading = false
local next_maintenance_ms = 0
local last_maintenance_error_ms = 0
local float_scratch = buffer.create(4)

local function log_message(message: string)
    pcall(vise.log, "gunfu_dummy: " .. string.sub(message, 1, 192))
end

local function hex_nibble(byte: number?): number?
    if byte == nil then
        return nil
    end
    if byte >= 48 and byte <= 57 then
        return byte - 48
    end
    if byte >= 97 and byte <= 102 then
        return byte - 87
    end
    return nil
end

local function decode_hex(text: string, start: number, length: number): (boolean, number)
    if length < 1 or length > 8 then
        return false, 0
    end
    local value = 0
    for index = start, start + length - 1 do
        local digit = hex_nibble(string.byte(text, index))
        if digit == nil then
            return false, 0
        end
        value = value * 16 + digit
    end
    return true, value
end

local function valid_hex(text: string, start: number, length: number): boolean
    for index = start, start + length - 1 do
        if hex_nibble(string.byte(text, index)) == nil then
            return false
        end
    end
    return true
end

local function decode_float(text: string, start: number): (boolean, number)
    local ok, bits = decode_hex(text, start, 8)
    if not ok then
        return false, 0
    end
    buffer.writeu32(float_scratch, 0, bits)
    local value = buffer.readf32(float_scratch, 0)
    if value ~= value or value == math.huge or value == -math.huge then
        return false, 0
    end
    return true, value
end

local function valid_raw_handle(handle: any): boolean
    return type(handle) == "string" and #handle == 16 and handle ~= ZERO_RAW_HANDLE
end

-- Preserve ownership across a watched-script reload. Hot state supports the
-- raw handle strings, numbers, booleans and tables used here; no functions or
-- native objects are captured. The old VM does no cleanup for reason=reload.
local kept = vise.hot.take()
if type(kept) == "table" then
    if type(kept.pending) == "table" then
        pending = kept.pending
    end
    if valid_raw_handle(kept.dummy_handle) then
        dummy_handle = kept.dummy_handle
    end
    if type(kept.dummy_id) == "number" and kept.dummy_id >= 0 and kept.dummy_id <= MAX_SERIAL then
        dummy_id = kept.dummy_id
    end
    dummy_delete_pending = kept.dummy_delete_pending == true
end

vise.hot.keep(function()
    return {
        pending = pending,
        dummy_handle = dummy_handle,
        dummy_id = dummy_id,
        dummy_delete_pending = dummy_delete_pending,
    }
end)

local function entity_state(handle: any): (boolean, boolean)
    if not valid_raw_handle(handle) then
        return false, false
    end
    local ok, exists = pcall(vise.native.call, "ENTITY::DOES_ENTITY_EXIST", "h->b", handle)
    return ok, ok and exists == true
end

local function release_request(request: any)
    if type(request) == "number" and request > 0 then
        pcall(vise.native.call, "VISE::_CREATE_RELEASE", "u32->b", request)
    end
end

local function native_ok(name: string, signature: string, ...): boolean
    local ok = pcall(vise.native.call, name, signature, ...)
    return ok
end

local function decor_int(handle: any, hash: number): (boolean, number)
    if not valid_raw_handle(handle) then
        return false, 0
    end
    local ok, value = pcall(
        vise.native.call,
        "DECORATOR::DECOR_GET_INT",
        "h,u32->u32",
        handle,
        hash
    )
    if not ok or type(value) ~= "number" then
        return false, 0
    end
    return true, value
end

local function owns_current_dummy(): boolean
    if not valid_raw_handle(dummy_handle) or dummy_id <= 0 or dummy_id > MAX_SERIAL then
        return false
    end
    local base_ok, base = decor_int(dummy_handle, DECOR_HASH)
    local serial_ok, serial = decor_int(dummy_handle, SERIAL_DECOR_HASH)
    -- Never re-tag an unrecognized handle to make it eligible for deletion.
    -- A reused handle or an unreadable decor is retained for explicit recovery.
    return base_ok and serial_ok and base == DECOR_VALUE and serial == dummy_id
end

-- DELETE_PED and DELETE_ENTITY zero their supplied 16-byte buffer. Always
-- preserve the original string and use a fresh buffer for every attempt.
-- pcall success alone is not proof of deletion, so existence is checked after
-- each path and failure remains owned by the caller for a later retry.
local function delete_ped(handle: any): boolean
    local query_ok, exists = entity_state(handle)
    if not query_ok then
        return false
    end
    if not exists then
        return true
    end

    pcall(vise.native.call, "ENTITY::SET_ENTITY_AS_MISSION_ENTITY", "h,b,b->", handle, true, true)
    local first = buffer.fromstring(handle)
    pcall(vise.native.call, "PED::DELETE_PED", "buf->", first)

    local first_check_ok, first_exists = entity_state(handle)
    if first_check_ok and not first_exists then
        return true
    end

    local fallback = buffer.fromstring(handle)
    pcall(vise.native.call, "ENTITY::DELETE_ENTITY", "buf->", fallback)
    local final_ok, final_exists = entity_state(handle)
    if final_ok and not final_exists then
        return true
    end

    log_message("could not confirm practice dummy deletion")
    return false
end

local function delete_current_dummy(): boolean
    if not valid_raw_handle(dummy_handle) then
        dummy_handle = nil
        dummy_id = 0
        dummy_delete_pending = false
        return true
    end
    if not owns_current_dummy() then
        -- Existence and a matching request ID are insufficient after handle
        -- reuse. Keep both the handle and retry state; never delete an
        -- identity the worker cannot still prove is its own practice dummy.
        dummy_delete_pending = true
        local now_ms = vise.perf.now_ms()
        if now_ms - last_maintenance_error_ms >= 1000 then
            last_maintenance_error_ms = now_ms
            log_message("active dummy identity is unverified; retaining handle")
        end
        return false
    end
    if not delete_ped(dummy_handle) then
        dummy_delete_pending = true
        return false
    end
    dummy_handle = nil
    dummy_id = 0
    dummy_delete_pending = false
    return true
end

local function cancel_all_pending()
    for _, item in pairs(pending) do
        if type(item) == "table" then
            item.cancelled = true
        end
    end
end

local function tag_dummy(handle: any, id: number): boolean
    -- DECOR_REGISTER type 3 is int. Registration is idempotent for our unique
    -- names; SET_INT's boolean results are the actual fail-closed checks.  The
    -- serial is read-only evidence for the native runner, not handle ownership.
    if id <= 0 or id > MAX_SERIAL then
        return false
    end
    pcall(vise.native.call, "DECORATOR::DECOR_REGISTER", "u32,i32->", DECOR_HASH, 3)
    pcall(vise.native.call, "DECORATOR::DECOR_REGISTER", "u32,i32->", SERIAL_DECOR_HASH, 3)
    local ok, tagged = pcall(
        vise.native.call,
        "DECORATOR::DECOR_SET_INT",
        "h,u32,i32->b",
        handle,
        DECOR_HASH,
        DECOR_VALUE
    )
    if not ok or tagged ~= true then
        return false
    end
    local serial_ok, serial_tagged = pcall(
        vise.native.call,
        "DECORATOR::DECOR_SET_INT",
        "h,u32,i32->b",
        handle,
        SERIAL_DECOR_HASH,
        id
    )
    return serial_ok and serial_tagged == true
end

local function configure_dummy(handle: any, id: number): boolean
    -- GTA VI 1.0.2.1 tracked async peds can arrive hidden. Restore both the
    -- entity visibility flag and its alpha before exposing the practice target.
    if not native_ok("ENTITY::SET_ENTITY_VISIBLE", "h,b->", handle, true) then
        return false
    end
    if not native_ok("ENTITY::SET_ENTITY_ALPHA", "h,i32,b->", handle, 255, false) then
        return false
    end
    if not native_ok("ENTITY::SET_ENTITY_AS_MISSION_ENTITY", "h,b,b->", handle, true, true) then
        return false
    end
    if not native_ok("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", handle, true) then
        return false
    end
    if not native_ok("PED::SET_PED_KEEP_TASK", "h,b->", handle, true) then
        return false
    end
    if not native_ok("TASK::CLEAR_PED_TASKS", "h,b->", handle, true) then
        return false
    end
    if not native_ok("TASK::TASK_STAND_STILL", "h,i32->", handle, 60000) then
        return false
    end
    if not native_ok("PED::SET_PED_CAN_RAGDOLL", "h,b->", handle, false) then
        return false
    end
    if not native_ok("ENTITY::SET_ENTITY_MAX_HEALTH", "h,i32->", handle, 2000) then
        return false
    end
    if not native_ok(
        "ENTITY::SET_ENTITY_HEALTH",
        "h,i32,u64,u64,b,b->",
        handle,
        2000,
        "0x0000000000000000",
        "0x0000000000000000",
        false,
        false
    ) then
        return false
    end
    if not native_ok("ENTITY::SET_ENTITY_CAN_BE_DAMAGED", "h,b->", handle, true) then
        return false
    end
    if not native_ok("ENTITY::FREEZE_ENTITY_POSITION", "h,b->", handle, true) then
        return false
    end
    return tag_dummy(handle, id)
end

local function maintain_dummy(now_ms: number)
    if now_ms < next_maintenance_ms then
        return
    end
    next_maintenance_ms = now_ms + MAINTENANCE_MS

    if dummy_delete_pending then
        delete_current_dummy()
    end
    if not valid_raw_handle(dummy_handle) then
        return
    end

    local query_ok, exists = entity_state(dummy_handle)
    if query_ok and not exists then
        dummy_handle = nil
        dummy_id = 0
        dummy_delete_pending = false
        return
    end
    if not query_ok then
        return
    end

    -- Gun Fu temporarily changes these flags during a sequence and restores
    -- them on cleanup. Reassert the test scenario's visibility and stationary
    -- flags; never reset health here, so weapon damage remains observable.
    local ok = native_ok("ENTITY::SET_ENTITY_VISIBLE", "h,b->", dummy_handle, true)
        and native_ok("ENTITY::SET_ENTITY_ALPHA", "h,i32,b->", dummy_handle, 255, false)
        and native_ok("ENTITY::FREEZE_ENTITY_POSITION", "h,b->", dummy_handle, true)
        and native_ok("PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS", "h,b->", dummy_handle, true)
        and native_ok("PED::SET_PED_KEEP_TASK", "h,b->", dummy_handle, true)
        and native_ok("PED::SET_PED_CAN_RAGDOLL", "h,b->", dummy_handle, false)
        and native_ok("TASK::TASK_STAND_STILL", "h,i32->", dummy_handle, 60000)
    if not ok and now_ms - last_maintenance_error_ms >= 1000 then
        last_maintenance_error_ms = now_ms
        log_message("could not maintain the practice dummy state")
    end
end

local function finish_cancelled(id: number, item: any): boolean
    if not delete_ped(item.ready_handle) then
        return false
    end
    pending[id] = nil
    release_request(item.request)
    return true
end

local function on_spawn(payload: any)
    if unloading then
        return
    end
    if type(payload) ~= "string" or #payload ~= PACKET_BYTES or string.sub(payload, 1, 2) ~= "D1" then
        log_message("malformed spawn packet")
        return
    end

    local id_ok, id = decode_hex(payload, 3, 8)
    if not id_ok or id <= 0 or id > MAX_SERIAL or not valid_hex(payload, 11, 16) then
        log_message("invalid spawn id or model hash")
        return
    end
    local x_ok, x = decode_float(payload, 27)
    local y_ok, y = decode_float(payload, 35)
    local z_ok, z = decode_float(payload, 43)
    local heading_ok, heading = decode_float(payload, 51)
    if not (x_ok and y_ok and z_ok and heading_ok) then
        log_message("invalid spawn coordinates")
        return
    end
    if pending[id] ~= nil or dummy_id == id then
        return
    end
    if valid_raw_handle(dummy_handle) and not delete_current_dummy() then
        log_message("could not replace the previous practice dummy")
        return
    end

    -- A newer scenario supersedes older requests. Cancelled requests stay
    -- pinned and are reaped if their asynchronous game tasks finish late.
    cancel_all_pending()
    local model = "0x" .. string.sub(payload, 11, 26)
    local ok, request = pcall(
        vise.native.call,
        "VISE::_CREATE_PED_TRACKED",
        "u64,v3,f32->u32",
        model,
        x,
        y,
        z,
        heading
    )
    if not ok or type(request) ~= "number" or request <= 0 then
        log_message("tracked ped spawn refused for " .. tostring(id))
        return
    end
    pending[id] = {
        request = request,
        started_ms = vise.perf.now_ms(),
        cancelled = false,
        timeout_sent = false,
        ready_handle = nil,
        last_error_ms = 0,
    }
end

local function on_delete(payload: any)
    if unloading or type(payload) ~= "string" or #payload ~= 10 or string.sub(payload, 1, 2) ~= "D2" then
        log_message("malformed or unscoped delete ignored")
        return
    end
    local id_ok, id = decode_hex(payload, 3, 8)
    if not id_ok or id <= 0 or id > MAX_SERIAL then
        log_message("invalid delete serial ignored")
        return
    end

    -- Scope both sides of cleanup to the request serial.  In particular, a
    -- delayed delete for an old request must not remove a newer active dummy
    -- or cancel an unrelated pending spawn.  Cancelled requests stay pinned so
    -- the worker remains the sole owner of any late-arriving handle.
    local item = pending[id]
    if type(item) == "table" then
        item.cancelled = true
    end
    if dummy_id == id then
        delete_current_dummy()
    end
end

local spawn_ok, spawn_err = pcall(vise.events.on, SPAWN_EVENT, on_spawn)
if not spawn_ok then
    log_message("spawn subscription failed: " .. tostring(spawn_err))
end
local delete_ok, delete_err = pcall(vise.events.on, DELETE_EVENT, on_delete)
if not delete_ok then
    log_message("delete subscription failed: " .. tostring(delete_err))
end

vise.on_tick(function()
    if unloading then
        return
    end
    local now_ms = vise.perf.now_ms()
    maintain_dummy(now_ms)

    for id, item in pairs(pending) do
        if type(item) ~= "table" or type(item.request) ~= "number" or item.request <= 0 then
            log_message("invalid retained request state")
        elseif item.ready_handle ~= nil then
            finish_cancelled(id, item)
        else
            local ok, state, handle = pcall(
                vise.native.call,
                "VISE::_CREATE_RESULT",
                "u32->i32,h",
                item.request
            )
            if not ok then
                if now_ms - item.last_error_ms >= 1000 then
                    item.last_error_ms = now_ms
                    log_message("spawn result failed for " .. tostring(id))
                end
                if now_ms - item.started_ms >= TIMEOUT_MS then
                    item.cancelled = true
                end
            elseif state == 2 then
                if not valid_raw_handle(handle) then
                    pending[id] = nil
                    release_request(item.request)
                    log_message("spawn returned an invalid handle for " .. tostring(id))
                elseif item.cancelled then
                    item.ready_handle = handle
                    finish_cancelled(id, item)
                elseif valid_raw_handle(dummy_handle) and not delete_current_dummy() then
                    item.cancelled = true
                    item.ready_handle = handle
                    finish_cancelled(id, item)
                elseif not configure_dummy(handle, id) then
                    item.cancelled = true
                    item.ready_handle = handle
                    log_message("could not configure practice dummy " .. tostring(id))
                    finish_cancelled(id, item)
                else
                    dummy_handle = handle
                    dummy_id = id
                    dummy_delete_pending = false
                    pending[id] = nil
                    release_request(item.request)
                    log_message("practice dummy ready for " .. tostring(id))
                end
            elseif state == 3 or state == 0 then
                pending[id] = nil
                release_request(item.request)
                if not item.cancelled then
                    log_message("spawn failed for " .. tostring(id))
                end
            elseif now_ms - item.started_ms >= TIMEOUT_MS then
                if not item.timeout_sent then
                    item.timeout_sent = true
                    log_message("spawn timed out for " .. tostring(id) .. "; retaining late-arrival cleanup")
                end
                item.cancelled = true
            end
        end
    end
end)

vise.on_unload(function(reason: string)
    unloading = true
    -- A replacement already took the hot state and continues every request.
    -- During process shutdown VISE drains tracked pins and the world goes away.
    if reason == "reload" or reason == "shutdown" then
        return
    end

    -- Best effort for explicit script-file removal while the game stays up.
    -- Unresolved requests are deliberately not released: releasing would drop
    -- the only handle route for a late ped. Close the game before removal.
    if valid_raw_handle(dummy_handle) then
        if not owns_current_dummy() then
            log_message("removed with an identity-unverified practice dummy; close the game")
        elseif not delete_ped(dummy_handle) then
            log_message("removed with an undeleted practice dummy")
        end
    end
    for id, item in pairs(pending) do
        if type(item) ~= "table" then
            continue
        end
        if item.ready_handle ~= nil then
            if delete_ped(item.ready_handle) then
                release_request(item.request)
            else
                log_message("retaining failed deletion request " .. tostring(id))
            end
            continue
        end
        local ok, state, handle = pcall(
            vise.native.call,
            "VISE::_CREATE_RESULT",
            "u32->i32,h",
            item.request
        )
        if ok and state == 2 and valid_raw_handle(handle) then
            if delete_ped(handle) then
                release_request(item.request)
            else
                log_message("retaining failed late deletion request " .. tostring(id))
            end
        elseif ok and (state == 3 or state == 0) then
            release_request(item.request)
        else
            log_message("retaining unresolved request " .. tostring(id) .. "; close the game before removal")
        end
    end
end)
