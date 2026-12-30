-- Test-only VISE host mock for the official Luau CLI. Not shipped with the mod.

mock_now = 0
mock_entities = {}
mock_states = {}
mock_released = {}
mock_deleted = {}
mock_delete_attempts = 0
mock_delete_fail = false
mock_logs = {}
mock_subs = {}
mock_incoming = nil
mock_keep = nil
mock_tick_fn = nil
mock_unload_fn = nil
mock_next_request = 100
mock_last_request = 0
mock_spawn_calls = {}
mock_decor = {}
mock_registered = false
mock_tag_ok = true
mock_config_fail = nil
mock_health = {}
mock_max_health = {}
mock_frozen = {}
mock_visible = {}
mock_alpha = {}
mock_decor_hash = 0x476cc6af

local void_natives = {
    ["ENTITY::SET_ENTITY_AS_MISSION_ENTITY"] = true,
    ["PED::SET_BLOCKING_OF_NON_TEMPORARY_EVENTS"] = true,
    ["PED::SET_PED_KEEP_TASK"] = true,
    ["TASK::CLEAR_PED_TASKS"] = true,
    ["TASK::TASK_STAND_STILL"] = true,
    ["PED::SET_PED_CAN_RAGDOLL"] = true,
    ["ENTITY::SET_ENTITY_CAN_BE_DAMAGED"] = true,
}

local function mock_native(name, signature, ...)
    local args = { ... }
    if name == "VISE::_CREATE_PED_TRACKED" then
        mock_next_request = mock_next_request + 1
        mock_last_request = mock_next_request
        mock_spawn_calls[mock_last_request] = {
            model = args[1],
            x = args[2],
            y = args[3],
            z = args[4],
            heading = args[5],
            signature = signature,
        }
        mock_states[mock_last_request] = { state = 1 }
        return mock_last_request
    end
    if name == "VISE::_CREATE_RESULT" then
        local request = args[1]
        local result = mock_states[request] or { state = 1 }
        return result.state, result.handle
    end
    if name == "VISE::_CREATE_RELEASE" then
        mock_released[args[1]] = true
        return true
    end
    if name == "ENTITY::DOES_ENTITY_EXIST" then
        return mock_entities[args[1]] == true
    end
    if name == "PED::DELETE_PED" or name == "ENTITY::DELETE_ENTITY" then
        local handle = buffer.tostring(args[1])
        mock_delete_attempts = mock_delete_attempts + 1
        table.insert(mock_deleted, handle)
        -- Match the title ABI: both delete natives zero the supplied buffer.
        for index = 0, 15 do
            buffer.writeu8(args[1], index, 0)
        end
        -- A true pcall result with the entity still present exercises the
        -- worker's existence check instead of assuming deletion succeeded.
        if not mock_delete_fail then
            mock_entities[handle] = nil
        end
        return true
    end
    if name == "DECORATOR::DECOR_REGISTER" then
        mock_registered = args[1] == mock_decor_hash and args[2] == 3
        return true
    end
    if name == "DECORATOR::DECOR_SET_INT" then
        if not mock_tag_ok then
            return false
        end
        mock_decor[args[1]] = args[3]
        return true
    end
    if name == "ENTITY::SET_ENTITY_MAX_HEALTH" then
        mock_max_health[args[1]] = args[2]
        return true
    end
    if name == "ENTITY::SET_ENTITY_HEALTH" then
        mock_health[args[1]] = args[2]
        return true
    end
    if name == "ENTITY::FREEZE_ENTITY_POSITION" then
        mock_frozen[args[1]] = args[2]
        return true
    end
    if mock_config_fail == name then
        error("mock configuration failure: " .. name)
    end
    if name == "ENTITY::SET_ENTITY_VISIBLE" then
        assert(signature == "h,b->", "unexpected SET_ENTITY_VISIBLE signature: " .. signature)
        mock_visible[args[1]] = args[2]
        return true
    end
    if name == "ENTITY::SET_ENTITY_ALPHA" then
        assert(signature == "h,i32,b->", "unexpected SET_ENTITY_ALPHA signature: " .. signature)
        assert(args[3] == false, "dummy alpha must not use the skin flag")
        mock_alpha[args[1]] = args[2]
        return true
    end
    if void_natives[name] then
        return true
    end
    error("unexpected native: " .. tostring(name))
end

vise = {
    joaat = function(text)
        assert(text == "gunfu_test_dummy")
        return mock_decor_hash
    end,
    perf = {
        now_ms = function()
            return mock_now
        end,
    },
    log = function(message)
        table.insert(mock_logs, message)
    end,
    native = {
        call = function(name, signature, ...)
            return mock_native(name, signature, ...)
        end,
    },
    events = {
        on = function(event, callback)
            mock_subs[event] = callback
            return true
        end,
    },
    hot = {
        take = function()
            local incoming = mock_incoming
            mock_incoming = nil
            return incoming
        end,
        keep = function(callback)
            mock_keep = callback
        end,
    },
    on_tick = function(callback)
        mock_tick_fn = callback
    end,
    on_unload = function(callback)
        mock_unload_fn = callback
    end,
}

function mock_assert(condition, message)
    if not condition then
        error(message, 2)
    end
end

function mock_fire(event, payload)
    local callback = mock_subs[event]
    mock_assert(type(callback) == "function", "missing subscription: " .. event)
    callback(payload)
end

function mock_tick()
    mock_assert(type(mock_tick_fn) == "function", "missing tick callback")
    mock_tick_fn()
end

function mock_unload(reason)
    mock_assert(type(mock_unload_fn) == "function", "missing unload callback")
    mock_unload_fn(reason)
end

function mock_packet(id)
    local packet = "D1" .. string.format("%08x", id) .. "0123456789abcdef"
        .. "00000000" .. "00000000" .. "00000000" .. "00000000"
    mock_assert(#packet == 58, "bad test packet size")
    return packet
end

function mock_make_ready(handle)
    mock_entities[handle] = true
    mock_states[mock_last_request] = { state = 2, handle = handle }
end
