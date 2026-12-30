#include <gunfu/resources.hpp>

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <fstream>
#include <iostream>
#include <limits>
#include <memory>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace {

using gunfu::Bytes;
using gunfu::Gfh1;
using gunfu::Gfu5;
using gunfu::PoseSample;
using gunfu::PoseTrack;
using gunfu::Quat;
using gunfu::ScalarTrack;
using gunfu::Shot;
using gunfu::Vec3;

std::size_t check_count = 0;

void check(bool condition, const std::string& message) {
    ++check_count;
    if (!condition) {
        throw std::runtime_error(message);
    }
}

template <typename Exception, typename Function>
void expect_throw(Function&& function, const std::string& message) {
    try {
        function();
    } catch (const Exception&) {
        check(true, message);
        return;
    } catch (const std::exception& error) {
        throw std::runtime_error(message + ": wrong exception: " + error.what());
    } catch (...) {
        throw std::runtime_error(message + ": wrong non-standard exception");
    }
    throw std::runtime_error(message + ": no exception was thrown");
}

template <typename Function>
void expect_invalid(Function&& function, const std::string& message) {
    expect_throw<std::invalid_argument>(std::forward<Function>(function), message);
}

template <typename Function>
void expect_out_of_range(Function&& function, const std::string& message) {
    expect_throw<std::out_of_range>(std::forward<Function>(function), message);
}

bool near(float actual, float expected, float tolerance = 1.0e-5F) {
    return std::isfinite(actual) &&
           std::abs(actual - expected) <=
               tolerance * std::max(1.0F, std::abs(expected));
}

void check_shot(const Shot& shot, float time, uint32_t bone_hash, int32_t type,
                const std::string& context) {
    check(shot.time == time, context + ": shot time mismatch");
    check(shot.bone_hash == bone_hash, context + ": shot bone hash mismatch");
    check(shot.type == type, context + ": shot type mismatch");
}

std::shared_ptr<Bytes> read_resource(const char* path) {
    std::ifstream input(path, std::ios::binary | std::ios::ate);
    if (!input) {
        throw std::runtime_error(std::string("cannot open test resource: ") + path);
    }
    const std::streampos end = input.tellg();
    if (end < 0) {
        throw std::runtime_error(std::string("cannot size test resource: ") + path);
    }
    Bytes bytes(static_cast<std::size_t>(end));
    input.seekg(0, std::ios::beg);
    if (!bytes.empty()) {
        input.read(reinterpret_cast<char*>(bytes.data()),
                   static_cast<std::streamsize>(bytes.size()));
    }
    if (!input) {
        throw std::runtime_error(std::string("cannot read test resource: ") + path);
    }
    return std::make_shared<Bytes>(std::move(bytes));
}

std::shared_ptr<Bytes> copy_bytes(const std::shared_ptr<const Bytes>& source) {
    return std::make_shared<Bytes>(*source);
}

std::shared_ptr<Bytes> prefix_bytes(const std::shared_ptr<const Bytes>& source,
                                    std::size_t size) {
    check(size <= source->size(), "invalid test prefix size");
    return std::make_shared<Bytes>(
        source->begin(), source->begin() + static_cast<Bytes::difference_type>(size));
}

void write_u32(Bytes& bytes, std::size_t offset, uint32_t value) {
    check(offset <= bytes.size() && bytes.size() - offset >= 4,
          "invalid test u32 write");
    for (unsigned index = 0; index < 4; ++index) {
        bytes[offset + index] = static_cast<uint8_t>(value >> (index * 8));
    }
}

void append_u16(Bytes& bytes, uint16_t value) {
    bytes.push_back(static_cast<uint8_t>(value));
    bytes.push_back(static_cast<uint8_t>(value >> 8));
}

void append_i16(Bytes& bytes, int16_t value) {
    append_u16(bytes, std::bit_cast<uint16_t>(value));
}

void append_u32(Bytes& bytes, uint32_t value) {
    for (unsigned index = 0; index < 4; ++index) {
        bytes.push_back(static_cast<uint8_t>(value >> (index * 8)));
    }
}

void append_f32(Bytes& bytes, float value) {
    append_u32(bytes, std::bit_cast<uint32_t>(value));
}

std::shared_ptr<Bytes> make_sign_test_track() {
    auto bytes = std::make_shared<Bytes>();
    append_f32(*bytes, 0.0F);
    append_f32(*bytes, 0.0F);
    append_f32(*bytes, 0.0F);
    append_f32(*bytes, 10.0F);
    append_f32(*bytes, 20.0F);
    append_f32(*bytes, 30.0F);
    append_i16(*bytes, 0);
    append_i16(*bytes, 0);
    append_i16(*bytes, 0);
    append_i16(*bytes, 32767);
    append_i16(*bytes, 0);
    append_i16(*bytes, 0);
    append_i16(*bytes, 0);
    append_i16(*bytes, -32767);
    return bytes;
}

void test_actual_resources() {
    const auto gfu_data = read_resource(
        "resources/GUNFU_CLIPS.gfu5");
    const auto gfh_data = read_resource(
        "resources/GUNFU_HOLDS.gfh1");
    check(gfu_data->size() == 960808, "GFU5 resource size mismatch");
    check(gfh_data->size() == 953092, "GFH1 resource size mismatch");

    const Gfu5 gfu = gunfu::parse_gfu5(gfu_data);
    check(gfu.bytes.get() == gfu_data.get(), "GFU5 did not retain shared bytes");
    check(gfu.bone_ids.size() == 101, "GFU5 bone count mismatch");
    check(gfu.phase_frame_count == 48, "GFU5 phase frame count mismatch");
    check(gfu.clips.size() == 5, "GFU5 clip count mismatch");

    constexpr std::array<uint32_t, 8> first_bones{
        0x6686685cU, 0x8133de19U, 0x3314f242U, 0xaf6f89c0U,
        0x3ec3bb37U, 0x7e92b994U, 0x3d8f0672U, 0x1ab4c1e2U,
    };
    for (std::size_t index = 0; index < first_bones.size(); ++index) {
        check(gfu.bone_ids[index] == first_bones[index],
              "GFU5 leading bone ID mismatch");
    }
    check(gfu.bone_ids[98] == 0x1c20614bU &&
              gfu.bone_ids[99] == 0x229f14a7U &&
              gfu.bone_ids[100] == 0x0e4a4ee7U,
          "GFU5 trailing bone IDs mismatch");

    constexpr std::array<const char*, 5> ids{
        "head_off", "over_the_hip", "leg_and_head", "behind_you", "on_your_knees",
    };
    constexpr std::array<const char*, 5> display_names{
        "Head Off", "Over the Hip", "Leg and Head", "Behind You", "On Your Knees",
    };
    constexpr std::array<uint32_t, 5> frames{34, 64, 64, 70, 54};
    constexpr std::array<uint32_t, 5> shot_counts{1, 1, 2, 1, 1};
    constexpr std::array<uint32_t, 5> orientations{0, 0, 0, 0, 1};
    constexpr std::array<float, 5> durations{1.1F, 2.1F, 2.08F, 2.3F, 1.76F};
    constexpr std::array<std::size_t, 5> base_offsets{
        0x228, 0x21a3c, 0x4f640, 0x90bc4, 0xc0ef8,
    };

    for (std::size_t index = 0; index < gfu.clips.size(); ++index) {
        const gunfu::Clip& clip = gfu.clips[index];
        const std::string context = "clip " + std::to_string(index);
        check(clip.id == ids[index], context + ": ID mismatch");
        check(clip.display_name == display_names[index],
              context + ": display name mismatch");
        check(clip.frame_count == frames[index], context + ": frame count mismatch");
        check(clip.shot_count == shot_counts[index], context + ": shot count mismatch");
        check(clip.orientation == orientations[index],
              context + ": orientation mismatch");
        check(clip.duration == durations[index], context + ": duration mismatch");
        check(clip.player_base.offset == base_offsets[index],
              context + ": base offset mismatch");
        check(clip.player_base.bytes == gfu.bytes &&
                  clip.target_base.bytes == gfu.bytes &&
                  clip.base_control.bytes == gfu.bytes,
              context + ": track does not share resource bytes");
        check(clip.player_base.frames == frames[index] &&
                  clip.target_base.frames == frames[index] &&
                  clip.base_control.frames == frames[index],
              context + ": base track frame mismatch");
        check(clip.player_base.bones == 101 && clip.target_base.bones == 101,
              context + ": base track bone mismatch");
        check(clip.player_shots.size() == clip.shot_count &&
                  clip.target_shots.size() == clip.shot_count &&
                  clip.shot_controls.size() == clip.shot_count,
              context + ": shot track count mismatch");
        for (std::size_t shot = 0; shot < clip.shot_count; ++shot) {
            check(clip.player_shots[shot].frames == 48 &&
                      clip.player_shots[shot].bones == 101 &&
                      clip.target_shots[shot].frames == 48 &&
                      clip.target_shots[shot].bones == 101 &&
                      clip.shot_controls[shot].frames == 48,
                  context + ": shot track geometry mismatch");
        }
        for (std::size_t slot = clip.shot_count; slot < clip.shot_slots.size(); ++slot) {
            check(clip.shot_slots[slot].time == 0.0F &&
                      clip.shot_slots[slot].bone_hash == 0 &&
                      clip.shot_slots[slot].type == 0,
                  context + ": inactive shot slot is not zero");
        }
    }

    check(near(gfu.clips[0].placement, 1.4208799600601196F) &&
              near(gfu.clips[1].placement, 1.7067220211029053F) &&
              near(gfu.clips[2].placement, 2.2F) &&
              near(gfu.clips[3].placement, 2.3977696895599365F) &&
              near(gfu.clips[4].placement, 0.8F),
          "GFU5 placement values mismatch");

    const Vec3 first_position = gfu.clips[0].player_base.position(0);
    check(near(first_position.x, 6.697052594972774e-05F) &&
              near(first_position.y, 0.011887379921972752F) &&
              near(first_position.z, 0.010609387420117855F),
          "GFU5 root decoding mismatch");
    const Quat raw = gfu.clips[0].player_base.rotation(0, 0);
    check(raw.x == -500.0F && raw.y == -549.0F && raw.z == -10433.0F &&
              raw.w == 31053.0F,
          "GFU5 raw compressed rotation mismatch");
    const Quat unit = gfu.clips[0].player_base.unit_rotation(0, 0);
    check(near(unit.x, -0.015259173658295771F, 1.0e-6F) &&
              near(unit.y, -0.016754572676808757F, 1.0e-6F) &&
              near(unit.z, -0.3183979175539996F, 1.0e-6F) &&
              near(unit.w, 0.9476862392221173F, 1.0e-6F),
          "GFU5 unit rotation mismatch");

    check_shot(gfu.clips[0].shot_slots[0], 0.52F, 0x34c53e77U, 1, "head_off");
    check_shot(gfu.clips[1].shot_slots[0], 1.55F, 0x34c53e77U, 1, "over_the_hip");
    check_shot(gfu.clips[2].shot_slots[0], 0.74F, 0x364e7f26U, 0, "leg_and_head");
    check_shot(gfu.clips[2].shot_slots[1], 1.52F, 0x34c53e77U, 1, "leg_and_head");
    check_shot(gfu.clips[3].shot_slots[0], 1.75F, 0x34c53e77U, 1, "behind_you");
    check_shot(gfu.clips[4].shot_slots[0], 1.22F, 0x34c53e77U, 1, "on_your_knees");

    const Gfh1 gfh = gunfu::parse_gfh1(gfh_data, gfu.bone_ids);
    check(gfh.bytes.get() == gfh_data.get(), "GFH1 did not retain shared bytes");
    check(gfh.bone_ids == gfu.bone_ids, "GFH1/GFU5 bone table mismatch");
    check(gfh.transition_frame_count == 120, "GFH1 transition frame count mismatch");
    check(gfh.placement == 0.95F, "GFH1 placement mismatch");

    constexpr std::array<const char*, 5> hold_names{
        "throw", "execute_s", "down", "execute_g", "up",
    };
    constexpr std::array<uint32_t, 5> hold_frames{50, 30, 42, 34, 30};
    constexpr std::array<uint32_t, 5> hold_shot_counts{0, 2, 0, 2, 0};
    constexpr std::array<float, 5> hold_durations{1.62F, 0.95F, 1.36F, 1.08F, 0.94F};
    constexpr std::array<std::size_t, 5> hold_offsets{
        0x1dc, 0x14a30, 0x20f44, 0x32318, 0x4026c,
    };
    constexpr std::array<float, 5> first_scalars{
        0.0F, 3.1415927410125732F, 3.1415927410125732F,
        4.71238899230957F, 4.71238899230957F,
    };
    constexpr std::array<float, 5> last_scalars{
        3.1415927410125732F, 3.1415927410125732F, 4.71238899230957F,
        4.71238899230957F, 4.71238899230957F,
    };

    for (std::size_t index = 0; index < gfh.holds.size(); ++index) {
        const gunfu::Hold& hold = gfh.holds[index];
        const std::string context = "hold " + std::to_string(index);
        check(hold.name == hold_names[index], context + ": name mismatch");
        check(hold.frame_count == hold_frames[index], context + ": frames mismatch");
        check(hold.shot_count == hold_shot_counts[index], context + ": shots mismatch");
        check(hold.duration == hold_durations[index], context + ": duration mismatch");
        check(hold.player.offset == hold_offsets[index], context + ": offset mismatch");
        check(hold.player.frames == hold.frame_count &&
                  hold.target.frames == hold.frame_count &&
                  hold.control.frames == hold.frame_count &&
                  hold.scalars.frames == hold.frame_count,
              context + ": track frames mismatch");
        check(hold.player.bones == 101 && hold.target.bones == 101,
              context + ": track bones mismatch");
        const auto first = hold.scalars.get(0);
        const auto last = hold.scalars.get(hold.frame_count - 1);
        check(first.first == first_scalars[index] && first.second == 0.0F,
              context + ": first scalar pair mismatch");
        check(last.first == last_scalars[index] && last.second == 0.0F,
              context + ": last scalar pair mismatch");
        for (std::size_t slot = hold.shot_count; slot < hold.shot_slots.size(); ++slot) {
            check(hold.shot_slots[slot].time == 0.0F &&
                      hold.shot_slots[slot].bone_hash == 0 &&
                      hold.shot_slots[slot].type == 0,
                  context + ": inactive shot slot is not zero");
        }
    }

    check_shot(gfh.holds[1].shot_slots[0], 0.44F, 0xa54d1d66U, 0, "execute_s");
    check_shot(gfh.holds[1].shot_slots[1], 0.72F, 0x34c53e77U, 1, "execute_s");
    check_shot(gfh.holds[3].shot_slots[0], 0.46F, 0x2b3fa955U, 0, "execute_g");
    check_shot(gfh.holds[3].shot_slots[1], 0.86F, 0x34c53e77U, 1, "execute_g");

    check(gfh.grids[0].count_a == 25 && gfh.grids[0].count_b == 7 &&
              gfh.grids[1].count_a == 25 && gfh.grids[1].count_b == 5,
          "GFH1 grid counts mismatch");
    constexpr std::array<std::size_t, 2> grid_player_offsets{0x4c7d4, 0x9f9c0};
    constexpr std::array<std::size_t, 2> grid_pose_offsets{0x7c894, 0xcfa80};
    for (std::size_t index = 0; index < gfh.grids.size(); ++index) {
        const gunfu::ThrowGrid& grid = gfh.grids[index];
        check(grid.axis_a.size() == grid.count_a && grid.axis_b.size() == grid.count_b,
              "grid axis size mismatch");
        check(grid.player.frames == 120 && grid.target.frames == 120 &&
                  grid.player.bones == 101 && grid.target.bones == 101,
              "grid transition track geometry mismatch");
        check(grid.grid.frames == grid.count_a * grid.count_b &&
                  grid.grid.bones == 101,
              "grid pose track geometry mismatch");
        check(grid.player.offset == grid_player_offsets[index] &&
                  grid.grid.offset == grid_pose_offsets[index],
              "grid track offset mismatch");
        for (uint32_t b = 0; b < grid.count_b; ++b) {
            for (uint32_t a = 0; a < grid.count_a; ++a) {
                check(grid.grid_index(a, b) == b * grid.count_a + a,
                      "grid index is not b*count_a+a");
            }
        }
    }
    check(near(gfh.grids[0].axis_a[0], -4.188790321350098F) &&
              gfh.grids[0].axis_a[16] == 0.0F && gfh.grids[0].axis_b[3] == 0.0F &&
              gfh.grids[1].axis_a[0] == -3.1415927410125732F &&
              gfh.grids[1].axis_a[24] == 3.1415927410125732F &&
              gfh.grids[1].axis_b[1] == 0.0F,
          "grid axis values mismatch");
    const Vec3 cell = gfh.grids[0].grid.position(gfh.grids[0].grid_index(0, 0));
    check(near(cell.x, 0.0625F) && near(cell.y, 0.09249997138977051F) &&
              near(cell.z, -0.42000001668930054F),
          "grid cell position mismatch");

    expect_out_of_range([&] { (void)gfu.clips[0].player_base.position(34); },
                        "pose position accepted an out-of-range frame");
    expect_out_of_range([&] { (void)gfu.clips[0].player_base.rotation(34, 0); },
                        "pose rotation accepted an out-of-range frame");
    expect_out_of_range([&] { (void)gfu.clips[0].player_base.rotation(0, 101); },
                        "pose rotation accepted an out-of-range bone");
    expect_out_of_range([&] { (void)gfh.holds[0].scalars.get(50); },
                        "scalar track accepted an out-of-range frame");
    expect_out_of_range([&] { (void)gfh.grids[0].grid_index(25, 0); },
                        "grid accepted an out-of-range A index");
    expect_out_of_range([&] { (void)gfh.grids[0].grid_index(0, 7); },
                        "grid accepted an out-of-range B index");

    std::vector<uint32_t> wrong_bones = gfu.bone_ids;
    wrong_bones[37] ^= 0x80000000U;
    expect_invalid([&] { (void)gunfu::parse_gfh1(gfh_data, wrong_bones); },
                   "GFH1 accepted a cross-resource bone mismatch");
    wrong_bones.pop_back();
    expect_invalid([&] { (void)gunfu::parse_gfh1(gfh_data, wrong_bones); },
                   "GFH1 accepted a cross-resource bone-count mismatch");
}

void test_malformed_resources() {
    const auto gfu_data = read_resource(
        "resources/GUNFU_CLIPS.gfu5");
    const auto gfh_data = read_resource(
        "resources/GUNFU_HOLDS.gfh1");
    const Gfu5 gfu = gunfu::parse_gfu5(gfu_data);

    expect_invalid([] { (void)gunfu::parse_gfu5(std::shared_ptr<const Bytes>{}); },
                   "GFU5 accepted null data");
    expect_invalid(
        [&] { (void)gunfu::parse_gfh1(std::shared_ptr<const Bytes>{}, gfu.bone_ids); },
        "GFH1 accepted null data");

    constexpr std::array<std::size_t, 9> gfu_truncations{
        0, 1, 3, 4, 15, 16, 0x1a4, 0x228, 960807,
    };
    for (const std::size_t size : gfu_truncations) {
        const auto truncated = prefix_bytes(gfu_data, size);
        expect_invalid([&] { (void)gunfu::parse_gfu5(truncated); },
                       "GFU5 accepted truncation at " + std::to_string(size));
    }
    constexpr std::array<std::size_t, 6> gfh_truncations{
        0, 3, 19, 20, 0x1dc, 953091,
    };
    for (const std::size_t size : gfh_truncations) {
        const auto truncated = prefix_bytes(gfh_data, size);
        expect_invalid(
            [&] { (void)gunfu::parse_gfh1(truncated, gfu.bone_ids); },
            "GFH1 accepted truncation at " + std::to_string(size));
    }

    auto trailing = copy_bytes(gfu_data);
    trailing->push_back(0);
    expect_invalid([&] { (void)gunfu::parse_gfu5(trailing); },
                   "GFU5 accepted trailing data");
    trailing = copy_bytes(gfh_data);
    trailing->push_back(0);
    expect_invalid([&] { (void)gunfu::parse_gfh1(trailing, gfu.bone_ids); },
                   "GFH1 accepted trailing data");

    auto bad = copy_bytes(gfu_data);
    (*bad)[0] = 'X';
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); }, "GFU5 accepted bad magic");
    bad = copy_bytes(gfu_data);
    write_u32(*bad, 4, 0);
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); },
                   "GFU5 accepted zero bones");
    bad = copy_bytes(gfu_data);
    write_u32(*bad, 4, std::numeric_limits<uint32_t>::max());
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); },
                   "GFU5 accepted an overflowing bone count");
    bad = copy_bytes(gfu_data);
    write_u32(*bad, 8, 33);
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); },
                   "GFU5 accepted too many clips");
    bad = copy_bytes(gfu_data);
    write_u32(*bad, 12, 1);
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); },
                   "GFU5 accepted too few phase frames");
    bad = copy_bytes(gfu_data);
    write_u32(*bad, 0x1a4 + 0x28, 2);
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); },
                   "GFU5 accepted bad orientation");
    bad = copy_bytes(gfu_data);
    write_u32(*bad, 0x1a4 + 0x2c, 1001);
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); },
                   "GFU5 accepted too many base frames");
    bad = copy_bytes(gfu_data);
    write_u32(*bad, 0x1a4 + 0x38, 0);
    expect_invalid([&] { (void)gunfu::parse_gfu5(bad); },
                   "GFU5 accepted zero clip shots");

    bad = copy_bytes(gfh_data);
    (*bad)[0] = 'X';
    expect_invalid([&] { (void)gunfu::parse_gfh1(bad, gfu.bone_ids); },
                   "GFH1 accepted bad magic");
    bad = copy_bytes(gfh_data);
    write_u32(*bad, 8, 4);
    expect_invalid([&] { (void)gunfu::parse_gfh1(bad, gfu.bone_ids); },
                   "GFH1 accepted four holds");
    bad = copy_bytes(gfh_data);
    write_u32(*bad, 12, 1001);
    expect_invalid([&] { (void)gunfu::parse_gfh1(bad, gfu.bone_ids); },
                   "GFH1 accepted too many transition frames");
    bad = copy_bytes(gfh_data);
    write_u32(*bad, 0x4c74c, 1);
    expect_invalid([&] { (void)gunfu::parse_gfh1(bad, gfu.bone_ids); },
                   "GFH1 accepted a one-element grid axis");

    PoseTrack broken = gfu.clips[0].player_base;
    broken.bytes.reset();
    expect_invalid([&] { (void)broken.position(0); },
                   "pose accessor accepted null bytes");
    broken = gfu.clips[0].player_base;
    broken.offset = broken.bytes->size() + 1;
    expect_invalid([&] { (void)broken.position(0); },
                   "pose accessor accepted an out-of-bounds offset");
    broken = gfu.clips[0].player_base;
    broken.frames = std::numeric_limits<uint32_t>::max();
    broken.bones = std::numeric_limits<uint32_t>::max();
    expect_invalid([&] { (void)broken.rotation(0, 0); },
                   "pose accessor accepted overflowing geometry");

    ScalarTrack scalars = gfu.clips[0].player_base.bytes
                              ? ScalarTrack{gfu.clips[0].player_base.bytes, 0, 2}
                              : ScalarTrack{};
    scalars.frames = std::numeric_limits<uint32_t>::max();
    expect_invalid([&] { (void)scalars.get(0); },
                   "scalar accessor accepted overflowing geometry");
}

void test_interpolation() {
    const auto bytes = make_sign_test_track();
    PoseTrack track;
    track.bytes = bytes;
    track.frames = 2;
    track.bones = 1;
    check(bytes->size() == 40, "synthetic pose track has wrong size");
    check(track.rotation(0, 0).w == 32767.0F &&
              track.rotation(1, 0).w == -32767.0F,
          "synthetic raw rotation mismatch");
    check(near(track.unit_rotation(0, 0).w, 1.0F) &&
              near(track.unit_rotation(1, 0).w, -1.0F),
          "synthetic unit rotation mismatch");

    const PoseSample halfway = gunfu::sample_track(track, 1.0F / 60.0F);
    check(near(halfway.root.x, 5.0F) && near(halfway.root.y, 10.0F) &&
              near(halfway.root.z, 15.0F),
          "root interpolation is not linear at 30 fps");
    check(halfway.rotations.size() == 1 &&
              near(halfway.rotations[0].x, 0.0F) &&
              near(halfway.rotations[0].y, 0.0F) &&
              near(halfway.rotations[0].z, 0.0F) &&
              near(halfway.rotations[0].w, 1.0F),
          "sample_track did not sign-correct and normalize nlerp");

    const PoseSample before = gunfu::sample_track(track, -100.0F);
    const PoseSample after = gunfu::sample_track(track, 100.0F);
    check(near(before.root.x, 0.0F) && near(before.root.y, 0.0F) &&
              near(before.root.z, 0.0F) && near(before.rotations[0].w, 1.0F),
          "sample_track did not clamp to the first frame");
    check(near(after.root.x, 10.0F) && near(after.root.y, 20.0F) &&
              near(after.root.z, 30.0F) &&
              near(std::abs(after.rotations[0].w), 1.0F),
          "sample_track did not clamp to the last frame");

    const PoseSample loop_wrap = gunfu::sample_track_loop(track, 3.0F / 60.0F);
    check(near(loop_wrap.root.x, 5.0F) && near(loop_wrap.root.y, 10.0F) &&
              near(loop_wrap.root.z, 15.0F) && near(std::abs(loop_wrap.rotations[0].w), 1.0F),
          "looping track did not interpolate from its last frame to frame zero");
    const PoseSample loop_full = gunfu::sample_track_loop(track, 2.0F / 30.0F);
    check(near(loop_full.root.x, 0.0F) && near(loop_full.root.y, 0.0F) &&
              near(loop_full.root.z, 0.0F),
          "looping track did not wrap at its exact frame count");
    const PoseSample loop_negative = gunfu::sample_track_loop(track, -1.0F / 60.0F);
    check(near(loop_negative.root.x, 5.0F) && near(loop_negative.root.y, 10.0F) &&
              near(loop_negative.root.z, 15.0F),
          "looping track did not wrap negative time");
    const PoseSample exact = gunfu::sample_track_frame(track, 1);
    check(near(exact.root.x, 10.0F) && near(exact.root.y, 20.0F) &&
              near(exact.root.z, 30.0F) && near(std::abs(exact.rotations[0].w), 1.0F),
          "exact frame sampling did not select the requested grid cell");
    expect_out_of_range([&] { (void)gunfu::sample_track_frame(track, 2); },
                        "exact frame sampling accepted an out-of-range frame");

    expect_invalid([&] {
        (void)gunfu::sample_track(track, std::numeric_limits<float>::quiet_NaN());
    }, "sample_track accepted NaN time");
    expect_invalid([&] {
        (void)gunfu::sample_track(track, std::numeric_limits<float>::infinity());
    }, "sample_track accepted infinite time");
    const PoseTrack empty;
    expect_invalid([&] { (void)gunfu::sample_track(empty, 0.0F); },
                   "sample_track accepted an empty track");

    auto zero_bytes = std::make_shared<Bytes>(*bytes);
    std::fill(zero_bytes->begin() + 24, zero_bytes->end(), 0);
    PoseTrack zero_track = track;
    zero_track.bytes = zero_bytes;
    expect_invalid([&] { (void)zero_track.unit_rotation(0, 0); },
                   "unit_rotation accepted a zero quaternion");
    expect_invalid([&] { (void)gunfu::sample_track(zero_track, 0.0F); },
                   "sample_track accepted a zero quaternion");

    auto nan_bytes = std::make_shared<Bytes>(*bytes);
    write_u32(*nan_bytes, 0, 0x7fc00000U);
    PoseTrack nan_track = track;
    nan_track.bytes = nan_bytes;
    expect_invalid([&] { (void)gunfu::sample_track(nan_track, 0.0F); },
                   "sample_track accepted a non-finite root");

    const float diagonal = std::sqrt(0.5F);
    PoseSample a{Vec3{0.0F, 2.0F, 4.0F}, {Quat{0.0F, 0.0F, 0.0F, 1.0F}}};
    PoseSample b{Vec3{10.0F, 14.0F, 18.0F},
                 {Quat{-diagonal, 0.0F, 0.0F, -diagonal}}};
    const PoseSample blended = gunfu::blend_samples(a, b, 0.5F);
    check(near(blended.root.x, 5.0F) && near(blended.root.y, 8.0F) &&
              near(blended.root.z, 11.0F),
          "blend_samples root interpolation mismatch");
    check(blended.rotations.size() == 1 &&
              near(blended.rotations[0].x, 0.38268343236509F, 1.0e-6F) &&
              near(blended.rotations[0].y, 0.0F) &&
              near(blended.rotations[0].z, 0.0F) &&
              near(blended.rotations[0].w, 0.92387953251129F, 1.0e-6F),
          "blend_samples sign-corrected normalized nlerp mismatch");

    PoseSample mismatched = b;
    mismatched.rotations.push_back(Quat{0.0F, 0.0F, 0.0F, 1.0F});
    expect_invalid([&] { (void)gunfu::blend_samples(a, mismatched, 0.5F); },
                   "blend_samples accepted mismatched bone counts");
    PoseSample zero = b;
    zero.rotations[0] = Quat{0.0F, 0.0F, 0.0F, 0.0F};
    expect_invalid([&] { (void)gunfu::blend_samples(a, zero, 0.5F); },
                   "blend_samples accepted a zero quaternion");
    expect_invalid([&] {
        (void)gunfu::blend_samples(a, b, std::numeric_limits<float>::quiet_NaN());
    }, "blend_samples accepted NaN weight");
    expect_invalid([&] { (void)gunfu::blend_samples(a, b, -0.01F); },
                   "blend_samples accepted a negative weight");
    expect_invalid([&] { (void)gunfu::blend_samples(a, b, 1.01F); },
                   "blend_samples accepted a weight above one");
}

void run_resource_tests() {
    test_actual_resources();
    test_malformed_resources();
    test_interpolation();
    std::cout << "resource tests passed (" << check_count << " checks)\n";
}

}  // namespace

void run_codec_tests();

int main() {
    try {
        run_resource_tests();
        run_codec_tests();
        std::cout << "all tests passed\n";
        return 0;
    } catch (const std::exception& error) {
        std::cerr << "test failure: " << error.what() << '\n';
        return 1;
    }
}
