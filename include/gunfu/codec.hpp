#pragma once

#include <gunfu/resources.hpp>

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace gunfu {

struct PoseRow {
    uint16_t bone;
    Quat rotation;
};

struct PosePacket {
    uint32_t generation;
    uint64_t handle_lo;
    uint64_t handle_hi;
    std::vector<PoseRow> rows;
};

std::string encode_pose_packet(const PosePacket& packet);
bool decode_pose_packet(std::string_view text, PosePacket& out,
                        std::string* error = nullptr);

std::string encode_clear_packet(uint32_t generation);
bool decode_clear_packet(std::string_view text, uint32_t& generation);

struct DummySpawnPacket {
    uint32_t id = 0;
    uint64_t model = 0;
    Vec3 position{};
    float heading = 0.0F;
};

std::string encode_dummy_spawn_packet(const DummySpawnPacket& packet);
bool decode_dummy_spawn_packet(std::string_view text, DummySpawnPacket& out,
                               std::string* error = nullptr);

}  // namespace gunfu
