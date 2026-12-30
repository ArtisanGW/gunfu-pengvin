#pragma once

#include <pengvin_mod.h>

#include <gunfu/resources.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <initializer_list>
#include <optional>
#include <string_view>
#include <vector>

namespace gunfu {

struct Handle {
    uint64_t lo = 0;
    uint64_t hi = 0;

    bool valid() const noexcept { return lo != 0 || hi != 0; }
    bool operator==(const Handle&) const = default;
};
static_assert(sizeof(Handle) == 16, "native handles are two u64 cells");

constexpr uint64_t f32_bits(float value) noexcept {
    return static_cast<uint64_t>(std::bit_cast<uint32_t>(value));
}

constexpr float f32_value(uint64_t value) noexcept {
    return std::bit_cast<float>(static_cast<uint32_t>(value));
}

constexpr uint64_t pack_xy(float x, float y) noexcept {
    return static_cast<uint64_t>(std::bit_cast<uint32_t>(x)) |
           (static_cast<uint64_t>(std::bit_cast<uint32_t>(y)) << 32u);
}

constexpr uint64_t pack_z(float z) noexcept {
    return static_cast<uint64_t>(std::bit_cast<uint32_t>(z));
}

constexpr Vec3 unpack_vec3(const uint64_t* results) noexcept {
    return {
        f32_value(results[0]),
        f32_value(results[0] >> 32u),
        f32_value(results[1]),
    };
}

constexpr uint32_t joaat(std::string_view text) noexcept {
    uint32_t hash = 0;
    for (unsigned char ch : text) {
        if (ch >= 'A' && ch <= 'Z') {
            ch = static_cast<unsigned char>(ch + ('a' - 'A'));
        }
        hash += ch;
        hash += hash << 10u;
        hash ^= hash >> 6u;
    }
    hash += hash << 3u;
    hash ^= hash >> 11u;
    hash += hash << 15u;
    return hash;
}

class Natives {
public:
    explicit Natives(const pengvin_host_api_t* host) noexcept : host_(host) {}

    bool call(uint64_t hash, std::initializer_list<uint64_t> arguments,
              uint64_t* results = nullptr) noexcept {
        if (!host_ || !host_->natives.invoke || arguments.size() > 32) {
            return false;
        }
        uint64_t args[32]{};
        std::copy(arguments.begin(), arguments.end(), args);
        uint64_t discarded[4]{};
        return host_->natives.invoke(hash, args, arguments.size(), results ? results : discarded, 4);
    }

    Handle player_ped() noexcept {
        uint64_t r[4]{};
        return call(kPlayerPedId, {}, r) ? Handle{r[0], r[1]} : Handle{};
    }

    bool exists(Handle entity) noexcept {
        uint64_t r[4]{};
        return entity.valid() && call(kDoesEntityExist, {entity.lo, entity.hi}, r) && r[0] != 0;
    }

    bool decor_int(Handle entity, uint32_t name_hash, int32_t& value) noexcept {
        value = 0;
        uint64_t r[4]{};
        if (!entity.valid() || !call(kDecorGetInt, {entity.lo, entity.hi, name_hash}, r)) {
            return false;
        }
        value = static_cast<int32_t>(r[0]);
        return true;
    }

    bool dead(Handle entity) noexcept {
        uint64_t r[4]{};
        return call(kIsEntityDead, {entity.lo, entity.hi}, r) && r[0] != 0;
    }

    int health(Handle entity) noexcept {
        uint64_t r[4]{};
        return call(kGetEntityHealth, {entity.lo, entity.hi}, r) ? static_cast<int32_t>(r[0]) : 0;
    }

    int max_health(Handle entity) noexcept {
        uint64_t r[4]{};
        return call(kGetEntityMaxHealth, {entity.lo, entity.hi}, r)
                   ? static_cast<int32_t>(r[0])
                   : 0;
    }

    bool human(Handle entity) noexcept { return flag(kIsPedHuman, entity); }
    bool player(Handle entity) noexcept { return flag(kIsPedPlayer, entity); }
    bool ragdoll(Handle entity) noexcept { return flag(kIsPedRagdoll, entity); }
    bool swimming(Handle entity) noexcept { return flag(kIsPedSwimming, entity); }
    bool falling(Handle entity) noexcept { return flag(kIsPedFalling, entity); }

    bool in_vehicle(Handle entity) noexcept {
        uint64_t r[4]{};
        return call(kIsPedInAnyVehicle, {entity.lo, entity.hi, 0, 0, 0}, r) && r[0] != 0;
    }

    bool story_character(Handle entity) noexcept {
        uint64_t r[4]{};
        return call(kGetPerscharIndex, {entity.lo, entity.hi}, r) && (r[0] != 0 || r[1] != 0);
    }

    Vec3 coords(Handle entity) noexcept {
        uint64_t r[4]{};
        return call(kGetEntityCoords, {entity.lo, entity.hi, 0}, r) ? unpack_vec3(r) : Vec3{};
    }

    float heading(Handle entity) noexcept {
        uint64_t r[4]{};
        return call(kGetEntityHeading, {entity.lo, entity.hi}, r) ? f32_value(r[0]) : 0.0f;
    }

    Vec3 camera_rotation() noexcept {
        uint64_t r[4]{};
        return call(kGetGameplayCamRot, {2}, r) ? unpack_vec3(r) : Vec3{};
    }

    void set_coords_heading(Handle entity, Vec3 position, float heading_radians) noexcept {
        call(kSetEntityCoordsNoOffset,
             {entity.lo, entity.hi, pack_xy(position.x, position.y), pack_z(position.z),
              1, 0, 0, f32_bits(-1.0f)});
        call(kSetEntityHeading, {entity.lo, entity.hi, f32_bits(heading_radians)});
    }

    bool ground_z(Vec3 probe, float& out_z) noexcept {
        float ground = 0.0f;
        alignas(16) float normal[4]{};
        uint64_t r[4]{};
        const bool ok = call(kGetGroundZ,
                             {pack_xy(probe.x, probe.y), pack_z(probe.z),
                              reinterpret_cast<uint64_t>(&ground), reinterpret_cast<uint64_t>(normal)},
                             r);
        if (ok && r[0] != 0 && std::isfinite(ground)) {
            out_z = ground;
            return true;
        }
        return false;
    }

    int bone_index(Handle entity, uint32_t bone_hash) noexcept {
        uint64_t r[4]{};
        return call(kGetBoneIndex, {entity.lo, entity.hi, static_cast<uint32_t>(bone_hash)}, r)
                   ? static_cast<int32_t>(r[0])
                   : -1;
    }

    Vec3 bone_coords(Handle ped, uint32_t bone_hash, bool& ok) noexcept {
        uint64_t r[4]{};
        ok = call(kGetBoneCoords,
                  {ped.lo, ped.hi, static_cast<uint32_t>(bone_hash), 0, 0}, r);
        return ok ? unpack_vec3(r) : Vec3{};
    }

    uint32_t current_weapon(Handle ped) noexcept {
        alignas(16) std::array<uint64_t, 2> weapon{};
        uint64_t r[4]{};
        const bool ok = call(kGetCurrentWeapon,
                             {ped.lo, ped.hi, reinterpret_cast<uint64_t>(weapon.data()), 0, 0}, r);
        return ok && r[0] != 0 ? static_cast<uint32_t>(weapon[0]) : 0;
    }

    int weapon_group(uint32_t weapon) noexcept {
        uint64_t r[4]{};
        return call(kGetWeaponGroup, {weapon}, r) ? static_cast<int32_t>(r[0]) : 0;
    }

    int ammo_type(Handle ped, uint32_t weapon) noexcept {
        uint64_t r[4]{};
        return call(kGetAmmoType, {ped.lo, ped.hi, weapon}, r) ? static_cast<int32_t>(r[0]) : 0;
    }

    std::optional<int> ammo(Handle ped, int type) noexcept {
        if (type == 0) return std::nullopt;
        uint64_t r[4]{};
        if (!call(kGetAmmo, {ped.lo, ped.hi, static_cast<uint32_t>(type)}, r)) {
            return std::nullopt;
        }
        return static_cast<int32_t>(r[0]);
    }

    void set_ammo(Handle ped, int type, int count) noexcept {
        if (type != 0 && count >= 0) {
            call(kSetAmmo, {ped.lo, ped.hi, static_cast<uint32_t>(type),
                            static_cast<uint32_t>(count), 0});
        }
    }

    bool weapon_ready(Handle ped) noexcept {
        uint64_t r[4]{};
        return call(kWeaponReady, {ped.lo, ped.hi}, r) && r[0] != 0;
    }

    void refill_current_weapon(Handle ped) noexcept {
        call(kRefillCurrentWeapon, {ped.lo, ped.hi});
    }

    bool clear_los(Handle from, Handle to) noexcept {
        uint64_t r[4]{};
        return call(kClearLos, {from.lo, from.hi, to.lo, to.hi, 1, 0}, r) && r[0] != 0;
    }

    std::vector<Handle> nearby_peds(Handle ped) {
        std::vector<Handle> out;
        if (!host_ || !host_->memory.read) {
            return out;
        }
        alignas(16) std::array<uint64_t, 10> result{};
        uint64_t r[4]{};
        if (!call(kGetNearbyPeds,
                  {ped.lo, ped.hi, reinterpret_cast<uint64_t>(result.data()), UINT64_MAX}, r)) {
            return out;
        }
        const uintptr_t base = static_cast<uintptr_t>(result[0]);
        if (base == 0) {
            return out;
        }
        uint32_t count = 0;
        if (!host_->memory.read(base + 0x10, reinterpret_cast<uint8_t*>(&count), sizeof(count)) ||
            count == 0 || count > 512) {
            return out;
        }
        out.reserve(count);
        for (uint32_t index = 0; index < count; ++index) {
            Handle handle{};
            if (host_->memory.read(base + 0x28 + static_cast<uintptr_t>(index) * 0x10,
                                   reinterpret_cast<uint8_t*>(&handle), sizeof(handle)) &&
                handle.valid()) {
                out.push_back(handle);
            }
        }
        return out;
    }

    void freeze(Handle entity, bool frozen) noexcept { void_handle(kFreezeEntity, entity, frozen); }
    void invincible(Handle entity, bool value) noexcept { void_handle(kSetInvincible, entity, value); }
    void can_ragdoll(Handle entity, bool value) noexcept { void_handle(kSetCanRagdoll, entity, value); }
    void visible(Handle entity, bool value) noexcept { void_handle(kSetVisible, entity, value); }

    bool can_be_damaged(Handle entity) noexcept { return flag(kGetCanBeDamaged, entity); }
    void can_be_damaged(Handle entity, bool value) noexcept {
        void_handle(kSetCanBeDamaged, entity, value);
    }

    void no_collision(Handle entity, Handle other, bool enabled) noexcept {
        call(kNoCollision, {entity.lo, entity.hi, other.lo, other.hi,
                            static_cast<uint64_t>(enabled ? 1 : 0)});
    }

    void set_max_health(Handle entity, int value) noexcept {
        call(kSetMaxHealth, {entity.lo, entity.hi, static_cast<uint32_t>(value)});
    }

    void set_health(Handle entity, int value) noexcept {
        call(kSetHealth, {entity.lo, entity.hi, static_cast<uint32_t>(value), 0, 0, 0, 0});
    }

    void mission_entity(Handle entity) noexcept {
        call(kSetMissionEntity, {entity.lo, entity.hi, 1, 1});
    }

    void block_events(Handle entity, bool value) noexcept {
        void_handle(kBlockEvents, entity, value);
    }

    void keep_task(Handle entity, bool value) noexcept { void_handle(kKeepTask, entity, value); }
    void clear_tasks(Handle entity) noexcept { call(kClearTasks, {entity.lo, entity.hi, 1}); }
    void stand_still(Handle entity, int duration_ms) noexcept {
        call(kTaskStandStill, {entity.lo, entity.hi, static_cast<uint32_t>(duration_ms)});
    }

    std::optional<float> time_scale() noexcept {
        uint64_t r[4]{};
        if (!call(kGetScriptTimeScale, {}, r)) return std::nullopt;
        const float value = f32_value(r[0]);
        if (!std::isfinite(value) || value < 0.0F) return std::nullopt;
        return value == 0.0F ? 0.0F : value;  // Normalize negative zero.
    }

    bool set_time_scale(float scale) noexcept {
        if (!std::isfinite(scale) || scale < 0.0F) return false;
        return call(kSetTimeScale, {f32_bits(scale)});
    }

    void disable_control(uint32_t control_hash) noexcept {
        call(kDisableControl, {0, control_hash, 1});
    }

    void disable_firing() noexcept { call(kDisablePlayerFiring, {0, 1}); }

    void shoot_trigger(Handle shooter, Vec3 position) noexcept {
        call(kShootTrigger, {shooter.lo, shooter.hi, pack_xy(position.x, position.y), pack_z(position.z),
                             1, f32_bits(-1.0f), 0, f32_bits(-1.0f)});
    }

    void shoot_bullet(Vec3 from, Vec3 to, int damage_amount, uint32_t weapon,
                      Handle owner, bool audible) noexcept {
        call(kShootBullet,
             {pack_xy(from.x, from.y), pack_z(from.z), pack_xy(to.x, to.y), pack_z(to.z),
              static_cast<uint32_t>(damage_amount), 1, weapon, owner.lo, owner.hi,
              static_cast<uint64_t>(audible ? 1 : 0), f32_bits(-1.0f), 1});
    }

    void damage(Handle target, int amount, Handle source, uint32_t weapon) noexcept {
        call(kApplyDamage, {target.lo, target.hi, static_cast<uint32_t>(amount), 0,
                            source.lo, source.hi, 0, weapon});
    }

    void clear_last_damage(Handle target) noexcept {
        call(kClearLastDamage, {target.lo, target.hi});
    }

    void play_pain(Handle target) noexcept {
        call(kPlayPain, {target.lo, target.hi, 1, 0, 0, 0, 0});
    }

    void delete_ped(Handle entity) noexcept {
        if (!entity.valid()) {
            return;
        }
        alignas(16) Handle copy = entity;
        call(kDeletePed, {reinterpret_cast<uint64_t>(&copy)});
        if (exists(entity)) {
            // DELETE_PED zeroes its input handle; the fallback needs a fresh copy.
            alignas(16) Handle fallback = entity;
            call(kDeleteEntity, {reinterpret_cast<uint64_t>(&fallback)});
        }
    }

private:
    bool flag(uint64_t hash, Handle entity) noexcept {
        uint64_t r[4]{};
        return entity.valid() && call(hash, {entity.lo, entity.hi}, r) && r[0] != 0;
    }

    void void_handle(uint64_t hash, Handle entity, bool value) noexcept {
        call(hash, {entity.lo, entity.hi, static_cast<uint64_t>(value ? 1 : 0)});
    }

    const pengvin_host_api_t* host_;

    static constexpr uint64_t kPlayerPedId = 0x6471F11FF69D8A77ull;
    static constexpr uint64_t kDoesEntityExist = 0xD1F0E9882BD42914ull;
    static constexpr uint64_t kDecorGetInt = 0x889D0264BB249D8Dull;
    static constexpr uint64_t kIsEntityDead = 0x18AFB44582A4E077ull;
    static constexpr uint64_t kGetEntityHealth = 0x158C3F087DC97878ull;
    static constexpr uint64_t kGetEntityMaxHealth = 0x92E8F3C3EA28A89FULL;
    static constexpr uint64_t kIsPedHuman = 0x566D8862467FF9E2ull;
    static constexpr uint64_t kIsPedPlayer = 0x73934974EDACB3CBull;
    static constexpr uint64_t kIsPedRagdoll = 0xA7E3A4AAB81B1688ull;
    static constexpr uint64_t kIsPedSwimming = 0xED6A4B3D621CD89Cull;
    static constexpr uint64_t kIsPedFalling = 0x0E3B205C046D5EFDull;
    static constexpr uint64_t kIsPedInAnyVehicle = 0xE2DA35F466854298ull;
    static constexpr uint64_t kGetPerscharIndex = 0xC2AFEF69CD5E1C47ull;
    static constexpr uint64_t kGetEntityCoords = 0x6C660BB25792A0F9ull;
    static constexpr uint64_t kGetEntityHeading = 0x91D0AAF83DCF226Aull;
    static constexpr uint64_t kGetGameplayCamRot = 0xA7D6A859FDAD2D4Aull;
    static constexpr uint64_t kSetEntityCoordsNoOffset = 0x53E25C7ADC65CCAEull;
    static constexpr uint64_t kSetEntityHeading = 0xBA3B9AE430D463F9ull;
    static constexpr uint64_t kGetGroundZ = 0x9CE61954D5D63565ull;
    static constexpr uint64_t kGetBoneIndex = 0x3893EDB145357016ull;
    static constexpr uint64_t kGetBoneCoords = 0xBF1794B1E83F8039ull;
    static constexpr uint64_t kGetCurrentWeapon = 0x465FE2ABC5781BB4ull;
    static constexpr uint64_t kGetWeaponGroup = 0xAE6600DA1235EB35ull;
    static constexpr uint64_t kGetAmmoType = 0xCD94608B80152C74ull;
    static constexpr uint64_t kGetAmmo = 0xAA86B93EC62DDFCEull;
    static constexpr uint64_t kSetAmmo = 0xEE189281A02E1E0Full;
    static constexpr uint64_t kWeaponReady = 0x0D0D98B647F35D6Bull;
    static constexpr uint64_t kRefillCurrentWeapon = 0x543FAA0BF5D54848ull;
    static constexpr uint64_t kClearLos = 0xD2DC5E5303200848ull;
    static constexpr uint64_t kGetNearbyPeds = 0x8173B594DC070A03ull;
    static constexpr uint64_t kFreezeEntity = 0x294E68AB82610485ull;
    static constexpr uint64_t kSetInvincible = 0x3BD903475A3C78C9ull;
    static constexpr uint64_t kSetCanRagdoll = 0xA95AB1D54ED7C88Full;
    static constexpr uint64_t kSetVisible = 0x37B27ED0E86B4B03ull;
    static constexpr uint64_t kGetCanBeDamaged = 0x0D0FFA028A20618Cull;
    static constexpr uint64_t kSetCanBeDamaged = 0x46F179E0F2F92ADDull;
    static constexpr uint64_t kNoCollision = 0x7DDC3C721FC840F9ull;
    static constexpr uint64_t kSetMaxHealth = 0x7A68274AE9918309ull;
    static constexpr uint64_t kSetHealth = 0x742054EA53D89812ull;
    static constexpr uint64_t kSetMissionEntity = 0xF7D1A79123E63D77ull;
    static constexpr uint64_t kBlockEvents = 0x9268240B607556B2ull;
    static constexpr uint64_t kKeepTask = 0xF043FD1068E2C789ull;
    static constexpr uint64_t kClearTasks = 0xE9500D321E10C3EDull;
    static constexpr uint64_t kTaskStandStill = 0x126CE6A66E641EC1ull;
    static constexpr uint64_t kSetTimeScale = 0xAF7AB7A9697D509Full;
    // Statically verified for 1.0.2.1: this reads the same script-time-scale
    // global written by SET_TIME_SCALE (RVA 0x03E87A10 versus 0x03E91720).
    static constexpr uint64_t kGetScriptTimeScale = 0xAC6FA54338A21472ull;
    static constexpr uint64_t kDisableControl = 0xF863094301664992ull;
    static constexpr uint64_t kDisablePlayerFiring = 0x2A060376D68F6D60ull;
    static constexpr uint64_t kShootTrigger = 0xEAAB194FB3A80D82ull;
    static constexpr uint64_t kShootBullet = 0x389F90D37989AB34ull;
    static constexpr uint64_t kApplyDamage = 0x29C0E72B968EA831ull;
    static constexpr uint64_t kClearLastDamage = 0xB23102F044E65382ull;
    static constexpr uint64_t kPlayPain = 0xFC75A31343651E99ull;
    static constexpr uint64_t kDeletePed = 0x066C9A3A33F10EBFull;
    static constexpr uint64_t kDeleteEntity = 0x42E65B68B32C7387ull;
};

}  // namespace gunfu
