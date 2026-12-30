#include <gunfu/codec.hpp>

#include <array>
#include <bit>
#include <cstddef>
#include <cstdint>
#include <iostream>
#include <limits>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace {

using gunfu::PosePacket;
using gunfu::PoseRow;
using gunfu::Quat;

std::size_t check_count = 0;

void check(bool condition, const std::string& message) {
    ++check_count;
    if (!condition) {
        throw std::runtime_error(message);
    }
}

template <typename Function>
void expect_invalid(Function&& function, const std::string& message) {
    try {
        function();
    } catch (const std::invalid_argument&) {
        check(true, message);
        return;
    } catch (const std::exception& error) {
        throw std::runtime_error(message + ": wrong exception: " + error.what());
    } catch (...) {
        throw std::runtime_error(message + ": wrong non-standard exception");
    }
    throw std::runtime_error(message + ": no exception was thrown");
}

float float_from_bits(uint32_t bits) {
    return std::bit_cast<float>(bits);
}

uint32_t float_bits(float value) {
    return std::bit_cast<uint32_t>(value);
}

PosePacket make_exact_packet() {
    PosePacket packet{};
    packet.generation = 0x00000001U;
    packet.handle_lo = 0x0123456789abcdefULL;
    packet.handle_hi = 0xfedcba9876543210ULL;
    packet.rows.push_back(PoseRow{
        0x000aU,
        Quat{float_from_bits(0x3f800000U), float_from_bits(0xc0000000U),
             float_from_bits(0x80000000U), float_from_bits(0x3f000000U)},
    });
    return packet;
}

void expect_bad_pose(std::string_view text, const std::string& context) {
    PosePacket out{};
    out.generation = 0x12345678U;
    out.handle_lo = 11;
    out.handle_hi = 22;
    out.rows.resize(2);
    std::string error;
    check(!gunfu::decode_pose_packet(text, out, &error),
          context + ": malformed pose packet was accepted");
    check(!error.empty(), context + ": decode failure did not set an error");
    check(out.generation == 0x12345678U && out.handle_lo == 11 &&
              out.handle_hi == 22 && out.rows.size() == 2,
          context + ": failed decode modified the output");
}

void test_exact_round_trip() {
    const PosePacket packet = make_exact_packet();
    const std::string encoded = gunfu::encode_pose_packet(packet);
    const std::string expected =
        "G1"
        "00000001"
        "0123456789abcdef"
        "fedcba9876543210"
        "0001"
        "000a"
        "3f800000"
        "c0000000"
        "80000000"
        "3f000000";
    check(encoded == expected, "pose packet exact ASCII encoding mismatch");
    check(encoded.size() == 82, "one-row pose packet size mismatch");

    PosePacket decoded{};
    std::string error = "stale error";
    check(gunfu::decode_pose_packet(encoded, decoded, &error),
          "valid pose packet was rejected: " + error);
    check(error.empty(), "successful decode did not clear the error");
    check(decoded.generation == packet.generation &&
              decoded.handle_lo == packet.handle_lo &&
              decoded.handle_hi == packet.handle_hi,
          "pose packet integer round trip mismatch");
    check(decoded.rows.size() == 1 && decoded.rows[0].bone == 0x000aU,
          "pose packet row count or bone mismatch");
    check(float_bits(decoded.rows[0].rotation.x) == 0x3f800000U &&
              float_bits(decoded.rows[0].rotation.y) == 0xc0000000U &&
              float_bits(decoded.rows[0].rotation.z) == 0x80000000U &&
              float_bits(decoded.rows[0].rotation.w) == 0x3f000000U,
          "pose packet float bit round trip mismatch");
    check(gunfu::encode_pose_packet(decoded) == encoded,
          "pose packet re-encode mismatch");

    PosePacket bit_packet{};
    bit_packet.generation = 0x89abcdefU;
    bit_packet.handle_lo = 0x8000000000000001ULL;
    bit_packet.handle_hi = 0xffffffffffffffffULL;
    bit_packet.rows = {
        PoseRow{0x0000U,
                Quat{float_from_bits(0x80000000U), float_from_bits(0x00000001U),
                     float_from_bits(0x80000001U), float_from_bits(0x7f7fffffU)}},
        PoseRow{0xffffU,
                Quat{float_from_bits(0xff7fffffU), float_from_bits(0xbf800000U),
                     float_from_bits(0x00000000U), float_from_bits(0x3f800000U)}},
    };
    const std::string bit_encoded = gunfu::encode_pose_packet(bit_packet);
    PosePacket bit_decoded{};
    check(gunfu::decode_pose_packet(bit_encoded, bit_decoded),
          "signed/subnormal float packet was rejected");
    check(bit_decoded.generation == 0x89abcdefU &&
              bit_decoded.handle_lo == 0x8000000000000001ULL &&
              bit_decoded.handle_hi == 0xffffffffffffffffULL &&
              bit_decoded.rows.size() == 2,
          "high-bit integer round trip mismatch");
    for (std::size_t row = 0; row < bit_packet.rows.size(); ++row) {
        check(bit_decoded.rows[row].bone == bit_packet.rows[row].bone,
              "uint16 bone round trip mismatch");
        const Quat& expected_rotation = bit_packet.rows[row].rotation;
        const Quat& actual_rotation = bit_decoded.rows[row].rotation;
        check(float_bits(actual_rotation.x) == float_bits(expected_rotation.x) &&
                  float_bits(actual_rotation.y) == float_bits(expected_rotation.y) &&
                  float_bits(actual_rotation.z) == float_bits(expected_rotation.z) &&
                  float_bits(actual_rotation.w) == float_bits(expected_rotation.w),
              "signed zero/subnormal/finite float bits did not round trip");
    }

    PosePacket empty{};
    empty.generation = 0;
    empty.handle_lo = 1;
    empty.handle_hi = 2;
    const std::string empty_encoded = gunfu::encode_pose_packet(empty);
    check(empty_encoded.size() == 46, "zero-row pose packet size mismatch");
    PosePacket empty_decoded{};
    check(gunfu::decode_pose_packet(empty_encoded, empty_decoded) &&
              empty_decoded.generation == 0 && empty_decoded.rows.empty(),
          "zero-row pose packet round trip mismatch");
}

void test_maximum_size() {
    PosePacket packet{};
    packet.generation = 0xffffffffU;
    packet.handle_lo = 1;
    packet.handle_hi = 0x8000000000000000ULL;
    packet.rows.reserve(101);
    for (uint32_t index = 0; index < 101; ++index) {
        packet.rows.push_back(PoseRow{
            static_cast<uint16_t>(index),
            Quat{static_cast<float>(index), -static_cast<float>(index), 0.5F, -0.0F},
        });
    }
    const std::string encoded = gunfu::encode_pose_packet(packet);
    check(encoded.size() == 3682, "101-row pose packet has wrong exact size");
    check(encoded.size() <= 4096, "maximum pose packet exceeds 4096 bytes");

    PosePacket decoded{};
    check(gunfu::decode_pose_packet(encoded, decoded),
          "101-row pose packet was rejected");
    check(decoded.rows.size() == 101, "101-row pose packet row count mismatch");
    for (std::size_t index = 0; index < decoded.rows.size(); ++index) {
        check(decoded.rows[index].bone == packet.rows[index].bone &&
                  float_bits(decoded.rows[index].rotation.x) ==
                      float_bits(packet.rows[index].rotation.x) &&
                  float_bits(decoded.rows[index].rotation.y) ==
                      float_bits(packet.rows[index].rotation.y) &&
                  float_bits(decoded.rows[index].rotation.z) ==
                      float_bits(packet.rows[index].rotation.z) &&
                  float_bits(decoded.rows[index].rotation.w) ==
                      float_bits(packet.rows[index].rotation.w),
              "maximum-size packet row round trip mismatch");
    }

    packet.rows.push_back(PoseRow{101U, Quat{0.0F, 0.0F, 0.0F, 1.0F}});
    expect_invalid([&] { (void)gunfu::encode_pose_packet(packet); },
                   "encoder accepted 102 rows");
}

void test_malformed_pose_packets() {
    const std::string valid = gunfu::encode_pose_packet(make_exact_packet());
    expect_bad_pose("", "empty pose packet");
    expect_bad_pose("G1", "short pose packet");
    expect_bad_pose(std::string_view(valid).substr(0, 45), "short pose header");
    expect_bad_pose(std::string_view(valid).substr(0, 81), "truncated pose row");
    expect_bad_pose(valid + "0", "trailing pose data");
    expect_bad_pose(valid + std::string(1, '\0'), "trailing NUL pose data");
    expect_bad_pose(std::string(4097, '0'), "oversize pose packet");

    std::string bad = valid;
    bad[0] = 'X';
    expect_bad_pose(bad, "bad pose magic");
    bad = valid;
    bad[10] = 'A';
    expect_bad_pose(bad, "uppercase pose hex");
    bad = valid;
    bad[10] = 'g';
    expect_bad_pose(bad, "non-hex pose data");
    bad = valid;
    bad[50] = 'A';
    expect_bad_pose(bad, "uppercase row hex");

    bad = valid;
    bad.replace(42, 4, "0000");
    expect_bad_pose(bad, "row count too small with trailing row");
    bad = valid;
    bad.replace(42, 4, "0002");
    expect_bad_pose(bad, "row count too large for available data");
    bad = valid.substr(0, 46);
    bad.replace(42, 4, "0066");
    expect_bad_pose(bad, "102-row decode attempt");

    bad = valid;
    bad.replace(10, 16, "0000000000000000");
    bad.replace(26, 16, "0000000000000000");
    expect_bad_pose(bad, "zero handle");

    // A native handle is valid when either u64 cell is nonzero. Preserve both
    // cells exactly rather than imposing an additional low/high restriction.
    bad = valid;
    bad.replace(10, 16, "0000000000000000");
    PosePacket zero_low{};
    check(gunfu::decode_pose_packet(bad, zero_low) && zero_low.handle_lo == 0 &&
              zero_low.handle_hi == 0xfedcba9876543210ULL,
          "valid zero-low handle was rejected");
    bad = valid;
    bad.replace(26, 16, "0000000000000000");
    PosePacket zero_high{};
    check(gunfu::decode_pose_packet(bad, zero_high) &&
              zero_high.handle_lo == 0x0123456789abcdefULL && zero_high.handle_hi == 0,
          "valid zero-high handle was rejected");

    bad = valid;
    bad.replace(50, 8, "7f800000");
    expect_bad_pose(bad, "infinite quaternion component");
    bad = valid;
    bad.replace(74, 8, "7fc00000");
    expect_bad_pose(bad, "NaN quaternion component");

    PosePacket out{};
    check(!gunfu::decode_pose_packet("bad", out, nullptr),
          "nullptr error output changed malformed-input result");

    PosePacket packet = make_exact_packet();
    packet.handle_lo = 0;
    check(gunfu::decode_pose_packet(gunfu::encode_pose_packet(packet), packet),
          "encoder rejected a valid zero-low handle");
    packet = make_exact_packet();
    packet.handle_hi = 0;
    check(gunfu::decode_pose_packet(gunfu::encode_pose_packet(packet), packet),
          "encoder rejected a valid zero-high handle");
    packet = make_exact_packet();
    packet.handle_lo = 0;
    packet.handle_hi = 0;
    expect_invalid([&] { (void)gunfu::encode_pose_packet(packet); },
                   "encoder accepted a zero handle");

    constexpr std::array<float Quat::*, 4> components{
        &Quat::x, &Quat::y, &Quat::z, &Quat::w,
    };
    for (float Quat::* const component : components) {
        packet = make_exact_packet();
        packet.rows[0].rotation.*(component) =
            std::numeric_limits<float>::infinity();
        expect_invalid([&] { (void)gunfu::encode_pose_packet(packet); },
                       "encoder accepted an infinite quaternion component");
        packet.rows[0].rotation.*(component) =
            std::numeric_limits<float>::quiet_NaN();
        expect_invalid([&] { (void)gunfu::encode_pose_packet(packet); },
                       "encoder accepted a NaN quaternion component");
    }
}

void test_clear_packets() {
    check(gunfu::encode_clear_packet(0x89abcdefU) == "C189abcdef",
          "clear packet exact encoding mismatch");
    check(gunfu::encode_clear_packet(0).size() == 10 &&
              gunfu::encode_clear_packet(0) == "C100000000",
          "zero-generation clear packet mismatch");

    uint32_t generation = 0;
    check(gunfu::decode_clear_packet("C189abcdef", generation) &&
              generation == 0x89abcdefU,
          "clear packet decode mismatch");
    check(gunfu::decode_clear_packet("C100000000", generation) && generation == 0,
          "zero-generation clear packet decode mismatch");
    check(gunfu::decode_clear_packet("C1ffffffff", generation) &&
              generation == 0xffffffffU,
          "maximum-generation clear packet decode mismatch");

    const std::string valid = gunfu::encode_clear_packet(0x89abcdefU);
    std::vector<std::string> malformed{
        "", valid.substr(0, 9), valid + "0", "X1" + valid.substr(2),
        "C1ABCDEF01", "C1gggggggg",
    };
    std::string embedded_nul = valid;
    embedded_nul[5] = '\0';
    malformed.push_back(embedded_nul);
    for (const std::string& text : malformed) {
        generation = 0x12345678U;
        check(!gunfu::decode_clear_packet(text, generation),
              "malformed clear packet was accepted");
        check(generation == 0x12345678U,
              "failed clear decode modified the generation");
    }
}

void test_dummy_spawn_packets() {
    gunfu::DummySpawnPacket packet{};
    packet.id = 0x1234abcdU;
    packet.model = 0x0123456789abcdefULL;
    packet.position = gunfu::Vec3{1.0F, -2.0F, 0.5F};
    packet.heading = -0.0F;
    const std::string encoded = gunfu::encode_dummy_spawn_packet(packet);
    const std::string expected =
        "D1" "1234abcd" "0123456789abcdef" "3f800000" "c0000000" "3f000000" "80000000";
    check(encoded == expected && encoded.size() == 58,
          "dummy spawn exact encoding mismatch");

    gunfu::DummySpawnPacket decoded{};
    std::string error = "stale";
    check(gunfu::decode_dummy_spawn_packet(encoded, decoded, &error) && error.empty() &&
              decoded.id == packet.id && decoded.model == packet.model &&
              float_bits(decoded.position.x) == 0x3f800000U &&
              float_bits(decoded.position.y) == 0xc0000000U &&
              float_bits(decoded.position.z) == 0x3f000000U &&
              float_bits(decoded.heading) == 0x80000000U,
          "dummy spawn round trip mismatch");

    const gunfu::DummySpawnPacket unchanged = decoded;
    std::vector<std::string> malformed{
        "", encoded.substr(0, 57), encoded + "0", "X1" + encoded.substr(2),
        "D1" + encoded.substr(2, 8) + "A" + encoded.substr(11),
    };
    std::string zero_id = encoded;
    zero_id.replace(2, 8, "00000000");
    malformed.push_back(zero_id);
    std::string zero_model = encoded;
    zero_model.replace(10, 16, "0000000000000000");
    malformed.push_back(zero_model);
    std::string nan = encoded;
    nan.replace(26, 8, "7fc00000");
    malformed.push_back(nan);
    for (const std::string& text : malformed) {
        decoded = unchanged;
        check(!gunfu::decode_dummy_spawn_packet(text, decoded, &error) && !error.empty(),
              "malformed dummy spawn packet was accepted");
        check(decoded.id == unchanged.id && decoded.model == unchanged.model &&
                  float_bits(decoded.position.x) == float_bits(unchanged.position.x) &&
                  float_bits(decoded.heading) == float_bits(unchanged.heading),
              "failed dummy spawn decode modified its output");
    }
}

void run_all_codec_tests() {
    test_exact_round_trip();
    test_maximum_size();
    test_malformed_pose_packets();
    test_clear_packets();
    test_dummy_spawn_packets();
}

}  // namespace

void run_codec_tests() {
    run_all_codec_tests();
    std::cout << "codec tests passed (" << check_count << " checks)\n";
}
