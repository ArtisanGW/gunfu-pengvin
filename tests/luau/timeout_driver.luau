local handle = string.rep("B", 16)
mock_fire("gunfu.dummy.spawn", mock_packet(2))
local request = mock_last_request
mock_tick()
mock_assert(mock_released[request] ~= true, "pending request was released early")

mock_now = 10001
mock_tick()
mock_assert(mock_released[request] ~= true, "timed-out request lost late-arrival ownership")

-- The game task finishes after the timeout. The worker must delete this late
-- ped before releasing the tracked request.
mock_make_ready(handle)
mock_tick()
mock_assert(mock_entities[handle] == nil, "late dummy was orphaned")
mock_assert(mock_decor[handle] == nil, "late dummy was configured as active")
mock_assert(mock_released[request] == true, "late request was not released after deletion")
mock_assert(mock_delete_attempts >= 1, "late dummy was not deleted")
print("timeout + late-arrival deletion: OK")
