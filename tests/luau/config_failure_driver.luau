local handle = string.rep("D", 16)
mock_fire("gunfu.dummy.spawn", mock_packet(4))
local request = mock_last_request
mock_config_fail = "PED::SET_PED_CAN_RAGDOLL"
mock_make_ready(handle)
mock_tick()
mock_assert(mock_entities[handle] == nil, "configuration failure orphaned the ped")
mock_assert(mock_decor[handle] == nil, "failed dummy was tagged active")
mock_assert(mock_released[request] == true, "failed request was not released after cleanup")

local serial_handle = string.rep("S", 16)
mock_config_fail = nil
mock_serial_tag_ok = false
mock_fire("gunfu.dummy.spawn", mock_packet(5))
local serial_request = mock_last_request
mock_make_ready(serial_handle)
mock_tick()
mock_assert(mock_entities[serial_handle] == nil, "missing serial tag orphaned the ped")
mock_assert(mock_serial_decor[serial_handle] == nil, "failed serial tag became active")
mock_assert(mock_released[serial_request] == true, "serial-tag failure was not cleaned up")
print("configuration failure cleanup: OK")
