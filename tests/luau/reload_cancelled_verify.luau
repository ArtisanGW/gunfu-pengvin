local handle = string.rep("F", 16)
local request = mock_last_request
mock_make_ready(handle)
mock_tick()
mock_assert(mock_entities[handle] == nil, "reloaded worker orphaned a cancelled late spawn")
mock_assert(mock_decor[handle] == nil, "cancelled late spawn became active")
mock_assert(mock_released[request] == true, "cancelled late request was not released")
print("cancelled hot-reload late cleanup: OK")
