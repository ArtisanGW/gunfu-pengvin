//! Byte-exact codecs for the ASCII Gun Fu pose, clear, and dummy-spawn packets.
//!
//! Packet sizes in this module are byte counts, not Unicode scalar counts.
//! Decoders accept `AsRef<[u8]>`, so both strings and arbitrary byte slices can
//! be validated without a UTF-8 precondition.  Only lowercase hexadecimal is
//! accepted, matching the native wire format.

pub use crate::resources::{Quat, Vec3};
use std::fmt;

const POSE_HEADER_SIZE: usize = 46;
const POSE_ROW_SIZE: usize = 36;
const MAX_POSE_ROWS: usize = 101;
const MAX_PACKET_SIZE: usize = 4096;
const CLEAR_PACKET_SIZE: usize = 10;
const DUMMY_SPAWN_PACKET_SIZE: usize = 58;
const DUMMY_DELETE_PACKET_SIZE: usize = 10;
const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// An error produced while encoding or decoding a wire packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecError {
    pub message: String,
}

impl CodecError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for CodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CodecError {}

impl From<CodecError> for String {
    fn from(error: CodecError) -> Self {
        error.message
    }
}

/// Convenient result alias for codec operations.
pub type CodecResult<T> = Result<T, CodecError>;

/// One bone rotation row in a pose packet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PoseRow {
    pub bone: u16,
    pub rotation: Quat,
}

/// A generation-tagged pose packet with two native handle cells.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PosePacket {
    pub generation: u32,
    pub handle_lo: u64,
    pub handle_hi: u64,
    pub rows: Vec<PoseRow>,
}

/// A dummy actor spawn request.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DummySpawnPacket {
    pub id: u32,
    pub model: u64,
    pub position: Vec3,
    pub heading: f32,
}

/// A serial-scoped dummy deletion request.  Serial zero is deliberately
/// invalid: there is no broadcast/delete-all form in the validation protocol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DummyDeletePacket {
    pub id: u32,
}

fn append_hex(output: &mut String, value: u64, digits: usize) {
    for index in (0..digits).rev() {
        let shift = (index * 4) as u32;
        output.push(HEX_DIGITS[((value >> shift) & 0x0f) as usize] as char);
    }
}

fn append_float_hex(output: &mut String, value: f32) {
    append_hex(output, value.to_bits() as u64, 8);
}

fn read_hex(text: &[u8], offset: usize, digits: usize) -> Option<u64> {
    if offset > text.len() || digits > text.len() - offset {
        return None;
    }
    let mut value = 0_u64;
    for index in 0..digits {
        let character = text[offset + index];
        let nibble = match character {
            b'0'..=b'9' => character - b'0',
            b'a'..=b'f' => character - b'a' + 10,
            _ => return None,
        };
        value = (value << 4) | nibble as u64;
    }
    Some(value)
}

fn finite_quaternion(value: &Quat) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite() && value.w.is_finite()
}

fn finite_vec3(value: &Vec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

fn malformed(message: &'static str) -> CodecError {
    CodecError::new(message)
}

/// Encode a pose packet as lowercase ASCII hexadecimal.
pub fn encode_pose_packet(packet: &PosePacket) -> CodecResult<String> {
    if packet.handle_lo == 0 && packet.handle_hi == 0 {
        return Err(malformed("pose packet handle must be nonzero"));
    }
    if packet.rows.len() > MAX_POSE_ROWS {
        return Err(malformed("pose packet exceeds 101 rows"));
    }
    for row in &packet.rows {
        if !finite_quaternion(&row.rotation) {
            return Err(malformed("pose packet quaternion is non-finite"));
        }
    }

    let size = POSE_HEADER_SIZE + packet.rows.len() * POSE_ROW_SIZE;
    if size > MAX_PACKET_SIZE {
        return Err(malformed("pose packet exceeds 4096 bytes"));
    }
    let mut output = String::with_capacity(size);
    output.push_str("G1");
    append_hex(&mut output, packet.generation as u64, 8);
    append_hex(&mut output, packet.handle_lo, 16);
    append_hex(&mut output, packet.handle_hi, 16);
    append_hex(&mut output, packet.rows.len() as u64, 4);
    for row in &packet.rows {
        append_hex(&mut output, row.bone as u64, 4);
        append_float_hex(&mut output, row.rotation.x);
        append_float_hex(&mut output, row.rotation.y);
        append_float_hex(&mut output, row.rotation.z);
        append_float_hex(&mut output, row.rotation.w);
    }
    Ok(output)
}

/// Decode and validate a pose packet.
///
/// The returned value is constructed separately, so an error never exposes a
/// partially decoded packet.  Either handle cell may be zero; only both zero
/// is invalid.
pub fn decode_pose_packet<T: AsRef<[u8]>>(text: T) -> CodecResult<PosePacket> {
    let text = text.as_ref();
    if text.len() < POSE_HEADER_SIZE {
        return Err(malformed("pose packet is shorter than its header"));
    }
    if text.len() > MAX_PACKET_SIZE {
        return Err(malformed("pose packet exceeds 4096 bytes"));
    }
    if text[0] != b'G' || text[1] != b'1' {
        return Err(malformed("bad pose packet magic"));
    }

    let header = (
        read_hex(text, 2, 8),
        read_hex(text, 10, 16),
        read_hex(text, 26, 16),
        read_hex(text, 42, 4),
    );
    let (generation, handle_lo, handle_hi, row_count) = match header {
        (Some(generation), Some(handle_lo), Some(handle_hi), Some(row_count)) => {
            (generation, handle_lo, handle_hi, row_count)
        }
        _ => return Err(malformed("malformed lowercase hex in pose header")),
    };
    if handle_lo == 0 && handle_hi == 0 {
        return Err(malformed("pose packet handle must be nonzero"));
    }
    if row_count > MAX_POSE_ROWS as u64 {
        return Err(malformed("pose packet exceeds 101 rows"));
    }
    let row_count = row_count as usize;
    let expected_size = POSE_HEADER_SIZE + row_count * POSE_ROW_SIZE;
    if text.len() != expected_size {
        return Err(malformed("pose packet length does not match its row count"));
    }

    let mut decoded = PosePacket {
        generation: generation as u32,
        handle_lo,
        handle_hi,
        rows: Vec::with_capacity(row_count),
    };
    for index in 0..row_count {
        let offset = POSE_HEADER_SIZE + index * POSE_ROW_SIZE;
        let row = (
            read_hex(text, offset, 4),
            read_hex(text, offset + 4, 8),
            read_hex(text, offset + 12, 8),
            read_hex(text, offset + 20, 8),
            read_hex(text, offset + 28, 8),
        );
        let (bone, x, y, z, w) = match row {
            (Some(bone), Some(x), Some(y), Some(z), Some(w)) => (bone, x, y, z, w),
            _ => return Err(malformed("malformed lowercase hex in pose row")),
        };
        let rotation = Quat {
            x: f32::from_bits(x as u32),
            y: f32::from_bits(y as u32),
            z: f32::from_bits(z as u32),
            w: f32::from_bits(w as u32),
        };
        if !finite_quaternion(&rotation) {
            return Err(malformed("pose packet quaternion is non-finite"));
        }
        decoded.rows.push(PoseRow {
            bone: bone as u16,
            rotation,
        });
    }
    Ok(decoded)
}

/// Encode a clear packet.  This operation is infallible, as in the C++ API.
pub fn encode_clear_packet(generation: u32) -> String {
    let mut output = String::with_capacity(CLEAR_PACKET_SIZE);
    output.push_str("C1");
    append_hex(&mut output, generation as u64, 8);
    output
}

/// Decode a clear packet, rejecting wrong lengths, magic, and non-lowercase hex.
pub fn decode_clear_packet<T: AsRef<[u8]>>(text: T) -> CodecResult<u32> {
    let text = text.as_ref();
    if text.len() != CLEAR_PACKET_SIZE || text[0] != b'C' || text[1] != b'1' {
        return Err(malformed(
            "clear packet must be exactly 10 bytes with C1 magic",
        ));
    }
    read_hex(text, 2, 8)
        .map(|generation| generation as u32)
        .ok_or_else(|| malformed("malformed lowercase hex in clear packet"))
}

/// Encode a dummy spawn packet as exactly 58 lowercase ASCII bytes.
pub fn encode_dummy_spawn_packet(packet: &DummySpawnPacket) -> CodecResult<String> {
    if packet.id == 0
        || packet.model == 0
        || !finite_vec3(&packet.position)
        || !packet.heading.is_finite()
    {
        return Err(malformed("invalid dummy spawn packet field"));
    }
    let mut output = String::with_capacity(DUMMY_SPAWN_PACKET_SIZE);
    output.push_str("D1");
    append_hex(&mut output, packet.id as u64, 8);
    append_hex(&mut output, packet.model, 16);
    append_float_hex(&mut output, packet.position.x);
    append_float_hex(&mut output, packet.position.y);
    append_float_hex(&mut output, packet.position.z);
    append_float_hex(&mut output, packet.heading);
    Ok(output)
}

/// Decode and validate a dummy spawn packet.
pub fn decode_dummy_spawn_packet<T: AsRef<[u8]>>(text: T) -> CodecResult<DummySpawnPacket> {
    let text = text.as_ref();
    if text.len() != DUMMY_SPAWN_PACKET_SIZE || text[0] != b'D' || text[1] != b'1' {
        return Err(malformed(
            "dummy spawn packet must be exactly 58 bytes with D1 magic",
        ));
    }
    let fields = (
        read_hex(text, 2, 8),
        read_hex(text, 10, 16),
        read_hex(text, 26, 8),
        read_hex(text, 34, 8),
        read_hex(text, 42, 8),
        read_hex(text, 50, 8),
    );
    let (id, model, x, y, z, heading) = match fields {
        (Some(id), Some(model), Some(x), Some(y), Some(z), Some(heading)) => {
            (id, model, x, y, z, heading)
        }
        _ => return Err(malformed("malformed lowercase hex in dummy spawn packet")),
    };
    let decoded = DummySpawnPacket {
        id: id as u32,
        model,
        position: Vec3 {
            x: f32::from_bits(x as u32),
            y: f32::from_bits(y as u32),
            z: f32::from_bits(z as u32),
        },
        heading: f32::from_bits(heading as u32),
    };
    if decoded.id == 0
        || decoded.model == 0
        || !finite_vec3(&decoded.position)
        || !decoded.heading.is_finite()
    {
        return Err(malformed("invalid dummy spawn packet field"));
    }
    Ok(decoded)
}

/// Encode a deletion for exactly one worker request serial as `D2` plus eight
/// lowercase hexadecimal digits.  A stale request therefore cannot delete a
/// newer dummy or cancel an unrelated pending spawn.
pub fn encode_dummy_delete_packet(packet: &DummyDeletePacket) -> CodecResult<String> {
    if packet.id == 0 {
        return Err(malformed("dummy delete serial must be nonzero"));
    }
    let mut output = String::with_capacity(DUMMY_DELETE_PACKET_SIZE);
    output.push_str("D2");
    append_hex(&mut output, packet.id as u64, 8);
    Ok(output)
}

pub fn decode_dummy_delete_packet<T: AsRef<[u8]>>(text: T) -> CodecResult<DummyDeletePacket> {
    let text = text.as_ref();
    if text.len() != DUMMY_DELETE_PACKET_SIZE || text[0] != b'D' || text[1] != b'2' {
        return Err(malformed(
            "dummy delete packet must be exactly 10 bytes with D2 magic",
        ));
    }
    let id = read_hex(text, 2, 8)
        .ok_or_else(|| malformed("malformed lowercase hex in dummy delete packet"))?;
    if id == 0 || id > u64::from(u32::MAX) {
        return Err(malformed("invalid dummy delete serial"));
    }
    Ok(DummyDeletePacket { id: id as u32 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn float_from_bits(bits: u32) -> f32 {
        f32::from_bits(bits)
    }

    fn exact_packet() -> PosePacket {
        PosePacket {
            generation: 1,
            handle_lo: 0x0123456789abcdef,
            handle_hi: 0xfedcba9876543210,
            rows: vec![PoseRow {
                bone: 0x000a,
                rotation: Quat {
                    x: float_from_bits(0x3f800000),
                    y: float_from_bits(0xc0000000),
                    z: float_from_bits(0x80000000),
                    w: float_from_bits(0x3f000000),
                },
            }],
        }
    }

    fn expect_invalid<T>(result: CodecResult<T>) -> String {
        match result {
            Err(error) => error.message,
            Ok(_) => panic!("expected codec error, got success"),
        }
    }

    fn replace(text: &str, offset: usize, length: usize, replacement: &str) -> String {
        let mut bytes = text.as_bytes().to_vec();
        bytes.splice(
            offset..offset + length,
            replacement.as_bytes().iter().copied(),
        );
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn pose_encoding_is_exact_and_float_bits_round_trip() {
        let packet = exact_packet();
        let encoded = encode_pose_packet(&packet).unwrap();
        let expected = concat!(
            "G1",
            "00000001",
            "0123456789abcdef",
            "fedcba9876543210",
            "0001",
            "000a",
            "3f800000",
            "c0000000",
            "80000000",
            "3f000000"
        );
        assert_eq!(encoded, expected);
        assert_eq!(encoded.len(), 82);
        let decoded = decode_pose_packet(&encoded).unwrap();
        assert_eq!(decoded.generation, packet.generation);
        assert_eq!(decoded.handle_lo, packet.handle_lo);
        assert_eq!(decoded.handle_hi, packet.handle_hi);
        assert_eq!(decoded.rows.len(), 1);
        assert_eq!(decoded.rows[0].bone, 0x000a);
        assert_eq!(decoded.rows[0].rotation.x.to_bits(), 0x3f800000);
        assert_eq!(decoded.rows[0].rotation.y.to_bits(), 0xc0000000);
        assert_eq!(decoded.rows[0].rotation.z.to_bits(), 0x80000000);
        assert_eq!(decoded.rows[0].rotation.w.to_bits(), 0x3f000000);
        assert_eq!(encode_pose_packet(&decoded).unwrap(), encoded);

        let bit_packet = PosePacket {
            generation: 0x89abcdef,
            handle_lo: 0x8000000000000001,
            handle_hi: u64::MAX,
            rows: vec![
                PoseRow {
                    bone: 0,
                    rotation: Quat {
                        x: float_from_bits(0x80000000),
                        y: float_from_bits(0x00000001),
                        z: float_from_bits(0x80000001),
                        w: float_from_bits(0x7f7fffff),
                    },
                },
                PoseRow {
                    bone: u16::MAX,
                    rotation: Quat {
                        x: float_from_bits(0xff7fffff),
                        y: float_from_bits(0xbf800000),
                        z: float_from_bits(0x00000000),
                        w: float_from_bits(0x3f800000),
                    },
                },
            ],
        };
        let bit_encoded = encode_pose_packet(&bit_packet).unwrap();
        let bit_decoded = decode_pose_packet(bit_encoded.as_bytes()).unwrap();
        assert_eq!(bit_decoded.generation, bit_packet.generation);
        assert_eq!(bit_decoded.handle_lo, bit_packet.handle_lo);
        assert_eq!(bit_decoded.handle_hi, bit_packet.handle_hi);
        for (actual, expected) in bit_decoded.rows.iter().zip(&bit_packet.rows) {
            assert_eq!(actual.bone, expected.bone);
            assert_eq!(actual.rotation.x.to_bits(), expected.rotation.x.to_bits());
            assert_eq!(actual.rotation.y.to_bits(), expected.rotation.y.to_bits());
            assert_eq!(actual.rotation.z.to_bits(), expected.rotation.z.to_bits());
            assert_eq!(actual.rotation.w.to_bits(), expected.rotation.w.to_bits());
        }

        let empty = PosePacket {
            generation: 0,
            handle_lo: 1,
            handle_hi: 2,
            rows: Vec::new(),
        };
        let empty_encoded = encode_pose_packet(&empty).unwrap();
        assert_eq!(empty_encoded.len(), 46);
        let empty_decoded = decode_pose_packet(empty_encoded).unwrap();
        assert_eq!(empty_decoded.generation, 0);
        assert!(empty_decoded.rows.is_empty());
    }

    #[test]
    fn pose_row_limit_and_packet_size_are_enforced() {
        let mut packet = PosePacket {
            generation: u32::MAX,
            handle_lo: 1,
            handle_hi: 0x8000000000000000,
            rows: Vec::with_capacity(101),
        };
        for index in 0..101_u32 {
            packet.rows.push(PoseRow {
                bone: index as u16,
                rotation: Quat {
                    x: index as f32,
                    y: -(index as f32),
                    z: 0.5,
                    w: -0.0,
                },
            });
        }
        let encoded = encode_pose_packet(&packet).unwrap();
        assert_eq!(encoded.len(), 3682);
        assert!(encoded.len() <= 4096);
        let decoded = decode_pose_packet(&encoded).unwrap();
        assert_eq!(decoded.rows.len(), 101);
        for (actual, expected) in decoded.rows.iter().zip(&packet.rows) {
            assert_eq!(actual.bone, expected.bone);
            assert_eq!(actual.rotation.x.to_bits(), expected.rotation.x.to_bits());
            assert_eq!(actual.rotation.y.to_bits(), expected.rotation.y.to_bits());
            assert_eq!(actual.rotation.z.to_bits(), expected.rotation.z.to_bits());
            assert_eq!(actual.rotation.w.to_bits(), expected.rotation.w.to_bits());
        }
        packet.rows.push(PoseRow {
            bone: 101,
            rotation: Quat {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            },
        });
        assert_eq!(
            expect_invalid(encode_pose_packet(&packet)),
            "pose packet exceeds 101 rows"
        );
        assert_eq!(
            expect_invalid(decode_pose_packet(vec![b'0'; 4097])),
            "pose packet exceeds 4096 bytes"
        );
    }

    #[test]
    fn malformed_pose_packets_are_rejected() {
        let valid = encode_pose_packet(&exact_packet()).unwrap();
        for text in [
            String::new(),
            "G1".to_string(),
            valid[..45].to_string(),
            valid[..81].to_string(),
            format!("{}0", valid),
            format!("{}\0", valid),
        ] {
            assert!(decode_pose_packet(text).is_err());
        }
        let mut bad = valid.clone();
        bad.replace_range(0..1, "X");
        assert_eq!(
            expect_invalid(decode_pose_packet(bad)),
            "bad pose packet magic"
        );
        let bad = replace(&valid, 10, 1, "A");
        assert_eq!(
            expect_invalid(decode_pose_packet(bad)),
            "malformed lowercase hex in pose header"
        );
        let bad = replace(&valid, 10, 1, "g");
        assert!(decode_pose_packet(bad).is_err());
        let bad = replace(&valid, 50, 1, "A");
        assert_eq!(
            expect_invalid(decode_pose_packet(bad)),
            "malformed lowercase hex in pose row"
        );
        let bad = replace(&valid, 42, 4, "0000");
        assert_eq!(
            expect_invalid(decode_pose_packet(bad)),
            "pose packet length does not match its row count"
        );
        let bad = replace(&valid, 42, 4, "0002");
        assert!(decode_pose_packet(bad).is_err());
        let bad = replace(&valid[..46], 42, 4, "0066");
        assert_eq!(
            expect_invalid(decode_pose_packet(bad)),
            "pose packet exceeds 101 rows"
        );

        let mut zero_handle = valid.clone();
        zero_handle.replace_range(10..26, "0000000000000000");
        zero_handle.replace_range(26..42, "0000000000000000");
        assert_eq!(
            expect_invalid(decode_pose_packet(zero_handle)),
            "pose packet handle must be nonzero"
        );
        let zero_low = replace(&valid, 10, 16, "0000000000000000");
        let decoded = decode_pose_packet(zero_low).unwrap();
        assert_eq!(decoded.handle_lo, 0);
        assert_eq!(decoded.handle_hi, 0xfedcba9876543210);
        let zero_high = replace(&valid, 26, 16, "0000000000000000");
        let decoded = decode_pose_packet(zero_high).unwrap();
        assert_eq!(decoded.handle_lo, 0x0123456789abcdef);
        assert_eq!(decoded.handle_hi, 0);

        let infinite = replace(&valid, 50, 8, "7f800000");
        assert_eq!(
            expect_invalid(decode_pose_packet(infinite)),
            "pose packet quaternion is non-finite"
        );
        let nan = replace(&valid, 74, 8, "7fc00000");
        assert!(decode_pose_packet(nan).is_err());

        let mut packet = exact_packet();
        packet.handle_lo = 0;
        packet.handle_hi = 0;
        assert_eq!(
            expect_invalid(encode_pose_packet(&packet)),
            "pose packet handle must be nonzero"
        );
        for component in 0..4 {
            let mut packet = exact_packet();
            let rotation = &mut packet.rows[0].rotation;
            match component {
                0 => rotation.x = f32::INFINITY,
                1 => rotation.y = f32::NAN,
                2 => rotation.z = f32::INFINITY,
                _ => rotation.w = f32::NAN,
            }
            assert_eq!(
                expect_invalid(encode_pose_packet(&packet)),
                "pose packet quaternion is non-finite"
            );
        }
    }

    #[test]
    fn clear_packets_match_the_wire_format() {
        assert_eq!(encode_clear_packet(0x89abcdef), "C189abcdef");
        assert_eq!(encode_clear_packet(0), "C100000000");
        assert_eq!(decode_clear_packet("C189abcdef").unwrap(), 0x89abcdef);
        assert_eq!(decode_clear_packet("C100000000").unwrap(), 0);
        assert_eq!(decode_clear_packet("C1ffffffff").unwrap(), u32::MAX);
        for text in [
            "",
            "C189abcde",
            "C189abcdef0",
            "X189abcdef",
            "C1ABCDEF01",
            "C1gggggggg",
        ] {
            assert!(decode_clear_packet(text).is_err());
        }
        let mut embedded_nul = encode_clear_packet(0x89abcdef).into_bytes();
        embedded_nul[5] = 0;
        assert!(decode_clear_packet(embedded_nul).is_err());
    }

    #[test]
    fn dummy_spawn_packets_are_exact_and_validated() {
        let packet = DummySpawnPacket {
            id: 0x1234abcd,
            model: 0x0123456789abcdef,
            position: Vec3 {
                x: 1.0,
                y: -2.0,
                z: 0.5,
            },
            heading: -0.0,
        };
        let encoded = encode_dummy_spawn_packet(&packet).unwrap();
        let expected = concat!(
            "D1",
            "1234abcd",
            "0123456789abcdef",
            "3f800000",
            "c0000000",
            "3f000000",
            "80000000"
        );
        assert_eq!(encoded, expected);
        assert_eq!(encoded.len(), 58);
        let decoded = decode_dummy_spawn_packet(&encoded).unwrap();
        assert_eq!(decoded.id, packet.id);
        assert_eq!(decoded.model, packet.model);
        assert_eq!(decoded.position.x.to_bits(), 0x3f800000);
        assert_eq!(decoded.position.y.to_bits(), 0xc0000000);
        assert_eq!(decoded.position.z.to_bits(), 0x3f000000);
        assert_eq!(decoded.heading.to_bits(), 0x80000000);

        for text in [
            String::new(),
            encoded[..57].to_string(),
            format!("{}0", encoded),
            format!("X1{}", &encoded[2..]),
            replace(&encoded, 10, 1, "A"),
            replace(&encoded, 2, 8, "00000000"),
            replace(&encoded, 10, 16, "0000000000000000"),
            replace(&encoded, 26, 8, "7fc00000"),
        ] {
            assert!(decode_dummy_spawn_packet(text).is_err());
        }
        let mut invalid = packet;
        invalid.id = 0;
        assert_eq!(
            expect_invalid(encode_dummy_spawn_packet(&invalid)),
            "invalid dummy spawn packet field"
        );
        invalid = packet;
        invalid.model = 0;
        assert!(encode_dummy_spawn_packet(&invalid).is_err());
        invalid = packet;
        invalid.position.x = f32::NAN;
        assert!(encode_dummy_spawn_packet(&invalid).is_err());
        invalid = packet;
        invalid.heading = f32::INFINITY;
        assert!(encode_dummy_spawn_packet(&invalid).is_err());
    }

    #[test]
    fn dummy_delete_packets_are_serial_scoped_and_validated() {
        let packet = DummyDeletePacket { id: 0x1234abcd };
        let encoded = encode_dummy_delete_packet(&packet).unwrap();
        assert_eq!(encoded, "D21234abcd");
        assert_eq!(decode_dummy_delete_packet(&encoded).unwrap(), packet);
        assert_ne!(
            decode_dummy_delete_packet("D200000001").unwrap().id,
            decode_dummy_delete_packet("D200000002").unwrap().id,
            "one serial must not alias another"
        );
        for text in [
            "",
            "D1",
            "D1234abcd",
            "D21234abc",
            "D21234abcd0",
            "D21234abA",
            "D200000000",
        ] {
            assert!(
                decode_dummy_delete_packet(text).is_err(),
                "accepted {text:?}"
            );
        }
        assert!(encode_dummy_delete_packet(&DummyDeletePacket { id: 0 }).is_err());
    }

    #[test]
    fn decoders_handle_arbitrary_bytes_and_all_short_prefixes() {
        let valid = encode_pose_packet(&exact_packet()).unwrap();
        for length in 0..valid.len() {
            assert!(decode_pose_packet(&valid.as_bytes()[..length]).is_err());
        }
        let mut non_utf8 = valid.into_bytes();
        non_utf8[10] = 0xff;
        assert!(decode_pose_packet(non_utf8).is_err());
        assert!(decode_dummy_spawn_packet([0xff_u8; 58]).is_err());
        assert!(decode_dummy_delete_packet([0xff_u8; 10]).is_err());
        assert!(decode_clear_packet([0xff_u8; 10]).is_err());
    }
}
