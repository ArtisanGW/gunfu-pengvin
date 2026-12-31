local handle = string.rep("C", 16)
mock_fire("gunfu.dummy.spawn", mock_packet(3))
mock_make_ready(handle)
mock_tick()
mock_assert(mock_entities[handle] == true, "setup failed")

mock_delete_fail = true
mock_fire("gunfu.dummy.delete", mock_delete_packet(3))
mock_assert(mock_entities[handle] == true, "mock should keep the entity present")
mock_assert(mock_delete_attempts == 2, "delete did not try PED and ENTITY paths")

mock_now = 250
mock_tick()
mock_assert(mock_delete_attempts == 4, "failed deletion was not retried")
mock_assert(mock_entities[handle] == true, "entity unexpectedly disappeared")

mock_delete_fail = false
mock_now = 500
mock_tick()
mock_assert(mock_entities[handle] == nil, "retry did not delete the dummy")
mock_assert(mock_delete_attempts == 5, "successful retry used an unexpected call count")
print("deletion failure + retry: OK")
