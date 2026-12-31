//! Parsers and sampling helpers for the packed Gun Fu resource formats.
//!
//! The on-disk representation is little-endian and packed.  A pose track is
//! stored as all root positions followed by all frame-major/bone-minor signed
//! 16-bit quaternion components.  The [`PoseTrack::rotation`] accessor deliberately
//! returns those integers converted to `f32`, without rescaling; use
//! [`PoseTrack::unit_rotation`] when a normalized quaternion is required.
//!
//! Resource buffers are reference counted with `Arc<[u8]>`.  Consequently all
//! tracks in a parsed resource share the same allocation as their parent.

use std::fmt;
use std::sync::Arc;

const POSITION_SIZE: usize = 12;
const ROTATION_SIZE: usize = 8;
const CONTROL_SIZE: usize = 32;
const SCALAR_PAIR_SIZE: usize = 8;

/// A three-component single-precision vector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// A quaternion in x, y, z, w component order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

/// A shot descriptor stored in a clip or hold header.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shot {
    pub time: f32,
    pub bone_hash: u32,
    /// C++ `Shot::type`; the trailing underscore avoids Rust's `type` keyword.
    pub type_: i32,
}

/// A sampled root position and one normalized rotation per bone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoseSample {
    pub root: Vec3,
    pub rotations: Vec<Quat>,
}

/// The shared byte storage used by resources and tracks.
pub type Bytes = Arc<[u8]>;

/// A view of a packed pose track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoseTrack {
    pub bytes: Arc<[u8]>,
    pub offset: usize,
    pub frames: u32,
    pub bones: u32,
}

/// A view of packed 32-byte rig-control records.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ControlTrack {
    pub bytes: Arc<[u8]>,
    pub offset: usize,
    pub frames: u32,
}

/// A view of packed pairs of single-precision scalar values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScalarTrack {
    pub bytes: Arc<[u8]>,
    pub offset: usize,
    pub frames: u32,
}

/// One GFU5 clip and all of its tracks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub id: String,
    pub display_name: String,
    pub orientation: u32,
    pub frame_count: u32,
    pub shot_count: u32,
    pub duration: f32,
    pub placement: f32,
    pub shot_slots: [Shot; 6],
    pub player_base: PoseTrack,
    pub target_base: PoseTrack,
    pub base_control: ControlTrack,
    pub player_shots: Vec<PoseTrack>,
    pub target_shots: Vec<PoseTrack>,
    pub shot_controls: Vec<ControlTrack>,
}

/// A parsed GFU5 resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gfu5 {
    pub bytes: Arc<[u8]>,
    pub bone_ids: Vec<u32>,
    pub phase_frame_count: u32,
    pub clips: Vec<Clip>,
}

/// One of the five GFH1 hold records.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hold {
    pub name: String,
    pub frame_count: u32,
    pub shot_count: u32,
    pub duration: f32,
    pub shot_slots: [Shot; 2],
    pub player: PoseTrack,
    pub target: PoseTrack,
    pub control: ControlTrack,
    pub scalars: ScalarTrack,
}

/// One of the two GFH1 throw-grid records.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThrowGrid {
    pub count_a: u32,
    pub count_b: u32,
    pub axis_a: Vec<f32>,
    pub axis_b: Vec<f32>,
    pub player: PoseTrack,
    pub target: PoseTrack,
    pub grid: PoseTrack,
}

/// A parsed GFH1 resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gfh1 {
    pub bytes: Arc<[u8]>,
    pub bone_ids: Vec<u32>,
    pub transition_frame_count: u32,
    pub placement: f32,
    pub holds: [Hold; 5],
    pub grids: [ThrowGrid; 2],
}

/// The two error categories exposed by the C++ implementation.
///
/// `InvalidArgument` corresponds to `std::invalid_argument`, while
/// `OutOfRange` corresponds to `std::out_of_range`.  The contained string is
/// the same diagnostic where Rust's type system can represent the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceError {
    InvalidArgument(String),
    OutOfRange(String),
}

impl ResourceError {
    /// Returns the diagnostic without its Rust error-category wrapper.
    pub fn message(&self) -> &str {
        match self {
            Self::InvalidArgument(message) | Self::OutOfRange(message) => message,
        }
    }

    /// Returns true for an index/range failure rather than malformed data.
    pub fn is_out_of_range(&self) -> bool {
        matches!(self, Self::OutOfRange(_))
    }
}

impl fmt::Display for ResourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for ResourceError {}

/// Convenient result alias for resource operations.
pub type ResourceResult<T> = Result<T, ResourceError>;

fn invalid(message: impl Into<String>) -> ResourceError {
    ResourceError::InvalidArgument(message.into())
}

fn out_of_range(message: impl Into<String>) -> ResourceError {
    ResourceError::OutOfRange(message.into())
}

fn at(message: impl Into<String>, offset: usize) -> ResourceError {
    let message = message.into();
    invalid(format!("{} at resource offset {}", message, offset))
}

/// Conversion into shared resource storage.
///
/// The implementations for `Arc<[u8]>` and `&Arc<[u8]>` retain the original
/// allocation.  Byte vectors and slices are copied into an `Arc`, which makes
/// the parser convenient without weakening the sharing guarantee for callers
/// that already have shared bytes.
pub trait IntoResourceBytes {
    fn into_resource_bytes(self) -> Arc<[u8]>;
}

impl IntoResourceBytes for Arc<[u8]> {
    fn into_resource_bytes(self) -> Arc<[u8]> {
        self
    }
}

impl IntoResourceBytes for &Arc<[u8]> {
    fn into_resource_bytes(self) -> Arc<[u8]> {
        Arc::clone(self)
    }
}

impl IntoResourceBytes for Vec<u8> {
    fn into_resource_bytes(self) -> Arc<[u8]> {
        Arc::from(self)
    }
}

impl IntoResourceBytes for &[u8] {
    fn into_resource_bytes(self) -> Arc<[u8]> {
        Arc::from(self)
    }
}

impl IntoResourceBytes for &Vec<u8> {
    fn into_resource_bytes(self) -> Arc<[u8]> {
        Arc::from(self.as_slice())
    }
}

impl<const N: usize> IntoResourceBytes for &[u8; N] {
    fn into_resource_bytes(self) -> Arc<[u8]> {
        Arc::from(self.as_slice())
    }
}

impl<const N: usize> IntoResourceBytes for [u8; N] {
    fn into_resource_bytes(self) -> Arc<[u8]> {
        Arc::from(self.to_vec())
    }
}

fn checked_product(a: usize, b: usize, what: &str) -> ResourceResult<usize> {
    a.checked_mul(b)
        .ok_or_else(|| invalid(format!("{} overflows size_t", what)))
}

fn read_u16_at(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}

fn read_i16_at(data: &[u8], offset: usize) -> i16 {
    read_u16_at(data, offset) as i16
}

fn read_u32_at(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn read_f32_at(data: &[u8], offset: usize) -> f32 {
    f32::from_bits(read_u32_at(data, offset))
}

fn magic_is(data: &[u8], offset: usize, magic: &[u8; 4]) -> bool {
    data[offset] == magic[0]
        && data[offset + 1] == magic[1]
        && data[offset + 2] == magic[2]
        && data[offset + 3] == magic[3]
}

/// Convert a fixed C-style byte field without rejecting non-UTF-8 input.
///
/// C++ `std::string` stores bytes, whereas Rust `String` stores UTF-8.  Mapping
/// each byte to the same-valued Unicode scalar (Latin-1 style) accepts every
/// input accepted by the C++ parser and is exact for the ASCII resource names.
/// No NUL termination or padding validation is added.
fn fixed_string(data: &[u8], offset: usize, width: usize) -> String {
    let mut end = offset;
    let limit = offset + width;
    while end < limit && data[end] != 0 {
        end += 1;
    }
    data[offset..end]
        .iter()
        .map(|&byte| char::from(byte))
        .collect()
}

struct Cursor {
    data: Arc<[u8]>,
    offset: usize,
}

impl Cursor {
    fn new(data: Arc<[u8]>) -> Self {
        Self { data, offset: 0 }
    }

    fn offset(&self) -> usize {
        self.offset
    }

    fn take(&mut self, size: usize, what: &str) -> ResourceResult<usize> {
        if self.offset > self.data.len() || size > self.data.len() - self.offset {
            return Err(at(format!("truncated {}", what), self.offset));
        }
        let start = self.offset;
        self.offset += size;
        Ok(start)
    }

    fn array(&mut self, count: usize, stride: usize, what: &str) -> ResourceResult<usize> {
        if stride == 0 || (count != 0 && stride > usize::MAX / count) {
            return Err(at(
                format!("invalid array geometry for {}", what),
                self.offset,
            ));
        }
        self.take(count * stride, what)
    }

    fn u32(&mut self, what: &str) -> ResourceResult<u32> {
        let start = self.take(4, what)?;
        Ok(read_u32_at(&self.data, start))
    }

    fn i32(&mut self, what: &str) -> ResourceResult<i32> {
        self.u32(what).map(|value| value as i32)
    }

    fn f32(&mut self, what: &str) -> ResourceResult<f32> {
        self.u32(what).map(f32::from_bits)
    }

    fn finish(&self, what: &str) -> ResourceResult<()> {
        if self.offset != self.data.len() {
            return Err(at(format!("trailing bytes after {}", what), self.offset));
        }
        Ok(())
    }
}

fn checked_range(
    value: u32,
    minimum: u32,
    maximum: u32,
    what: &str,
    offset: usize,
) -> ResourceResult<u32> {
    if value < minimum || value > maximum {
        return Err(at(
            format!("{} is outside {}..{}", what, minimum, maximum),
            offset,
        ));
    }
    Ok(value)
}

fn read_u32_array(cursor: &mut Cursor, count: usize, what: &str) -> ResourceResult<Vec<u32>> {
    let start = cursor.array(count, 4, what)?;
    let mut result = Vec::with_capacity(count);
    for index in 0..count {
        result.push(read_u32_at(&cursor.data, start + index * 4));
    }
    Ok(result)
}

fn read_float_array(cursor: &mut Cursor, count: usize, what: &str) -> ResourceResult<Vec<f32>> {
    let start = cursor.array(count, 4, what)?;
    let mut result = Vec::with_capacity(count);
    for index in 0..count {
        result.push(read_f32_at(&cursor.data, start + index * 4));
    }
    Ok(result)
}

fn read_shot(cursor: &mut Cursor, what: &str) -> ResourceResult<Shot> {
    let time = cursor.f32(&format!("{} time", what))?;
    let bone_hash = cursor.u32(&format!("{} bone hash", what))?;
    let type_ = cursor.i32(&format!("{} type", what))?;
    Ok(Shot {
        time,
        bone_hash,
        type_,
    })
}

fn read_pose(
    cursor: &mut Cursor,
    frames: u32,
    bones: u32,
    what: &str,
) -> ResourceResult<PoseTrack> {
    let start = cursor.offset();
    cursor.array(
        frames as usize,
        POSITION_SIZE,
        &format!("{} positions", what),
    )?;
    let rotation_values = checked_product(frames as usize, bones as usize, "pose rotation count")?;
    cursor.array(
        rotation_values,
        ROTATION_SIZE,
        &format!("{} rotations", what),
    )?;
    Ok(PoseTrack {
        bytes: Arc::clone(&cursor.data),
        offset: start,
        frames,
        bones,
    })
}

fn read_controls(cursor: &mut Cursor, frames: u32, what: &str) -> ResourceResult<ControlTrack> {
    let start = cursor.offset();
    cursor.array(frames as usize, CONTROL_SIZE, what)?;
    Ok(ControlTrack {
        bytes: Arc::clone(&cursor.data),
        offset: start,
        frames,
    })
}

fn read_scalars(cursor: &mut Cursor, frames: u32, what: &str) -> ResourceResult<ScalarTrack> {
    let start = cursor.offset();
    cursor.array(frames as usize, SCALAR_PAIR_SIZE, what)?;
    Ok(ScalarTrack {
        bytes: Arc::clone(&cursor.data),
        offset: start,
        frames,
    })
}

fn read_hold(cursor: &mut Cursor, hold_index: u32, bones: u32) -> ResourceResult<Hold> {
    let prefix = format!("hold {}", hold_index);
    let name_offset = cursor.take(16, &format!("{} name", prefix))?;
    let name = fixed_string(&cursor.data, name_offset, 16);

    let field_offset = cursor.offset();
    let frame_count = checked_range(
        cursor.u32(&format!("{} frame count", prefix))?,
        2,
        1000,
        &format!("{} frame count", prefix),
        field_offset,
    )?;
    let duration = cursor.f32(&format!("{} duration", prefix))?;
    let field_offset = cursor.offset();
    let shot_count = checked_range(
        cursor.u32(&format!("{} shot count", prefix))?,
        0,
        2,
        &format!("{} shot count", prefix),
        field_offset,
    )?;
    let mut shot_slots = [Shot::default(); 2];
    for (index, slot) in shot_slots.iter_mut().enumerate() {
        *slot = read_shot(cursor, &format!("{} shot slot {}", prefix, index))?;
    }

    let player = read_pose(cursor, frame_count, bones, &format!("{} player", prefix))?;
    let target = read_pose(cursor, frame_count, bones, &format!("{} target", prefix))?;
    let control = read_controls(cursor, frame_count, &format!("{} controls", prefix))?;
    let scalars = read_scalars(cursor, frame_count, &format!("{} scalar pairs", prefix))?;
    Ok(Hold {
        name,
        frame_count,
        shot_count,
        duration,
        shot_slots,
        player,
        target,
        control,
        scalars,
    })
}

fn read_grid(
    cursor: &mut Cursor,
    grid_index: u32,
    bones: u32,
    transition_frames: u32,
) -> ResourceResult<ThrowGrid> {
    let prefix = format!("grid {}", grid_index);
    let field_offset = cursor.offset();
    let count_a = checked_range(
        cursor.u32(&format!("{} count A", prefix))?,
        2,
        100,
        &format!("{} count A", prefix),
        field_offset,
    )?;
    let field_offset = cursor.offset();
    let count_b = checked_range(
        cursor.u32(&format!("{} count B", prefix))?,
        2,
        100,
        &format!("{} count B", prefix),
        field_offset,
    )?;
    let axis_a = read_float_array(cursor, count_a as usize, &format!("{} axis A", prefix))?;
    let axis_b = read_float_array(cursor, count_b as usize, &format!("{} axis B", prefix))?;
    let player = read_pose(
        cursor,
        transition_frames,
        bones,
        &format!("{} player", prefix),
    )?;
    let target = read_pose(
        cursor,
        transition_frames,
        bones,
        &format!("{} target", prefix),
    )?;

    let grid_frames = checked_product(count_a as usize, count_b as usize, "grid frame count")?;
    if grid_frames > u32::MAX as usize {
        return Err(at(
            format!("{} frame count overflows uint32", prefix),
            cursor.offset(),
        ));
    }
    let grid = read_pose(
        cursor,
        grid_frames as u32,
        bones,
        &format!("{} pose grid", prefix),
    )?;
    cursor.take(CONTROL_SIZE, &format!("{} control", prefix))?;
    Ok(ThrowGrid {
        count_a,
        count_b,
        axis_a,
        axis_b,
        player,
        target,
        grid,
    })
}

/// Parse a complete GFU5 resource, rejecting truncation and trailing bytes.
pub fn parse_gfu5<D: IntoResourceBytes>(data: D) -> ResourceResult<Gfu5> {
    let mut cursor = Cursor::new(data.into_resource_bytes());
    let magic_offset = cursor.take(4, "GFU5 magic")?;
    if !magic_is(&cursor.data, magic_offset, b"GFU5") {
        return Err(at("bad GFU5 magic", magic_offset));
    }

    let field_offset = cursor.offset();
    let bones = checked_range(
        cursor.u32("GFU5 bone count")?,
        1,
        128,
        "GFU5 bone count",
        field_offset,
    )?;
    let field_offset = cursor.offset();
    let clip_count = checked_range(
        cursor.u32("GFU5 clip count")?,
        1,
        32,
        "GFU5 clip count",
        field_offset,
    )?;
    let field_offset = cursor.offset();
    let phase_frames = checked_range(
        cursor.u32("GFU5 phase frame count")?,
        2,
        300,
        "GFU5 phase frame count",
        field_offset,
    )?;

    let bone_ids = read_u32_array(&mut cursor, bones as usize, "GFU5 bone IDs")?;
    let mut clips = Vec::with_capacity(clip_count as usize);
    for clip_index in 0..clip_count {
        let prefix = format!("clip {}", clip_index);
        let id_offset = cursor.take(16, &format!("{} identifier", prefix))?;
        let display_offset = cursor.take(24, &format!("{} display name storage", prefix))?;
        let id = fixed_string(&cursor.data, id_offset, 16);
        let display_name = fixed_string(&cursor.data, display_offset, 24);

        let field_offset = cursor.offset();
        let orientation = checked_range(
            cursor.u32(&format!("{} orientation", prefix))?,
            0,
            1,
            &format!("{} orientation", prefix),
            field_offset,
        )?;
        let field_offset = cursor.offset();
        let frame_count = checked_range(
            cursor.u32(&format!("{} frame count", prefix))?,
            2,
            1000,
            &format!("{} frame count", prefix),
            field_offset,
        )?;
        let duration = cursor.f32(&format!("{} duration", prefix))?;
        let placement = cursor.f32(&format!("{} placement", prefix))?;
        let field_offset = cursor.offset();
        let shot_count = checked_range(
            cursor.u32(&format!("{} shot count", prefix))?,
            1,
            6,
            &format!("{} shot count", prefix),
            field_offset,
        )?;
        let mut shot_slots = [Shot::default(); 6];
        for (shot_index, slot) in shot_slots.iter_mut().enumerate() {
            *slot = read_shot(&mut cursor, &format!("{} shot slot {}", prefix, shot_index))?;
        }

        let player_base = read_pose(
            &mut cursor,
            frame_count,
            bones,
            &format!("{} player base", prefix),
        )?;
        let target_base = read_pose(
            &mut cursor,
            frame_count,
            bones,
            &format!("{} target base", prefix),
        )?;
        let base_control = read_controls(
            &mut cursor,
            frame_count,
            &format!("{} base controls", prefix),
        )?;

        let mut player_shots = Vec::with_capacity(shot_count as usize);
        let mut target_shots = Vec::with_capacity(shot_count as usize);
        let mut shot_controls = Vec::with_capacity(shot_count as usize);
        for shot_index in 0..shot_count {
            let shot_prefix = format!("{} shot {}", prefix, shot_index);
            player_shots.push(read_pose(
                &mut cursor,
                phase_frames,
                bones,
                &format!("{} player", shot_prefix),
            )?);
            target_shots.push(read_pose(
                &mut cursor,
                phase_frames,
                bones,
                &format!("{} target", shot_prefix),
            )?);
            shot_controls.push(read_controls(
                &mut cursor,
                phase_frames,
                &format!("{} controls", shot_prefix),
            )?);
        }
        clips.push(Clip {
            id,
            display_name,
            orientation,
            frame_count,
            shot_count,
            duration,
            placement,
            shot_slots,
            player_base,
            target_base,
            base_control,
            player_shots,
            target_shots,
            shot_controls,
        });
    }
    cursor.finish("GFU5 clips")?;
    Ok(Gfu5 {
        bytes: cursor.data,
        bone_ids,
        phase_frame_count: phase_frames,
        clips,
    })
}

/// Parse a complete GFH1 resource and require its bone table to match GFU5.
pub fn parse_gfh1<D: IntoResourceBytes, B: AsRef<[u32]>>(
    data: D,
    expected_bones: B,
) -> ResourceResult<Gfh1> {
    let mut cursor = Cursor::new(data.into_resource_bytes());
    let magic_offset = cursor.take(4, "GFH1 magic")?;
    if !magic_is(&cursor.data, magic_offset, b"GFH1") {
        return Err(at("bad GFH1 magic", magic_offset));
    }

    let field_offset = cursor.offset();
    let bones = checked_range(
        cursor.u32("GFH1 bone count")?,
        1,
        128,
        "GFH1 bone count",
        field_offset,
    )?;
    let field_offset = cursor.offset();
    let hold_count = cursor.u32("GFH1 hold count")?;
    if hold_count != 5 {
        return Err(at("GFH1 hold count is not 5", field_offset));
    }
    let field_offset = cursor.offset();
    let transition_frames = checked_range(
        cursor.u32("GFH1 transition frame count")?,
        2,
        1000,
        "GFH1 transition frame count",
        field_offset,
    )?;
    let placement = cursor.f32("GFH1 placement")?;
    let bone_ids = read_u32_array(&mut cursor, bones as usize, "GFH1 bone IDs")?;
    if bone_ids.as_slice() != expected_bones.as_ref() {
        return Err(at("GFH1 bone IDs do not match the GFU5 bone table", 20));
    }

    let mut holds: [Hold; 5] = Default::default();
    for (index, hold) in holds.iter_mut().enumerate() {
        *hold = read_hold(&mut cursor, index as u32, bones)?;
    }
    let mut grids: [ThrowGrid; 2] = Default::default();
    for (index, grid) in grids.iter_mut().enumerate() {
        *grid = read_grid(&mut cursor, index as u32, bones, transition_frames)?;
    }
    cursor.finish("GFH1 grids")?;
    Ok(Gfh1 {
        bytes: cursor.data,
        bone_ids,
        transition_frame_count: transition_frames,
        placement,
        holds,
        grids,
    })
}

fn validate_pose_track(track: &PoseTrack) -> ResourceResult<usize> {
    let size = track.bytes.len();
    if track.offset > size {
        return Err(invalid("pose-track offset is outside its bytes"));
    }
    let position_bytes =
        checked_product(track.frames as usize, POSITION_SIZE, "pose position bytes")?;
    let rotation_values = checked_product(
        track.frames as usize,
        track.bones as usize,
        "pose rotation count",
    )?;
    let rotation_bytes = checked_product(rotation_values, ROTATION_SIZE, "pose rotation bytes")?;

    if position_bytes > size - track.offset {
        return Err(invalid("truncated pose-track positions"));
    }
    let rotations_offset = track.offset + position_bytes;
    if rotation_bytes > size - rotations_offset {
        return Err(invalid("truncated pose-track rotations"));
    }
    Ok(rotations_offset)
}

fn validate_scalar_track(track: &ScalarTrack) -> ResourceResult<usize> {
    let size = track.bytes.len();
    if track.offset > size {
        return Err(invalid("scalar-track offset is outside its bytes"));
    }
    let bytes = checked_product(
        track.frames as usize,
        SCALAR_PAIR_SIZE,
        "scalar-track bytes",
    )?;
    if bytes > size - track.offset {
        return Err(invalid("truncated scalar track"));
    }
    Ok(bytes)
}

impl PoseTrack {
    /// Read one root position from the track.
    pub fn position(&self, frame: u32) -> ResourceResult<Vec3> {
        validate_pose_track(self)?;
        if frame >= self.frames {
            return Err(out_of_range("pose-track frame index is out of range"));
        }
        let offset = self.offset + frame as usize * POSITION_SIZE;
        Ok(Vec3 {
            x: read_f32_at(&self.bytes, offset),
            y: read_f32_at(&self.bytes, offset + 4),
            z: read_f32_at(&self.bytes, offset + 8),
        })
    }

    /// Read a compressed rotation as signed-int16 components converted to f32.
    /// No fixed-point rescaling is performed.
    pub fn rotation(&self, frame: u32, bone: u32) -> ResourceResult<Quat> {
        let rotations_offset = validate_pose_track(self)?;
        if frame >= self.frames {
            return Err(out_of_range("pose-track frame index is out of range"));
        }
        if bone >= self.bones {
            return Err(out_of_range("pose-track bone index is out of range"));
        }
        let rotation_index = frame as usize * self.bones as usize + bone as usize;
        let offset = rotations_offset + rotation_index * ROTATION_SIZE;
        Ok(Quat {
            x: read_i16_at(&self.bytes, offset) as f32,
            y: read_i16_at(&self.bytes, offset + 2) as f32,
            z: read_i16_at(&self.bytes, offset + 4) as f32,
            w: read_i16_at(&self.bytes, offset + 6) as f32,
        })
    }

    /// Read and normalize a compressed rotation.
    pub fn unit_rotation(&self, frame: u32, bone: u32) -> ResourceResult<Quat> {
        normalize_quaternion(&self.rotation(frame, bone)?)
    }

    /// Alias using the terminology of the resource-format documentation.
    pub fn unit_quaternion(&self, frame: u32, bone: u32) -> ResourceResult<Quat> {
        self.unit_rotation(frame, bone)
    }
}

impl ScalarTrack {
    /// Read one `(player, target)` scalar pair.
    pub fn get(&self, frame: u32) -> ResourceResult<(f32, f32)> {
        validate_scalar_track(self)?;
        if frame >= self.frames {
            return Err(out_of_range("scalar-track frame index is out of range"));
        }
        let offset = self.offset + frame as usize * SCALAR_PAIR_SIZE;
        Ok((
            read_f32_at(&self.bytes, offset),
            read_f32_at(&self.bytes, offset + 4),
        ))
    }
}

impl ThrowGrid {
    /// Return the row-major grid index, with A as the fastest-changing axis.
    pub fn grid_index(&self, a: u32, b: u32) -> ResourceResult<u32> {
        if a >= self.count_a {
            return Err(out_of_range("grid A index is out of range"));
        }
        if b >= self.count_b {
            return Err(out_of_range("grid B index is out of range"));
        }
        let index = b as u64 * self.count_a as u64 + a as u64;
        if index > u32::MAX as u64 {
            return Err(out_of_range("grid index overflows uint32"));
        }
        Ok(index as u32)
    }
}

fn quaternion_norm(value: &Quat) -> ResourceResult<f64> {
    if !value.x.is_finite() || !value.y.is_finite() || !value.z.is_finite() || !value.w.is_finite()
    {
        return Err(invalid("non-finite quaternion component"));
    }
    let x = value.x as f64;
    let y = value.y as f64;
    let z = value.z as f64;
    let w = value.w as f64;
    let norm = (x * x + y * y + z * z + w * w).sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return Err(invalid("cannot normalize a zero or non-finite quaternion"));
    }
    Ok(norm)
}

fn normalize_quaternion(value: &Quat) -> ResourceResult<Quat> {
    let norm = quaternion_norm(value)?;
    Ok(Quat {
        x: (value.x as f64 / norm) as f32,
        y: (value.y as f64 / norm) as f32,
        z: (value.z as f64 / norm) as f32,
        w: (value.w as f64 / norm) as f32,
    })
}

fn validate_weight(weight: f32) -> ResourceResult<()> {
    if !weight.is_finite() || weight < 0.0 || weight > 1.0 {
        return Err(invalid("blend weight must be finite and in 0..1"));
    }
    Ok(())
}

fn normalized_nlerp(a: &Quat, b: &Quat, weight: f32) -> ResourceResult<Quat> {
    validate_weight(weight)?;
    quaternion_norm(a)?;
    quaternion_norm(b)?;

    let mut corrected = *b;
    let dot = a.x as f64 * b.x as f64
        + a.y as f64 * b.y as f64
        + a.z as f64 * b.z as f64
        + a.w as f64 * b.w as f64;
    if dot < 0.0 {
        corrected.x = -corrected.x;
        corrected.y = -corrected.y;
        corrected.z = -corrected.z;
        corrected.w = -corrected.w;
    }

    let t = weight as f64;
    let one_minus_t = 1.0 - t;
    let mixed = Quat {
        x: (one_minus_t * a.x as f64 + t * corrected.x as f64) as f32,
        y: (one_minus_t * a.y as f64 + t * corrected.y as f64) as f32,
        z: (one_minus_t * a.z as f64 + t * corrected.z as f64) as f32,
        w: (one_minus_t * a.w as f64 + t * corrected.w as f64) as f32,
    };
    normalize_quaternion(&mixed)
}

fn finite_vec(value: &Vec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

fn interpolate_root(a: &Vec3, b: &Vec3, weight: f32) -> ResourceResult<Vec3> {
    if !finite_vec(a) || !finite_vec(b) {
        return Err(invalid("non-finite root position"));
    }
    let t = weight as f64;
    let one_minus_t = 1.0 - t;
    let result = Vec3 {
        x: (one_minus_t * a.x as f64 + t * b.x as f64) as f32,
        y: (one_minus_t * a.y as f64 + t * b.y as f64) as f32,
        z: (one_minus_t * a.z as f64 + t * b.z as f64) as f32,
    };
    if !finite_vec(&result) {
        return Err(invalid("non-finite interpolated root position"));
    }
    Ok(result)
}

fn sample_between(
    track: &PoseTrack,
    lower: u32,
    upper: u32,
    weight: f32,
) -> ResourceResult<PoseSample> {
    let first_root = track.position(lower)?;
    let second_root = track.position(upper)?;
    let root = interpolate_root(&first_root, &second_root, weight)?;
    let mut rotations = Vec::with_capacity(track.bones as usize);
    for bone in 0..track.bones {
        rotations.push(normalized_nlerp(
            &track.rotation(lower, bone)?,
            &track.rotation(upper, bone)?,
            weight,
        )?);
    }
    Ok(PoseSample { root, rotations })
}

/// Sample a track at 30 fps, clamping time to its available frame range.
pub fn sample_track(track: &PoseTrack, time_seconds: f32) -> ResourceResult<PoseSample> {
    if !time_seconds.is_finite() {
        return Err(invalid("sample time must be finite"));
    }
    validate_pose_track(track)?;
    if track.frames == 0 {
        return Err(invalid("cannot sample an empty pose track"));
    }

    let last_frame = (track.frames - 1) as f64;
    let mut frame_position = 0.0_f64;
    if time_seconds > 0.0 {
        let time = time_seconds as f64;
        if time >= last_frame / 30.0 {
            frame_position = last_frame;
        } else {
            frame_position = time * 30.0;
        }
    }
    let lower_exact = frame_position.floor();
    let lower = lower_exact as u32;
    let next = lower.wrapping_add(1);
    let upper = if next < track.frames { next } else { lower };
    let weight = (frame_position - lower_exact) as f32;
    sample_between(track, lower, upper, weight)
}

/// Sample an exact frame, normalizing each stored rotation.
pub fn sample_track_frame(track: &PoseTrack, frame: u32) -> ResourceResult<PoseSample> {
    validate_pose_track(track)?;
    if frame >= track.frames {
        return Err(out_of_range("pose-track frame index is out of range"));
    }
    let root = track.position(frame)?;
    let mut rotations = Vec::with_capacity(track.bones as usize);
    for bone in 0..track.bones {
        rotations.push(track.unit_rotation(frame, bone)?);
    }
    Ok(PoseSample { root, rotations })
}

/// Sample a looping track at 30 fps, including last-frame-to-frame-zero interpolation.
pub fn sample_track_loop(track: &PoseTrack, time_seconds: f32) -> ResourceResult<PoseSample> {
    if !time_seconds.is_finite() {
        return Err(invalid("sample time must be finite"));
    }
    validate_pose_track(track)?;
    if track.frames == 0 {
        return Err(invalid("cannot sample an empty pose track"));
    }

    let frames = track.frames as f64;
    let mut frame_position = (time_seconds as f64 * 30.0) % frames;
    if frame_position < 0.0 {
        frame_position += frames;
    }
    let lower_exact = frame_position.floor();
    let lower = lower_exact as u32;
    let upper = lower.wrapping_add(1) % track.frames;
    let weight = (frame_position - lower_exact) as f32;
    sample_between(track, lower, upper, weight)
}

/// Blend two samples with the original sign-correcting normalized nlerp.
pub fn blend_samples(a: &PoseSample, b: &PoseSample, weight: f32) -> ResourceResult<PoseSample> {
    if a.rotations.len() != b.rotations.len() {
        return Err(invalid("cannot blend samples with different bone counts"));
    }
    validate_weight(weight)?;
    let root = interpolate_root(&a.root, &b.root, weight)?;
    let mut rotations = Vec::with_capacity(a.rotations.len());
    for index in 0..a.rotations.len() {
        rotations.push(normalized_nlerp(
            &a.rotations[index],
            &b.rotations[index],
            weight,
        )?);
    }
    Ok(PoseSample { root, rotations })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u16(output: &mut Vec<u8>, value: u16) {
        output.extend_from_slice(&value.to_le_bytes());
    }

    fn push_i16(output: &mut Vec<u8>, value: i16) {
        push_u16(output, value as u16);
    }

    fn push_u32(output: &mut Vec<u8>, value: u32) {
        output.extend_from_slice(&value.to_le_bytes());
    }

    fn push_f32(output: &mut Vec<u8>, value: f32) {
        push_u32(output, value.to_bits());
    }

    fn write_u32(output: &mut [u8], offset: usize, value: u32) {
        output[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn sign_test_track() -> PoseTrack {
        let mut bytes = Vec::new();
        for value in [0.0_f32, 0.0, 0.0, 10.0, 20.0, 30.0] {
            push_f32(&mut bytes, value);
        }
        for value in [0_i16, 0, 0, 32767, 0, 0, 0, -32767] {
            push_i16(&mut bytes, value);
        }
        PoseTrack {
            bytes: Arc::from(bytes),
            offset: 0,
            frames: 2,
            bones: 1,
        }
    }

    fn near(actual: f32, expected: f32) -> bool {
        actual.is_finite() && (actual - expected).abs() <= 1.0e-5 * 1.0_f32.max(expected.abs())
    }

    fn expect_invalid<T>(result: ResourceResult<T>) -> String {
        match result {
            Err(ResourceError::InvalidArgument(message)) => message,
            Err(other) => panic!("expected invalid argument, got {:?}", other),
            Ok(_) => panic!("expected invalid argument, got success"),
        }
    }

    fn expect_out_of_range<T>(result: ResourceResult<T>) -> String {
        match result {
            Err(ResourceError::OutOfRange(message)) => message,
            Err(other) => panic!("expected out of range, got {:?}", other),
            Ok(_) => panic!("expected out of range, got success"),
        }
    }

    fn gfu_bytes() -> Arc<[u8]> {
        Arc::from(&include_bytes!("../resources/GUNFU_CLIPS.gfu5")[..])
    }

    fn gfh_bytes() -> Arc<[u8]> {
        Arc::from(&include_bytes!("../resources/GUNFU_HOLDS.gfh1")[..])
    }

    // Keep captured resource golden values at their original precision.
    #[allow(clippy::excessive_precision)]
    #[test]
    fn bundled_resources_have_the_original_layout_and_shared_bytes() {
        let gfu_data = gfu_bytes();
        let gfh_data = gfh_bytes();
        assert_eq!(gfu_data.len(), 960_808);
        assert_eq!(gfh_data.len(), 953_092);

        let gfu = parse_gfu5(Arc::clone(&gfu_data)).unwrap();
        assert!(Arc::ptr_eq(&gfu.bytes, &gfu_data));
        assert_eq!(gfu.bone_ids.len(), 101);
        assert_eq!(gfu.phase_frame_count, 48);
        assert_eq!(gfu.clips.len(), 5);
        assert_eq!(
            &gfu.bone_ids[..8],
            &[
                0x6686685c, 0x8133de19, 0x3314f242, 0xaf6f89c0, 0x3ec3bb37, 0x7e92b994, 0x3d8f0672,
                0x1ab4c1e2,
            ]
        );
        assert_eq!(&gfu.bone_ids[98..], &[0x1c20614b, 0x229f14a7, 0x0e4a4ee7]);

        let ids = [
            "head_off",
            "over_the_hip",
            "leg_and_head",
            "behind_you",
            "on_your_knees",
        ];
        let display_names = [
            "Head Off",
            "Over the Hip",
            "Leg and Head",
            "Behind You",
            "On Your Knees",
        ];
        let frames = [34, 64, 64, 70, 54];
        let shot_counts = [1, 1, 2, 1, 1];
        let orientations = [0, 0, 0, 0, 1];
        let durations = [1.1_f32, 2.1, 2.08, 2.3, 1.76];
        let base_offsets = [0x228_usize, 0x21a3c, 0x4f640, 0x90bc4, 0xc0ef8];
        for index in 0..gfu.clips.len() {
            let clip = &gfu.clips[index];
            assert_eq!(clip.id, ids[index]);
            assert_eq!(clip.display_name, display_names[index]);
            assert_eq!(clip.frame_count, frames[index]);
            assert_eq!(clip.shot_count, shot_counts[index]);
            assert_eq!(clip.orientation, orientations[index]);
            assert_eq!(clip.duration, durations[index]);
            assert_eq!(clip.player_base.offset, base_offsets[index]);
            assert!(Arc::ptr_eq(&clip.player_base.bytes, &gfu.bytes));
            assert!(Arc::ptr_eq(&clip.target_base.bytes, &gfu.bytes));
            assert!(Arc::ptr_eq(&clip.base_control.bytes, &gfu.bytes));
            assert_eq!(clip.player_base.frames, clip.frame_count);
            assert_eq!(clip.player_base.bones, 101);
            assert_eq!(clip.player_shots.len(), clip.shot_count as usize);
            assert_eq!(clip.target_shots.len(), clip.shot_count as usize);
            assert_eq!(clip.shot_controls.len(), clip.shot_count as usize);
            for shot in 0..clip.shot_count as usize {
                assert_eq!(clip.player_shots[shot].frames, 48);
                assert_eq!(clip.player_shots[shot].bones, 101);
                assert_eq!(clip.target_shots[shot].frames, 48);
                assert_eq!(clip.shot_controls[shot].frames, 48);
            }
            for slot in clip.shot_slots.iter().skip(clip.shot_count as usize) {
                assert_eq!(slot.time, 0.0);
                assert_eq!(slot.bone_hash, 0);
                assert_eq!(slot.type_, 0);
            }
        }
        assert!(near(gfu.clips[0].placement, 1.4208799600601196));
        assert!(near(gfu.clips[1].placement, 1.7067220211029053));
        assert!(near(gfu.clips[2].placement, 2.2));
        assert!(near(gfu.clips[3].placement, 2.3977696895599365));
        assert!(near(gfu.clips[4].placement, 0.8));

        let first_position = gfu.clips[0].player_base.position(0).unwrap();
        assert!(near(first_position.x, 6.697052594972774e-05));
        assert!(near(first_position.y, 0.011887379921972752));
        assert!(near(first_position.z, 0.010609387420117855));
        let raw = gfu.clips[0].player_base.rotation(0, 0).unwrap();
        assert_eq!(raw.x, -500.0);
        assert_eq!(raw.y, -549.0);
        assert_eq!(raw.z, -10433.0);
        assert_eq!(raw.w, 31053.0);
        let unit = gfu.clips[0].player_base.unit_rotation(0, 0).unwrap();
        assert!(near(unit.x, -0.015259173658295771));
        assert!(near(unit.y, -0.016754572676808757));
        assert!(near(unit.z, -0.3183979175539996));
        assert!(near(unit.w, 0.9476862392221173));
        assert_eq!(gfu.clips[0].shot_slots[0].time, 0.52);
        assert_eq!(gfu.clips[0].shot_slots[0].bone_hash, 0x34c53e77);
        assert_eq!(gfu.clips[0].shot_slots[0].type_, 1);
        assert_eq!(gfu.clips[2].shot_slots[1].time, 1.52);

        let gfh = parse_gfh1(Arc::clone(&gfh_data), &gfu.bone_ids).unwrap();
        assert!(Arc::ptr_eq(&gfh.bytes, &gfh_data));
        assert_eq!(gfh.bone_ids, gfu.bone_ids);
        assert_eq!(gfh.transition_frame_count, 120);
        assert_eq!(gfh.placement, 0.95);
        let hold_names = ["throw", "execute_s", "down", "execute_g", "up"];
        let hold_frames = [50, 30, 42, 34, 30];
        let hold_shots = [0, 2, 0, 2, 0];
        let hold_durations = [1.62_f32, 0.95, 1.36, 1.08, 0.94];
        let hold_offsets = [0x1dc_usize, 0x14a30, 0x20f44, 0x32318, 0x4026c];
        let first_scalars = [
            0.0_f32,
            std::f32::consts::PI,
            std::f32::consts::PI,
            4.712389,
            4.712389,
        ];
        for index in 0..gfh.holds.len() {
            let hold = &gfh.holds[index];
            assert_eq!(hold.name, hold_names[index]);
            assert_eq!(hold.frame_count, hold_frames[index]);
            assert_eq!(hold.shot_count, hold_shots[index]);
            assert_eq!(hold.duration, hold_durations[index]);
            assert_eq!(hold.player.offset, hold_offsets[index]);
            assert_eq!(hold.player.frames, hold.frame_count);
            assert_eq!(hold.player.bones, 101);
            assert!(Arc::ptr_eq(&hold.player.bytes, &gfh.bytes));
            assert!(Arc::ptr_eq(&hold.scalars.bytes, &gfh.bytes));
            let first = hold.scalars.get(0).unwrap();
            assert!(near(first.0, first_scalars[index]));
            assert_eq!(first.1, 0.0);
            let last = hold.scalars.get(hold.frame_count - 1).unwrap();
            assert_eq!(last.1, 0.0);
            for slot in hold.shot_slots.iter().skip(hold.shot_count as usize) {
                assert_eq!(slot.time, 0.0);
                assert_eq!(slot.bone_hash, 0);
                assert_eq!(slot.type_, 0);
            }
        }
        assert_eq!(gfh.holds[1].shot_slots[0].bone_hash, 0xa54d1d66);
        assert_eq!(gfh.holds[1].shot_slots[1].time, 0.72);
        assert_eq!(gfh.holds[3].shot_slots[0].bone_hash, 0x2b3fa955);

        assert_eq!((gfh.grids[0].count_a, gfh.grids[0].count_b), (25, 7));
        assert_eq!((gfh.grids[1].count_a, gfh.grids[1].count_b), (25, 5));
        let grid_player_offsets = [0x4c7d4_usize, 0x9f9c0];
        let grid_pose_offsets = [0x7c894_usize, 0xcfa80];
        for index in 0..gfh.grids.len() {
            let grid = &gfh.grids[index];
            assert_eq!(grid.axis_a.len(), grid.count_a as usize);
            assert_eq!(grid.axis_b.len(), grid.count_b as usize);
            assert_eq!(grid.player.frames, 120);
            assert_eq!(grid.target.frames, 120);
            assert_eq!(grid.player.bones, 101);
            assert_eq!(grid.grid.frames, grid.count_a * grid.count_b);
            assert_eq!(grid.player.offset, grid_player_offsets[index]);
            assert_eq!(grid.grid.offset, grid_pose_offsets[index]);
            for b in 0..grid.count_b {
                for a in 0..grid.count_a {
                    assert_eq!(grid.grid_index(a, b).unwrap(), b * grid.count_a + a);
                }
            }
        }
        assert!(near(gfh.grids[0].axis_a[0], -4.188790321350098));
        assert_eq!(gfh.grids[0].axis_a[16], 0.0);
        assert_eq!(gfh.grids[0].axis_b[3], 0.0);
        assert!(near(gfh.grids[1].axis_a[0], -std::f32::consts::PI));
        assert!(near(gfh.grids[1].axis_a[24], std::f32::consts::PI));
        let cell = gfh.grids[0]
            .grid
            .position(gfh.grids[0].grid_index(0, 0).unwrap())
            .unwrap();
        assert!(near(cell.x, 0.0625));
        assert!(near(cell.y, 0.09249997138977051));
        assert!(near(cell.z, -0.42000001668930054));
    }

    #[test]
    fn malformed_resources_are_rejected_without_changing_validation_rules() {
        let gfu_data = gfu_bytes();
        let gfh_data = gfh_bytes();
        let gfu = parse_gfu5(Arc::clone(&gfu_data)).unwrap();

        for size in [0_usize, 1, 3, 4, 15, 16, 0x1a4, 0x228, 960_807] {
            expect_invalid(parse_gfu5(gfu_data[..size].to_vec()));
        }
        for size in [0_usize, 3, 19, 20, 0x1dc, 953_091] {
            expect_invalid(parse_gfh1(gfh_data[..size].to_vec(), &gfu.bone_ids));
        }
        let mut trailing = gfu_data.to_vec();
        trailing.push(0);
        expect_invalid(parse_gfu5(trailing));
        let mut trailing = gfh_data.to_vec();
        trailing.push(0);
        expect_invalid(parse_gfh1(trailing, &gfu.bone_ids));

        let mut bad = gfu_data.to_vec();
        bad[0] = b'X';
        assert_eq!(
            expect_invalid(parse_gfu5(bad)),
            "bad GFU5 magic at resource offset 0"
        );
        let mut bad = gfu_data.to_vec();
        write_u32(&mut bad, 4, 0);
        expect_invalid(parse_gfu5(bad));
        let mut bad = gfu_data.to_vec();
        write_u32(&mut bad, 4, u32::MAX);
        expect_invalid(parse_gfu5(bad));
        let mut bad = gfu_data.to_vec();
        write_u32(&mut bad, 8, 33);
        expect_invalid(parse_gfu5(bad));
        let mut bad = gfu_data.to_vec();
        write_u32(&mut bad, 12, 1);
        expect_invalid(parse_gfu5(bad));
        let mut bad = gfu_data.to_vec();
        write_u32(&mut bad, 0x1a4 + 0x28, 2);
        expect_invalid(parse_gfu5(bad));
        let mut bad = gfu_data.to_vec();
        write_u32(&mut bad, 0x1a4 + 0x2c, 1001);
        expect_invalid(parse_gfu5(bad));
        let mut bad = gfu_data.to_vec();
        write_u32(&mut bad, 0x1a4 + 0x38, 0);
        expect_invalid(parse_gfu5(bad));

        let mut bad = gfh_data.to_vec();
        bad[0] = b'X';
        expect_invalid(parse_gfh1(bad, &gfu.bone_ids));
        let mut bad = gfh_data.to_vec();
        write_u32(&mut bad, 8, 4);
        expect_invalid(parse_gfh1(bad, &gfu.bone_ids));
        let mut bad = gfh_data.to_vec();
        write_u32(&mut bad, 12, 1001);
        expect_invalid(parse_gfh1(bad, &gfu.bone_ids));
        let mut bad = gfh_data.to_vec();
        write_u32(&mut bad, 0x4c74c, 1);
        expect_invalid(parse_gfh1(bad, &gfu.bone_ids));

        let mut wrong_bones = gfu.bone_ids.clone();
        wrong_bones[37] ^= 0x8000_0000;
        expect_invalid(parse_gfh1(Arc::clone(&gfh_data), &wrong_bones));
        wrong_bones.pop();
        expect_invalid(parse_gfh1(Arc::clone(&gfh_data), &wrong_bones));

        // The binary loader accepts these values; validation happens on use.
        let mut nonfinite = gfu_data.to_vec();
        write_u32(&mut nonfinite, 0x1a4 + 0x30, 0x7fc0_0000);
        assert!(parse_gfu5(nonfinite).is_ok());
        let mut non_ascii_name = gfu_data.to_vec();
        non_ascii_name[0x1a4] = 0xff;
        assert!(parse_gfu5(non_ascii_name).is_ok());
    }

    #[test]
    fn accessors_validate_geometry_before_indices() {
        let gfu = parse_gfu5(gfu_bytes()).unwrap();
        let gfh = parse_gfh1(gfh_bytes(), &gfu.bone_ids).unwrap();
        expect_out_of_range(gfu.clips[0].player_base.position(34));
        expect_out_of_range(gfu.clips[0].player_base.rotation(34, 0));
        expect_out_of_range(gfu.clips[0].player_base.rotation(0, 101));
        expect_out_of_range(gfh.holds[0].scalars.get(50));
        expect_out_of_range(gfh.grids[0].grid_index(25, 0));
        expect_out_of_range(gfh.grids[0].grid_index(0, 7));

        let mut broken = gfu.clips[0].player_base.clone();
        broken.offset = broken.bytes.len() + 1;
        assert_eq!(
            expect_invalid(broken.position(0)),
            "pose-track offset is outside its bytes"
        );
        let mut broken = gfu.clips[0].player_base.clone();
        broken.frames = u32::MAX;
        broken.bones = u32::MAX;
        expect_invalid(broken.rotation(0, 0));
        let mut scalars = ScalarTrack {
            bytes: Arc::clone(&gfu.clips[0].player_base.bytes),
            offset: 0,
            frames: 2,
        };
        scalars.frames = u32::MAX;
        expect_invalid(scalars.get(0));

        let mut truncated = gfu.clips[0].player_base.clone();
        truncated.bytes = Arc::from(&truncated.bytes[..20]);
        expect_invalid(truncated.position(0));
    }

    #[test]
    fn interpolation_preserves_raw_rotations_clamping_and_looping() {
        let track = sign_test_track();
        assert_eq!(track.bytes.len(), 40);
        assert_eq!(track.rotation(0, 0).unwrap().w, 32767.0);
        assert_eq!(track.rotation(1, 0).unwrap().w, -32767.0);
        assert!(near(track.unit_rotation(0, 0).unwrap().w, 1.0));
        assert!(near(track.unit_rotation(1, 0).unwrap().w, -1.0));

        let halfway = sample_track(&track, 1.0 / 60.0).unwrap();
        assert!(near(halfway.root.x, 5.0));
        assert!(near(halfway.root.y, 10.0));
        assert!(near(halfway.root.z, 15.0));
        assert_eq!(halfway.rotations.len(), 1);
        assert!(near(halfway.rotations[0].x, 0.0));
        assert!(near(halfway.rotations[0].y, 0.0));
        assert!(near(halfway.rotations[0].z, 0.0));
        assert!(near(halfway.rotations[0].w, 1.0));

        let before = sample_track(&track, -100.0).unwrap();
        let after = sample_track(&track, 100.0).unwrap();
        assert!(near(before.root.x, 0.0));
        assert!(near(before.rotations[0].w, 1.0));
        assert!(near(after.root.x, 10.0));
        assert!(near(after.root.y, 20.0));
        assert!(near(after.root.z, 30.0));
        assert!(near(after.rotations[0].w.abs(), 1.0));

        let loop_wrap = sample_track_loop(&track, 3.0 / 60.0).unwrap();
        assert!(near(loop_wrap.root.x, 5.0));
        assert!(near(loop_wrap.root.y, 10.0));
        assert!(near(loop_wrap.root.z, 15.0));
        assert!(near(loop_wrap.rotations[0].w.abs(), 1.0));
        let loop_full = sample_track_loop(&track, 2.0 / 30.0).unwrap();
        assert!(near(loop_full.root.x, 0.0));
        assert!(near(loop_full.root.y, 0.0));
        assert!(near(loop_full.root.z, 0.0));
        let loop_negative = sample_track_loop(&track, -1.0 / 60.0).unwrap();
        assert!(near(loop_negative.root.x, 5.0));
        assert!(near(loop_negative.root.y, 10.0));
        assert!(near(loop_negative.root.z, 15.0));
        let exact = sample_track_frame(&track, 1).unwrap();
        assert!(near(exact.root.x, 10.0));
        assert!(near(exact.root.y, 20.0));
        assert!(near(exact.root.z, 30.0));
        assert!(near(exact.rotations[0].w.abs(), 1.0));
        expect_out_of_range(sample_track_frame(&track, 2));
    }

    // Keep captured blend golden values at their original precision.
    #[allow(clippy::excessive_precision)]
    #[test]
    fn interpolation_rejects_the_same_invalid_values_as_cpp() {
        let track = sign_test_track();
        expect_invalid(sample_track(&track, f32::NAN));
        expect_invalid(sample_track(&track, f32::INFINITY));
        expect_invalid(sample_track_loop(&track, f32::NAN));
        expect_invalid(sample_track(&PoseTrack::default(), 0.0));
        expect_out_of_range(sample_track_frame(&PoseTrack::default(), 0));

        let mut zero_bytes = track.bytes.to_vec();
        zero_bytes[24..].fill(0);
        let zero_track = PoseTrack {
            bytes: Arc::from(zero_bytes),
            ..track.clone()
        };
        expect_invalid(zero_track.unit_rotation(0, 0));
        expect_invalid(sample_track(&zero_track, 0.0));

        let mut nan_bytes = track.bytes.to_vec();
        write_u32(&mut nan_bytes, 0, 0x7fc0_0000);
        let nan_track = PoseTrack {
            bytes: Arc::from(nan_bytes),
            ..track.clone()
        };
        expect_invalid(sample_track(&nan_track, 0.0));

        let diagonal = 0.5_f32.sqrt();
        let a = PoseSample {
            root: Vec3 {
                x: 0.0,
                y: 2.0,
                z: 4.0,
            },
            rotations: vec![Quat {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            }],
        };
        let b = PoseSample {
            root: Vec3 {
                x: 10.0,
                y: 14.0,
                z: 18.0,
            },
            rotations: vec![Quat {
                x: -diagonal,
                y: 0.0,
                z: 0.0,
                w: -diagonal,
            }],
        };
        let blended = blend_samples(&a, &b, 0.5).unwrap();
        assert!(near(blended.root.x, 5.0));
        assert!(near(blended.root.y, 8.0));
        assert!(near(blended.root.z, 11.0));
        assert!(near(blended.rotations[0].x, 0.38268343236509));
        assert!(near(blended.rotations[0].y, 0.0));
        assert!(near(blended.rotations[0].z, 0.0));
        assert!(near(blended.rotations[0].w, 0.92387953251129));

        let mut mismatched = b.clone();
        mismatched.rotations.push(Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        });
        expect_invalid(blend_samples(&a, &mismatched, 0.5));
        let mut zero = b.clone();
        zero.rotations[0] = Quat::default();
        expect_invalid(blend_samples(&a, &zero, 0.5));
        expect_invalid(blend_samples(&a, &b, f32::NAN));
        expect_invalid(blend_samples(&a, &b, f32::INFINITY));
        expect_invalid(blend_samples(&a, &b, -0.01));
        expect_invalid(blend_samples(&a, &b, 1.01));
    }
}
