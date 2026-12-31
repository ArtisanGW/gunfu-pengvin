local new_handle = string.rep("N", 16)
local old_handle = string.rep("O", 16)

mock_fire("gunfu.dummy.spawn", mock_packet(7))
local old_request = mock_last_request
mock_fire("gunfu.dummy.spawn", mock_packet(8))
local new_request = mock_last_request
mock_make_ready(new_handle)
mock_tick()
mock_assert(mock_entities[new_handle] == true, "new scoped dummy did not become ready")
mock_assert(mock_serial_decor[new_handle] == 8, "new dummy has the wrong serial")

-- The superseded request arrives late.  Its canceled worker request deletes
-- that handle without touching the newer active dummy.
mock_entities[old_handle] = true
mock_states[old_request] = { state = 2, handle = old_handle }
mock_tick()
mock_assert(mock_entities[old_handle] == nil, "late old request was orphaned")
mock_assert(mock_entities[new_handle] == true, "late old arrival deleted the new dummy")
mock_assert(mock_released[old_request] == true, "late old request was not released after deletion")
mock_assert(mock_released[new_request] == true, "new ready request was not released")

mock_fire("gunfu.dummy.delete", mock_delete_packet(7))
mock_assert(mock_entities[new_handle] == true, "stale delete removed the new active dummy")

-- A reused handle can still exist and still have the old worker ID in hot
-- state. Decor identity must fail closed before any active-handle delete.
local attempts = mock_delete_attempts
mock_serial_decor[new_handle] = 999
mock_fire("gunfu.dummy.delete", mock_delete_packet(8))
mock_assert(mock_entities[new_handle] == true, "serial-mismatched handle reuse was deleted")
mock_assert(mock_delete_attempts == attempts, "serial mismatch reached a delete native")
mock_serial_decor[new_handle] = 8
mock_decor[new_handle] = nil
mock_fire("gunfu.dummy.delete", mock_delete_packet(8))
mock_assert(mock_entities[new_handle] == true, "base-tag loss made a reused handle deletable")
mock_assert(mock_delete_attempts == attempts, "base-tag loss reached a delete native")
mock_decor[new_handle] = 0x47554e31
mock_decor_get_fail = true
mock_fire("gunfu.dummy.delete", mock_delete_packet(8))
mock_assert(mock_entities[new_handle] == true, "unknown decor identity was treated as ownership")
mock_assert(mock_delete_attempts == attempts, "decor query failure reached a delete native")
mock_decor_get_fail = false

mock_fire("gunfu.dummy.delete", mock_delete_packet(8))
mock_assert(mock_entities[new_handle] == nil, "matching scoped delete failed")
print("serial-scoped stale/delete/late-arrival/reuse ownership: OK")
