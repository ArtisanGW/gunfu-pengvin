#include <gunfu/codec.hpp>

#include <bit>
#include <cmath>
#include <cstddef>
#include <limits>
#include <stdexcept>
#include <utility>

namespace gunfu {
namespace {

constexpr std::size_t kPoseHeaderSize = 46;
constexpr std::size_t kPoseRowSize = 36;
constexpr std::size_t kMaxPoseRows = 101;
constexpr std::size_t kMaxPacketSize = 4096;
constexpr std::size_t kClearPacketSize = 10;
constexpr std::size_t kDummySpawnPacketSize = 58;
constexpr char kHexDigits[] = "0123456789abcdef";

void append_hex(std::string& output, uint64_t value, unsigned digits) {
    for (unsigned index = digits; index > 0; --index) {
        const unsigned shift = (index - 1) * 4;
        output.push_back(kHexDigits[(value >> shift) & 0x0fU]);
    }
}

void append_float_hex(std::string& output, float value) {
    append_hex(output, std::bit_cast<uint32_t>(value), 8);
}

bool read_hex(std::string_view text, std::size_t offset, unsigned digits,
              uint64_t& value) {
    if (offset > text.size() || digits > text.size() - offset) {
        return false;
    }
    value = 0;
    for (unsigned index = 0; index < digits; ++index) {
        const char character = text[offset + index];
        unsigned nibble = 0;
        if (character >= '0' && character <= '9') {
            nibble = static_cast<unsigned>(character - '0');
        } else if (character >= 'a' && character <= 'f') {
            nibble = static_cast<unsigned>(character - 'a') + 10U;
        } else {
            return false;
        }
        value = (value << 4) | nibble;
    }
    return true;
}

bool finite_quaternion(const Quat& value) {
    return std::isfinite(value.x) && std::isfinite(value.y) &&
           std::isfinite(value.z) && std::isfinite(value.w);
}

bool finite_vec3(const Vec3& value) {
    return std::isfinite(value.x) && std::isfinite(value.y) &&
           std::isfinite(value.z);
}

bool decode_failure(std::string* error, const char* message) {
    if (error != nullptr) {
        *error = message;
    }
    return false;
}

}  // namespace

std::string encode_pose_packet(const PosePacket& packet) {
    if (packet.handle_lo == 0 && packet.handle_hi == 0) {
        throw std::invalid_argument("pose packet handle must be nonzero");
    }
    if (packet.rows.size() > kMaxPoseRows) {
        throw std::invalid_argument("pose packet exceeds 101 rows");
    }
    for (const PoseRow& row : packet.rows) {
        if (!finite_quaternion(row.rotation)) {
            throw std::invalid_argument("pose packet quaternion is non-finite");
        }
    }

    const std::size_t size =
        kPoseHeaderSize + packet.rows.size() * kPoseRowSize;
    if (size > kMaxPacketSize) {
        throw std::invalid_argument("pose packet exceeds 4096 bytes");
    }

    std::string output;
    output.reserve(size);
    output.append("G1");
    append_hex(output, packet.generation, 8);
    append_hex(output, packet.handle_lo, 16);
    append_hex(output, packet.handle_hi, 16);
    append_hex(output, static_cast<uint64_t>(packet.rows.size()), 4);
    for (const PoseRow& row : packet.rows) {
        append_hex(output, row.bone, 4);
        append_float_hex(output, row.rotation.x);
        append_float_hex(output, row.rotation.y);
        append_float_hex(output, row.rotation.z);
        append_float_hex(output, row.rotation.w);
    }
    return output;
}

bool decode_pose_packet(std::string_view text, PosePacket& out,
                        std::string* error) {
    if (error != nullptr) {
        error->clear();
    }
    if (text.size() < kPoseHeaderSize) {
        return decode_failure(error, "pose packet is shorter than its header");
    }
    if (text.size() > kMaxPacketSize) {
        return decode_failure(error, "pose packet exceeds 4096 bytes");
    }
    if (text[0] != 'G' || text[1] != '1') {
        return decode_failure(error, "bad pose packet magic");
    }

    uint64_t generation = 0;
    uint64_t handle_lo = 0;
    uint64_t handle_hi = 0;
    uint64_t row_count = 0;
    if (!read_hex(text, 2, 8, generation) ||
        !read_hex(text, 10, 16, handle_lo) ||
        !read_hex(text, 26, 16, handle_hi) ||
        !read_hex(text, 42, 4, row_count)) {
        return decode_failure(error, "malformed lowercase hex in pose header");
    }
    if (handle_lo == 0 && handle_hi == 0) {
        return decode_failure(error, "pose packet handle must be nonzero");
    }
    if (row_count > kMaxPoseRows) {
        return decode_failure(error, "pose packet exceeds 101 rows");
    }

    const std::size_t expected_size =
        kPoseHeaderSize + static_cast<std::size_t>(row_count) * kPoseRowSize;
    if (text.size() != expected_size) {
        return decode_failure(error, "pose packet length does not match its row count");
    }

    PosePacket decoded;
    decoded.generation = static_cast<uint32_t>(generation);
    decoded.handle_lo = handle_lo;
    decoded.handle_hi = handle_hi;
    decoded.rows.reserve(static_cast<std::size_t>(row_count));

    for (std::size_t index = 0; index < static_cast<std::size_t>(row_count); ++index) {
        const std::size_t offset = kPoseHeaderSize + index * kPoseRowSize;
        uint64_t bone = 0;
        uint64_t x = 0;
        uint64_t y = 0;
        uint64_t z = 0;
        uint64_t w = 0;
        if (!read_hex(text, offset, 4, bone) ||
            !read_hex(text, offset + 4, 8, x) ||
            !read_hex(text, offset + 12, 8, y) ||
            !read_hex(text, offset + 20, 8, z) ||
            !read_hex(text, offset + 28, 8, w)) {
            return decode_failure(error, "malformed lowercase hex in pose row");
        }

        const Quat rotation{std::bit_cast<float>(static_cast<uint32_t>(x)),
                            std::bit_cast<float>(static_cast<uint32_t>(y)),
                            std::bit_cast<float>(static_cast<uint32_t>(z)),
                            std::bit_cast<float>(static_cast<uint32_t>(w))};
        if (!finite_quaternion(rotation)) {
            return decode_failure(error, "pose packet quaternion is non-finite");
        }
        decoded.rows.push_back(
            PoseRow{static_cast<uint16_t>(bone), rotation});
    }

    out = std::move(decoded);
    return true;
}

std::string encode_clear_packet(uint32_t generation) {
    std::string output;
    output.reserve(kClearPacketSize);
    output.append("C1");
    append_hex(output, generation, 8);
    return output;
}

bool decode_clear_packet(std::string_view text, uint32_t& generation) {
    if (text.size() != kClearPacketSize || text[0] != 'C' || text[1] != '1') {
        return false;
    }
    uint64_t decoded = 0;
    if (!read_hex(text, 2, 8, decoded)) {
        return false;
    }
    generation = static_cast<uint32_t>(decoded);
    return true;
}

std::string encode_dummy_spawn_packet(const DummySpawnPacket& packet) {
    if (packet.id == 0 || packet.model == 0 || !finite_vec3(packet.position) ||
        !std::isfinite(packet.heading)) {
        throw std::invalid_argument("invalid dummy spawn packet field");
    }
    std::string output;
    output.reserve(kDummySpawnPacketSize);
    output.append("D1");
    append_hex(output, packet.id, 8);
    append_hex(output, packet.model, 16);
    append_float_hex(output, packet.position.x);
    append_float_hex(output, packet.position.y);
    append_float_hex(output, packet.position.z);
    append_float_hex(output, packet.heading);
    return output;
}

bool decode_dummy_spawn_packet(std::string_view text, DummySpawnPacket& out,
                               std::string* error) {
    if (error != nullptr) {
        error->clear();
    }
    if (text.size() != kDummySpawnPacketSize || text[0] != 'D' || text[1] != '1') {
        return decode_failure(error, "dummy spawn packet must be exactly 58 bytes with D1 magic");
    }
    uint64_t id = 0;
    uint64_t model = 0;
    uint64_t x = 0;
    uint64_t y = 0;
    uint64_t z = 0;
    uint64_t heading = 0;
    if (!read_hex(text, 2, 8, id) || !read_hex(text, 10, 16, model) ||
        !read_hex(text, 26, 8, x) || !read_hex(text, 34, 8, y) ||
        !read_hex(text, 42, 8, z) || !read_hex(text, 50, 8, heading)) {
        return decode_failure(error, "malformed lowercase hex in dummy spawn packet");
    }
    DummySpawnPacket decoded;
    decoded.id = static_cast<uint32_t>(id);
    decoded.model = model;
    decoded.position = Vec3{std::bit_cast<float>(static_cast<uint32_t>(x)),
                            std::bit_cast<float>(static_cast<uint32_t>(y)),
                            std::bit_cast<float>(static_cast<uint32_t>(z))};
    decoded.heading = std::bit_cast<float>(static_cast<uint32_t>(heading));
    if (decoded.id == 0 || decoded.model == 0 || !finite_vec3(decoded.position) ||
        !std::isfinite(decoded.heading)) {
        return decode_failure(error, "invalid dummy spawn packet field");
    }
    out = std::move(decoded);
    return true;
}

}  // namespace gunfu
