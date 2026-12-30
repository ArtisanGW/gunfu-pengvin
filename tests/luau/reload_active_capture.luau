mock_fire("gunfu.dummy.spawn", mock_packet(42))
local request = mock_last_request
mock_now = 5000
mock_tick()
mock_assert(mock_released[request] ~= true, "capture released a pending request")
mock_incoming = mock_keep()
mock_unload("reload")
mock_assert(mock_released[request] ~= true, "reload unload released ownership")
print("active reload capture: OK")
