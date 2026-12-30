#include "../src/native.hpp"

#include <cassert>
#include <cstdint>
#include <cstring>
#include <iostream>

namespace {

struct FakeNative {
    pengvin_host_api_t host{};
    uint64_t last_hash = 0;
    size_t last_arg_count = 0;
    uint64_t last_args[8]{};
    uint64_t delete_ped_lo = 0;
    uint64_t delete_ped_hi = 0;
    uint64_t delete_entity_lo = 0;
    uint64_t delete_entity_hi = 0;
    uint64_t fail_hash = 0;

    FakeNative() { host.natives.invoke = &invoke; }

    static bool invoke(
        uint64_t hash, const uint64_t* args, size_t arg_count,
        uint64_t* results, size_t) noexcept {
        auto& self = *current;
        self.last_hash = hash;
        self.last_arg_count = arg_count;
        for (size_t index = 0; index < arg_count && index < 8; ++index) {
            self.last_args[index] = args[index];
        }
        if (hash == self.fail_hash) {
            return false;
        }
        if (hash == 0x92E8F3C3EA28A89FULL) {
            results[0] = 2000;
        } else if (hash == 0xAA86B93EC62DDFCEULL) {
            results[0] = 7;
        } else if (hash == 0xAC6FA54338A21472ULL) {
            results[0] = gunfu::f32_bits(0.75F);
        } else if (hash == 0x889D0264BB249D8DULL) {
            results[0] = 0x47554e31U;
        } else if (hash == 0xD1F0E9882BD42914ULL) {
            results[0] = 1;  // Force the DELETE_ENTITY fallback.
        } else if (hash == 0x066C9A3A33F10EBFULL) {
            assert(arg_count == 1);
            auto* handle = reinterpret_cast<gunfu::Handle*>(static_cast<uintptr_t>(args[0]));
            self.delete_ped_lo = handle->lo;
            self.delete_ped_hi = handle->hi;
            std::memset(handle, 0, sizeof(*handle));  // Documented DELETE_PED behavior.
        } else if (hash == 0x42E65B68B32C7387ULL) {
            assert(arg_count == 1);
            const auto* handle = reinterpret_cast<const gunfu::Handle*>(static_cast<uintptr_t>(args[0]));
            self.delete_entity_lo = handle->lo;
            self.delete_entity_hi = handle->hi;
        }
        return true;
    }

    static FakeNative* current;
};

FakeNative* FakeNative::current = nullptr;

void test_exact_argument_layouts() {
    FakeNative fake;
    FakeNative::current = &fake;
    gunfu::Natives natives(&fake.host);
    const gunfu::Handle ped{0x1111, 0x2222};

    assert(natives.max_health(ped) == 2000);
    assert(fake.last_hash == 0x92E8F3C3EA28A89FULL);
    assert(fake.last_arg_count == 2);
    assert(fake.last_args[0] == ped.lo && fake.last_args[1] == ped.hi);

    natives.clear_tasks(ped);
    assert(fake.last_hash == 0xE9500D321E10C3EDULL);
    assert(fake.last_arg_count == 3);
    assert(fake.last_args[0] == ped.lo && fake.last_args[1] == ped.hi);
    assert(fake.last_args[2] == 1);
}

void test_decor_argument_layout() {
    FakeNative fake;
    FakeNative::current = &fake;
    gunfu::Natives natives(&fake.host);
    const gunfu::Handle ped{0x1111, 0x2222};
    int32_t value = 0;
    assert(natives.decor_int(ped, 0x12345678U, value));
    assert(value == 0x47554e31);
    assert(fake.last_hash == 0x889D0264BB249D8DULL);
    assert(fake.last_arg_count == 3);
    assert(fake.last_args[0] == ped.lo && fake.last_args[1] == ped.hi);
    assert(fake.last_args[2] == 0x12345678U);
}

void test_delete_fallback_uses_fresh_handle() {
    FakeNative fake;
    FakeNative::current = &fake;
    gunfu::Natives natives(&fake.host);
    const gunfu::Handle ped{0x0123456789abcdefULL, 0xfedcba9876543210ULL};
    natives.delete_ped(ped);
    assert(fake.delete_ped_lo == ped.lo && fake.delete_ped_hi == ped.hi);
    assert(fake.delete_entity_lo == ped.lo && fake.delete_entity_hi == ped.hi);
    assert(fake.delete_entity_lo != 0 && fake.delete_entity_hi != 0);
}

void test_ammo_query_failure_is_not_zero_ammo() {
    FakeNative fake;
    FakeNative::current = &fake;
    gunfu::Natives natives(&fake.host);
    const gunfu::Handle ped{0x1111, 0x2222};
    const auto available = natives.ammo(ped, 42);
    assert(available.has_value() && *available == 7);
    assert(fake.last_arg_count == 3 && fake.last_args[2] == 42);
    fake.fail_hash = 0xAA86B93EC62DDFCEULL;
    assert(!natives.ammo(ped, 42).has_value());
    fake.fail_hash = 0;
    assert(!natives.ammo(ped, 0).has_value());
}

void test_time_scale_argument_layout() {
    FakeNative fake;
    FakeNative::current = &fake;
    gunfu::Natives natives(&fake.host);
    const auto current = natives.time_scale();
    assert(current.has_value() && *current == 0.75F);
    assert(fake.last_hash == 0xAC6FA54338A21472ULL && fake.last_arg_count == 0);
    assert(natives.set_time_scale(0.35F));
    assert(fake.last_hash == 0xAF7AB7A9697D509FULL && fake.last_arg_count == 1);
    assert(fake.last_args[0] == gunfu::f32_bits(0.35F));
    const uint64_t previous_hash = fake.last_hash;
    assert(!natives.set_time_scale(-1.0F));
    assert(!natives.set_time_scale(NAN));
    assert(fake.last_hash == previous_hash);
}

}  // namespace

int main() {
    test_exact_argument_layouts();
    test_decor_argument_layout();
    test_delete_fallback_uses_fresh_handle();
    test_ammo_query_failure_is_not_zero_ammo();
    test_time_scale_argument_layout();
    std::cout << "native tests passed\n";
    return 0;
}
