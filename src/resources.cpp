#include <gunfu/resources.hpp>

#include <bit>
#include <cmath>
#include <limits>
#include <stdexcept>
#include <string>
#include <utility>

namespace gunfu {
namespace {

constexpr std::size_t kPositionSize = 12;
constexpr std::size_t kRotationSize = 8;
constexpr std::size_t kControlSize = 32;
constexpr std::size_t kScalarPairSize = 8;

[[noreturn]] void fail_at(const std::string& message, std::size_t offset) {
    throw std::invalid_argument(message + " at resource offset " +
                                std::to_string(offset));
}

std::size_t checked_product(std::size_t a, std::size_t b,
                            const char* what) {
    if (a != 0 && b > std::numeric_limits<std::size_t>::max() / a) {
        throw std::invalid_argument(std::string(what) + " overflows size_t");
    }
    return a * b;
}

uint16_t read_u16_at(const Bytes& data, std::size_t offset) {
    return static_cast<uint16_t>(data[offset]) |
           static_cast<uint16_t>(static_cast<uint16_t>(data[offset + 1]) << 8);
}

uint32_t read_u32_at(const Bytes& data, std::size_t offset) {
    return static_cast<uint32_t>(data[offset]) |
           (static_cast<uint32_t>(data[offset + 1]) << 8) |
           (static_cast<uint32_t>(data[offset + 2]) << 16) |
           (static_cast<uint32_t>(data[offset + 3]) << 24);
}

float read_f32_at(const Bytes& data, std::size_t offset) {
    return std::bit_cast<float>(read_u32_at(data, offset));
}

int16_t read_i16_at(const Bytes& data, std::size_t offset) {
    return std::bit_cast<int16_t>(read_u16_at(data, offset));
}

bool magic_is(const Bytes& data, std::size_t offset, const char* magic) {
    return data[offset] == static_cast<uint8_t>(magic[0]) &&
           data[offset + 1] == static_cast<uint8_t>(magic[1]) &&
           data[offset + 2] == static_cast<uint8_t>(magic[2]) &&
           data[offset + 3] == static_cast<uint8_t>(magic[3]);
}

std::string fixed_string(const Bytes& data, std::size_t offset,
                         std::size_t width) {
    std::string result;
    result.reserve(width);
    for (std::size_t index = 0; index < width; ++index) {
        const uint8_t value = data[offset + index];
        if (value == 0) {
            break;
        }
        result.push_back(static_cast<char>(value));
    }
    return result;
}

class Cursor {
public:
    explicit Cursor(std::shared_ptr<const Bytes> data) : data_(std::move(data)) {
        if (!data_) {
            throw std::invalid_argument("null resource data");
        }
    }

    std::size_t offset() const {
        return offset_;
    }

    const std::shared_ptr<const Bytes>& data() const {
        return data_;
    }

    std::size_t take(std::size_t size, const std::string& what) {
        const std::size_t remaining = data_->size() - offset_;
        if (size > remaining) {
            fail_at("truncated " + what, offset_);
        }
        const std::size_t start = offset_;
        offset_ += size;
        return start;
    }

    std::size_t array(std::size_t count, std::size_t stride,
                      const std::string& what) {
        if (stride == 0 ||
            (count != 0 && stride > std::numeric_limits<std::size_t>::max() / count)) {
            fail_at("invalid array geometry for " + what, offset_);
        }
        return take(count * stride, what);
    }

    uint32_t u32(const std::string& what) {
        const std::size_t start = take(4, what);
        return read_u32_at(*data_, start);
    }

    int32_t i32(const std::string& what) {
        return std::bit_cast<int32_t>(u32(what));
    }

    float f32(const std::string& what) {
        return std::bit_cast<float>(u32(what));
    }

    void finish(const std::string& what) const {
        if (offset_ != data_->size()) {
            fail_at("trailing bytes after " + what, offset_);
        }
    }

private:
    std::shared_ptr<const Bytes> data_;
    std::size_t offset_ = 0;
};

uint32_t checked_range(uint32_t value, uint32_t minimum, uint32_t maximum,
                       const std::string& what, std::size_t offset) {
    if (value < minimum || value > maximum) {
        fail_at(what + " is outside " + std::to_string(minimum) + ".." +
                    std::to_string(maximum),
                offset);
    }
    return value;
}

std::vector<uint32_t> read_u32_array(Cursor& cursor, std::size_t count,
                                     const std::string& what) {
    const std::size_t start = cursor.array(count, 4, what);
    std::vector<uint32_t> result;
    result.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        result.push_back(read_u32_at(*cursor.data(), start + index * 4));
    }
    return result;
}

std::vector<float> read_float_array(Cursor& cursor, std::size_t count,
                                    const std::string& what) {
    const std::size_t start = cursor.array(count, 4, what);
    std::vector<float> result;
    result.reserve(count);
    for (std::size_t index = 0; index < count; ++index) {
        result.push_back(read_f32_at(*cursor.data(), start + index * 4));
    }
    return result;
}

Shot read_shot(Cursor& cursor, const std::string& what) {
    Shot shot{};
    shot.time = cursor.f32(what + " time");
    shot.bone_hash = cursor.u32(what + " bone hash");
    shot.type = cursor.i32(what + " type");
    return shot;
}

PoseTrack read_pose(Cursor& cursor, uint32_t frames, uint32_t bones,
                    const std::string& what) {
    const std::size_t start = cursor.offset();
    cursor.array(frames, kPositionSize, what + " positions");
    const std::size_t rotation_values =
        checked_product(frames, bones, "pose rotation count");
    cursor.array(rotation_values, kRotationSize, what + " rotations");

    PoseTrack track;
    track.bytes = cursor.data();
    track.offset = start;
    track.frames = frames;
    track.bones = bones;
    return track;
}

ControlTrack read_controls(Cursor& cursor, uint32_t frames,
                           const std::string& what) {
    const std::size_t start = cursor.offset();
    cursor.array(frames, kControlSize, what);
    ControlTrack track;
    track.bytes = cursor.data();
    track.offset = start;
    track.frames = frames;
    return track;
}

ScalarTrack read_scalars(Cursor& cursor, uint32_t frames,
                         const std::string& what) {
    const std::size_t start = cursor.offset();
    cursor.array(frames, kScalarPairSize, what);
    ScalarTrack track;
    track.bytes = cursor.data();
    track.offset = start;
    track.frames = frames;
    return track;
}

Hold read_hold(Cursor& cursor, uint32_t hold_index, uint32_t bones) {
    const std::string prefix = "hold " + std::to_string(hold_index);
    const std::size_t name_offset = cursor.take(16, prefix + " name");

    Hold hold;
    hold.name = fixed_string(*cursor.data(), name_offset, 16);

    std::size_t field_offset = cursor.offset();
    hold.frame_count = checked_range(cursor.u32(prefix + " frame count"), 2, 1000,
                                     prefix + " frame count", field_offset);
    hold.duration = cursor.f32(prefix + " duration");
    field_offset = cursor.offset();
    hold.shot_count = checked_range(cursor.u32(prefix + " shot count"), 0, 2,
                                    prefix + " shot count", field_offset);
    for (std::size_t index = 0; index < hold.shot_slots.size(); ++index) {
        hold.shot_slots[index] =
            read_shot(cursor, prefix + " shot slot " + std::to_string(index));
    }

    hold.player = read_pose(cursor, hold.frame_count, bones, prefix + " player");
    hold.target = read_pose(cursor, hold.frame_count, bones, prefix + " target");
    hold.control = read_controls(cursor, hold.frame_count, prefix + " controls");
    hold.scalars = read_scalars(cursor, hold.frame_count, prefix + " scalar pairs");
    return hold;
}

ThrowGrid read_grid(Cursor& cursor, uint32_t grid_index, uint32_t bones,
                    uint32_t transition_frames) {
    const std::string prefix = "grid " + std::to_string(grid_index);

    ThrowGrid grid;
    std::size_t field_offset = cursor.offset();
    grid.count_a = checked_range(cursor.u32(prefix + " count A"), 2, 100,
                                 prefix + " count A", field_offset);
    field_offset = cursor.offset();
    grid.count_b = checked_range(cursor.u32(prefix + " count B"), 2, 100,
                                 prefix + " count B", field_offset);
    grid.axis_a = read_float_array(cursor, grid.count_a, prefix + " axis A");
    grid.axis_b = read_float_array(cursor, grid.count_b, prefix + " axis B");
    grid.player = read_pose(cursor, transition_frames, bones, prefix + " player");
    grid.target = read_pose(cursor, transition_frames, bones, prefix + " target");

    const std::size_t grid_frames =
        checked_product(grid.count_a, grid.count_b, "grid frame count");
    if (grid_frames > std::numeric_limits<uint32_t>::max()) {
        fail_at(prefix + " frame count overflows uint32", cursor.offset());
    }
    grid.grid = read_pose(cursor, static_cast<uint32_t>(grid_frames), bones,
                          prefix + " pose grid");
    cursor.take(kControlSize, prefix + " control");
    return grid;
}

struct PoseLayout {
    std::size_t rotations_offset;
};

PoseLayout validate_pose_track(const PoseTrack& track) {
    if (!track.bytes) {
        throw std::invalid_argument("null pose-track bytes");
    }
    const std::size_t size = track.bytes->size();
    if (track.offset > size) {
        throw std::invalid_argument("pose-track offset is outside its bytes");
    }

    const std::size_t position_bytes =
        checked_product(track.frames, kPositionSize, "pose position bytes");
    const std::size_t rotation_values =
        checked_product(track.frames, track.bones, "pose rotation count");
    const std::size_t rotation_bytes =
        checked_product(rotation_values, kRotationSize, "pose rotation bytes");

    if (position_bytes > size - track.offset) {
        throw std::invalid_argument("truncated pose-track positions");
    }
    const std::size_t rotations_offset = track.offset + position_bytes;
    if (rotation_bytes > size - rotations_offset) {
        throw std::invalid_argument("truncated pose-track rotations");
    }
    return PoseLayout{rotations_offset};
}

std::size_t validate_scalar_track(const ScalarTrack& track) {
    if (!track.bytes) {
        throw std::invalid_argument("null scalar-track bytes");
    }
    const std::size_t size = track.bytes->size();
    if (track.offset > size) {
        throw std::invalid_argument("scalar-track offset is outside its bytes");
    }
    const std::size_t bytes =
        checked_product(track.frames, kScalarPairSize, "scalar-track bytes");
    if (bytes > size - track.offset) {
        throw std::invalid_argument("truncated scalar track");
    }
    return bytes;
}

double quaternion_norm(const Quat& value) {
    if (!std::isfinite(value.x) || !std::isfinite(value.y) ||
        !std::isfinite(value.z) || !std::isfinite(value.w)) {
        throw std::invalid_argument("non-finite quaternion component");
    }
    const double x = value.x;
    const double y = value.y;
    const double z = value.z;
    const double w = value.w;
    const double norm = std::sqrt(x * x + y * y + z * z + w * w);
    if (!std::isfinite(norm) || norm == 0.0) {
        throw std::invalid_argument("cannot normalize a zero or non-finite quaternion");
    }
    return norm;
}

Quat normalize_quaternion(const Quat& value) {
    const double norm = quaternion_norm(value);
    return Quat{static_cast<float>(static_cast<double>(value.x) / norm),
                static_cast<float>(static_cast<double>(value.y) / norm),
                static_cast<float>(static_cast<double>(value.z) / norm),
                static_cast<float>(static_cast<double>(value.w) / norm)};
}

void validate_weight(float weight) {
    if (!std::isfinite(weight) || weight < 0.0F || weight > 1.0F) {
        throw std::invalid_argument("blend weight must be finite and in 0..1");
    }
}

Quat normalized_nlerp(const Quat& a, const Quat& b, float weight) {
    validate_weight(weight);
    (void)quaternion_norm(a);
    (void)quaternion_norm(b);

    Quat corrected = b;
    const double dot = static_cast<double>(a.x) * static_cast<double>(b.x) +
                       static_cast<double>(a.y) * static_cast<double>(b.y) +
                       static_cast<double>(a.z) * static_cast<double>(b.z) +
                       static_cast<double>(a.w) * static_cast<double>(b.w);
    if (dot < 0.0) {
        corrected.x = -corrected.x;
        corrected.y = -corrected.y;
        corrected.z = -corrected.z;
        corrected.w = -corrected.w;
    }

    const double t = weight;
    const double one_minus_t = 1.0 - t;
    const Quat mixed{
        static_cast<float>(one_minus_t * static_cast<double>(a.x) +
                           t * static_cast<double>(corrected.x)),
        static_cast<float>(one_minus_t * static_cast<double>(a.y) +
                           t * static_cast<double>(corrected.y)),
        static_cast<float>(one_minus_t * static_cast<double>(a.z) +
                           t * static_cast<double>(corrected.z)),
        static_cast<float>(one_minus_t * static_cast<double>(a.w) +
                           t * static_cast<double>(corrected.w)),
    };
    return normalize_quaternion(mixed);
}

bool finite_vec(const Vec3& value) {
    return std::isfinite(value.x) && std::isfinite(value.y) &&
           std::isfinite(value.z);
}

Vec3 interpolate_root(const Vec3& a, const Vec3& b, float weight) {
    if (!finite_vec(a) || !finite_vec(b)) {
        throw std::invalid_argument("non-finite root position");
    }
    const double t = weight;
    const double one_minus_t = 1.0 - t;
    const Vec3 result{
        static_cast<float>(one_minus_t * static_cast<double>(a.x) +
                           t * static_cast<double>(b.x)),
        static_cast<float>(one_minus_t * static_cast<double>(a.y) +
                           t * static_cast<double>(b.y)),
        static_cast<float>(one_minus_t * static_cast<double>(a.z) +
                           t * static_cast<double>(b.z)),
    };
    if (!finite_vec(result)) {
        throw std::invalid_argument("non-finite interpolated root position");
    }
    return result;
}

}  // namespace

Vec3 PoseTrack::position(uint32_t frame) const {
    (void)validate_pose_track(*this);
    if (frame >= frames) {
        throw std::out_of_range("pose-track frame index is out of range");
    }
    const std::size_t offset = this->offset + static_cast<std::size_t>(frame) * kPositionSize;
    return Vec3{read_f32_at(*bytes, offset), read_f32_at(*bytes, offset + 4),
                read_f32_at(*bytes, offset + 8)};
}

Quat PoseTrack::rotation(uint32_t frame, uint32_t bone) const {
    const PoseLayout layout = validate_pose_track(*this);
    if (frame >= frames) {
        throw std::out_of_range("pose-track frame index is out of range");
    }
    if (bone >= bones) {
        throw std::out_of_range("pose-track bone index is out of range");
    }
    const std::size_t rotation_index =
        static_cast<std::size_t>(frame) * static_cast<std::size_t>(bones) + bone;
    const std::size_t offset = layout.rotations_offset + rotation_index * kRotationSize;
    return Quat{static_cast<float>(read_i16_at(*bytes, offset)),
                static_cast<float>(read_i16_at(*bytes, offset + 2)),
                static_cast<float>(read_i16_at(*bytes, offset + 4)),
                static_cast<float>(read_i16_at(*bytes, offset + 6))};
}

Quat PoseTrack::unit_rotation(uint32_t frame, uint32_t bone) const {
    return normalize_quaternion(rotation(frame, bone));
}

std::pair<float, float> ScalarTrack::get(uint32_t frame) const {
    (void)validate_scalar_track(*this);
    if (frame >= frames) {
        throw std::out_of_range("scalar-track frame index is out of range");
    }
    const std::size_t offset = this->offset + static_cast<std::size_t>(frame) * kScalarPairSize;
    return {read_f32_at(*bytes, offset), read_f32_at(*bytes, offset + 4)};
}

uint32_t ThrowGrid::grid_index(uint32_t a, uint32_t b) const {
    if (a >= count_a) {
        throw std::out_of_range("grid A index is out of range");
    }
    if (b >= count_b) {
        throw std::out_of_range("grid B index is out of range");
    }
    const uint64_t index = static_cast<uint64_t>(b) * count_a + a;
    if (index > std::numeric_limits<uint32_t>::max()) {
        throw std::out_of_range("grid index overflows uint32");
    }
    return static_cast<uint32_t>(index);
}

Gfu5 parse_gfu5(std::shared_ptr<const Bytes> data) {
    Cursor cursor(std::move(data));
    const std::size_t magic_offset = cursor.take(4, "GFU5 magic");
    if (!magic_is(*cursor.data(), magic_offset, "GFU5")) {
        fail_at("bad GFU5 magic", magic_offset);
    }

    std::size_t field_offset = cursor.offset();
    const uint32_t bones = checked_range(cursor.u32("GFU5 bone count"), 1, 128,
                                         "GFU5 bone count", field_offset);
    field_offset = cursor.offset();
    const uint32_t clip_count = checked_range(cursor.u32("GFU5 clip count"), 1, 32,
                                              "GFU5 clip count", field_offset);
    field_offset = cursor.offset();
    const uint32_t phase_frames =
        checked_range(cursor.u32("GFU5 phase frame count"), 2, 300,
                      "GFU5 phase frame count", field_offset);

    Gfu5 result;
    result.bytes = cursor.data();
    result.phase_frame_count = phase_frames;
    result.bone_ids = read_u32_array(cursor, bones, "GFU5 bone IDs");
    result.clips.reserve(clip_count);

    for (uint32_t clip_index = 0; clip_index < clip_count; ++clip_index) {
        const std::string prefix = "clip " + std::to_string(clip_index);
        const std::size_t id_offset = cursor.take(16, prefix + " identifier");
        const std::size_t display_offset =
            cursor.take(24, prefix + " display name storage");

        Clip clip;
        clip.id = fixed_string(*cursor.data(), id_offset, 16);
        clip.display_name = fixed_string(*cursor.data(), display_offset, 24);
        field_offset = cursor.offset();
        clip.orientation = checked_range(cursor.u32(prefix + " orientation"), 0, 1,
                                         prefix + " orientation", field_offset);
        field_offset = cursor.offset();
        clip.frame_count = checked_range(cursor.u32(prefix + " frame count"), 2, 1000,
                                         prefix + " frame count", field_offset);
        clip.duration = cursor.f32(prefix + " duration");
        clip.placement = cursor.f32(prefix + " placement");
        field_offset = cursor.offset();
        clip.shot_count = checked_range(cursor.u32(prefix + " shot count"), 1, 6,
                                        prefix + " shot count", field_offset);
        for (std::size_t shot_index = 0; shot_index < clip.shot_slots.size();
             ++shot_index) {
            clip.shot_slots[shot_index] =
                read_shot(cursor, prefix + " shot slot " + std::to_string(shot_index));
        }

        clip.player_base =
            read_pose(cursor, clip.frame_count, bones, prefix + " player base");
        clip.target_base =
            read_pose(cursor, clip.frame_count, bones, prefix + " target base");
        clip.base_control =
            read_controls(cursor, clip.frame_count, prefix + " base controls");

        clip.player_shots.reserve(clip.shot_count);
        clip.target_shots.reserve(clip.shot_count);
        clip.shot_controls.reserve(clip.shot_count);
        for (uint32_t shot_index = 0; shot_index < clip.shot_count; ++shot_index) {
            const std::string shot_prefix =
                prefix + " shot " + std::to_string(shot_index);
            clip.player_shots.push_back(
                read_pose(cursor, phase_frames, bones, shot_prefix + " player"));
            clip.target_shots.push_back(
                read_pose(cursor, phase_frames, bones, shot_prefix + " target"));
            clip.shot_controls.push_back(
                read_controls(cursor, phase_frames, shot_prefix + " controls"));
        }
        result.clips.push_back(std::move(clip));
    }

    cursor.finish("GFU5 clips");
    return result;
}

Gfh1 parse_gfh1(std::shared_ptr<const Bytes> data,
                const std::vector<uint32_t>& expected_bones) {
    Cursor cursor(std::move(data));
    const std::size_t magic_offset = cursor.take(4, "GFH1 magic");
    if (!magic_is(*cursor.data(), magic_offset, "GFH1")) {
        fail_at("bad GFH1 magic", magic_offset);
    }

    std::size_t field_offset = cursor.offset();
    const uint32_t bones = checked_range(cursor.u32("GFH1 bone count"), 1, 128,
                                         "GFH1 bone count", field_offset);
    field_offset = cursor.offset();
    const uint32_t hold_count = cursor.u32("GFH1 hold count");
    if (hold_count != 5) {
        fail_at("GFH1 hold count is not 5", field_offset);
    }
    field_offset = cursor.offset();
    const uint32_t transition_frames =
        checked_range(cursor.u32("GFH1 transition frame count"), 2, 1000,
                      "GFH1 transition frame count", field_offset);

    Gfh1 result;
    result.bytes = cursor.data();
    result.transition_frame_count = transition_frames;
    result.placement = cursor.f32("GFH1 placement");
    result.bone_ids = read_u32_array(cursor, bones, "GFH1 bone IDs");
    if (result.bone_ids != expected_bones) {
        fail_at("GFH1 bone IDs do not match the GFU5 bone table", 20);
    }

    for (uint32_t index = 0; index < result.holds.size(); ++index) {
        result.holds[index] = read_hold(cursor, index, bones);
    }
    for (uint32_t index = 0; index < result.grids.size(); ++index) {
        result.grids[index] = read_grid(cursor, index, bones, transition_frames);
    }

    cursor.finish("GFH1 grids");
    return result;
}

PoseSample sample_track(const PoseTrack& track, float time_seconds) {
    if (!std::isfinite(time_seconds)) {
        throw std::invalid_argument("sample time must be finite");
    }
    (void)validate_pose_track(track);
    if (track.frames == 0) {
        throw std::invalid_argument("cannot sample an empty pose track");
    }

    const double last_frame = static_cast<double>(track.frames - 1);
    double frame_position = 0.0;
    if (time_seconds > 0.0F) {
        const double time = time_seconds;
        if (time >= last_frame / 30.0) {
            frame_position = last_frame;
        } else {
            frame_position = time * 30.0;
        }
    }

    const double lower_exact = std::floor(frame_position);
    const uint32_t lower = static_cast<uint32_t>(lower_exact);
    const uint32_t upper =
        lower + 1 < track.frames ? lower + 1 : lower;
    const float weight = static_cast<float>(frame_position - lower_exact);

    const Vec3 first_root = track.position(lower);
    const Vec3 second_root = track.position(upper);
    PoseSample result;
    result.root = interpolate_root(first_root, second_root, weight);
    result.rotations.reserve(track.bones);
    for (uint32_t bone = 0; bone < track.bones; ++bone) {
        result.rotations.push_back(normalized_nlerp(
            track.rotation(lower, bone), track.rotation(upper, bone), weight));
    }
    return result;
}

PoseSample sample_track_frame(const PoseTrack& track, uint32_t frame) {
    (void)validate_pose_track(track);
    if (frame >= track.frames) {
        throw std::out_of_range("pose-track frame index is out of range");
    }
    PoseSample result;
    result.root = track.position(frame);
    result.rotations.reserve(track.bones);
    for (uint32_t bone = 0; bone < track.bones; ++bone) {
        result.rotations.push_back(track.unit_rotation(frame, bone));
    }
    return result;
}

PoseSample sample_track_loop(const PoseTrack& track, float time_seconds) {
    if (!std::isfinite(time_seconds)) {
        throw std::invalid_argument("sample time must be finite");
    }
    (void)validate_pose_track(track);
    if (track.frames == 0) {
        throw std::invalid_argument("cannot sample an empty pose track");
    }

    double frame_position = std::fmod(static_cast<double>(time_seconds) * 30.0,
                                      static_cast<double>(track.frames));
    if (frame_position < 0.0) {
        frame_position += track.frames;
    }
    const double lower_exact = std::floor(frame_position);
    const uint32_t lower = static_cast<uint32_t>(lower_exact);
    const uint32_t upper = (lower + 1U) % track.frames;
    const float weight = static_cast<float>(frame_position - lower_exact);

    PoseSample result;
    result.root = interpolate_root(track.position(lower), track.position(upper), weight);
    result.rotations.reserve(track.bones);
    for (uint32_t bone = 0; bone < track.bones; ++bone) {
        result.rotations.push_back(normalized_nlerp(
            track.rotation(lower, bone), track.rotation(upper, bone), weight));
    }
    return result;
}

PoseSample blend_samples(const PoseSample& a, const PoseSample& b, float weight) {
    if (a.rotations.size() != b.rotations.size()) {
        throw std::invalid_argument("cannot blend samples with different bone counts");
    }
    validate_weight(weight);

    PoseSample result;
    result.root = interpolate_root(a.root, b.root, weight);
    result.rotations.reserve(a.rotations.size());
    for (std::size_t index = 0; index < a.rotations.size(); ++index) {
        result.rotations.push_back(
            normalized_nlerp(a.rotations[index], b.rotations[index], weight));
    }
    return result;
}

}  // namespace gunfu
