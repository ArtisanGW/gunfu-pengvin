local handle = string.rep("A", 16)
mock_fire("gunfu.dummy.spawn", mock_packet(1))
local request = mock_last_request
mock_assert(request > 0, "spawn was not submitted")
mock_make_ready(handle)
mock_tick()
mock_assert(mock_entities[handle] == true, "ready dummy is missing")
mock_assert(mock_decor[handle] == 0x47554e31, "dummy was not tagged")
mock_assert(mock_registered == true, "integer decoration was not registered")
mock_assert(mock_health[handle] == 2000, "dummy health was not initialized")
mock_assert(mock_max_health[handle] == 2000, "dummy max health was not initialized")
mock_assert(mock_frozen[handle] == true, "dummy was not frozen")
mock_assert(mock_visible[handle] == true, "dummy visibility was not restored")
mock_assert(mock_alpha[handle] == 255, "dummy alpha was not restored")
mock_assert(mock_released[request] == true, "ready request was not released")

mock_visible[handle] = false
mock_alpha[handle] = 0
mock_now = 250
mock_tick()
mock_assert(mock_visible[handle] == true, "maintenance did not restore visibility")
mock_assert(mock_alpha[handle] == 255, "maintenance did not restore alpha")

mock_fire("gunfu.dummy.delete", "D1")
mock_assert(mock_entities[handle] == nil, "delete left the dummy in the world")
mock_assert(mock_delete_attempts >= 1, "delete did not call a delete native")
print("normal spawn/tag/delete: OK")
