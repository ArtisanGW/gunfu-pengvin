#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <utility>
#include <vector>

namespace gunfu {

struct Vec3 {
    float x;
    float y;
    float z;
};

struct Quat {
    float x;
    float y;
    float z;
    float w;
};

struct Shot {
    float time;
    uint32_t bone_hash;
    int32_t type;
};

struct PoseSample {
    Vec3 root;
    std::vector<Quat> rotations;
};

using Bytes = std::vector<uint8_t>;

struct PoseTrack {
    std::shared_ptr<const Bytes> bytes;
    std::size_t offset = 0;
    uint32_t frames = 0;
    uint32_t bones = 0;

    Vec3 position(uint32_t frame) const;
    // Stored signed-int16 components converted to float, without rescaling.
    Quat rotation(uint32_t frame, uint32_t bone) const;
    Quat unit_rotation(uint32_t frame, uint32_t bone) const;
};

struct ControlTrack {
    std::shared_ptr<const Bytes> bytes;
    std::size_t offset = 0;
    uint32_t frames = 0;
};

struct ScalarTrack {
    std::shared_ptr<const Bytes> bytes;
    std::size_t offset = 0;
    uint32_t frames = 0;

    std::pair<float, float> get(uint32_t frame) const;
};

struct Clip {
    std::string id;
    std::string display_name;
    uint32_t orientation = 0;
    uint32_t frame_count = 0;
    uint32_t shot_count = 0;
    float duration = 0.0F;
    float placement = 0.0F;
    std::array<Shot, 6> shot_slots{};
    PoseTrack player_base;
    PoseTrack target_base;
    ControlTrack base_control;
    std::vector<PoseTrack> player_shots;
    std::vector<PoseTrack> target_shots;
    std::vector<ControlTrack> shot_controls;
};

struct Gfu5 {
    std::shared_ptr<const Bytes> bytes;
    std::vector<uint32_t> bone_ids;
    uint32_t phase_frame_count = 0;
    std::vector<Clip> clips;
};

struct Hold {
    std::string name;
    uint32_t frame_count = 0;
    uint32_t shot_count = 0;
    float duration = 0.0F;
    std::array<Shot, 2> shot_slots{};
    PoseTrack player;
    PoseTrack target;
    ControlTrack control;
    ScalarTrack scalars;
};

struct ThrowGrid {
    uint32_t count_a = 0;
    uint32_t count_b = 0;
    std::vector<float> axis_a;
    std::vector<float> axis_b;
    PoseTrack player;
    PoseTrack target;
    PoseTrack grid;

    uint32_t grid_index(uint32_t a, uint32_t b) const;
};

struct Gfh1 {
    std::shared_ptr<const Bytes> bytes;
    std::vector<uint32_t> bone_ids;
    uint32_t transition_frame_count = 0;
    float placement = 0.0F;
    std::array<Hold, 5> holds{};
    std::array<ThrowGrid, 2> grids{};
};

Gfu5 parse_gfu5(std::shared_ptr<const Bytes> data);
Gfh1 parse_gfh1(std::shared_ptr<const Bytes> data,
                const std::vector<uint32_t>& expected_bones);

// Samples at 30 fps. Time is clamped to the available frame range.
PoseSample sample_track(const PoseTrack& track, float time_seconds);
PoseSample sample_track_frame(const PoseTrack& track, uint32_t frame);
// Looping shot/transition tracks interpolate from the last frame back to frame zero.
PoseSample sample_track_loop(const PoseTrack& track, float time_seconds);
PoseSample blend_samples(const PoseSample& a, const PoseSample& b, float weight);

}  // namespace gunfu
