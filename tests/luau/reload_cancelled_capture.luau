mock_fire("gunfu.dummy.spawn", mock_packet(43))
local request = mock_last_request
mock_tick()
mock_fire("gunfu.dummy.delete", mock_delete_packet(43))
mock_assert(mock_released[request] ~= true, "cancel released a pending request")
mock_incoming = mock_keep()
mock_unload("reload")
mock_assert(mock_released[request] ~= true, "reload unload released cancelled ownership")
print("cancelled reload capture: OK")
