local handle = string.rep("D", 16)
mock_fire("gunfu.dummy.spawn", mock_packet(4))
local request = mock_last_request
mock_config_fail = "PED::SET_PED_CAN_RAGDOLL"
mock_make_ready(handle)
mock_tick()
mock_assert(mock_entities[handle] == nil, "configuration failure orphaned the ped")
mock_assert(mock_decor[handle] == nil, "failed dummy was tagged active")
mock_assert(mock_released[request] == true, "failed request was not released after cleanup")
print("configuration failure cleanup: OK")
