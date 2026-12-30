from __future__ import annotations

import hashlib
import math
import os
from pathlib import Path
import struct
import sys
import tempfile
import unittest

WORK = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(WORK / "tools"))

from extract_resources import PEError, PEImage, extract_resources
from gunfu_resources import (
    FormatError,
    Gfh1,
    Gfu5,
    decode_fixed_bytes,
    parse_gfh1,
    parse_gfu5,
    parse_pair,
)


RESOURCES = WORK / "resources"
SOURCE = Path(os.environ.get("GUNFU_SOURCE_ASI") or (WORK / "GunFu.asi"))
GFU5_SHA256 = "fd4305c148109f39a22bba0cbc06c4a9a7f7e661c6002496d455ae522c175167"
GFH1_SHA256 = "c00f16abd95f56ea570187cdc1cd5a5f91de95fbd9ebfdf48cb6f176a0ceb127"
SOURCE_SHA256 = "c00e89585d4223ca27311755e0f1ceb7ec4ee1d99bbd8e0fe9510a9e46506877"
BONE_ID = 0x11223344


def fixed(text: str, size: int = 16) -> bytes:
    raw = text.encode("ascii")
    assert len(raw) <= size
    return raw + bytes(size - len(raw))


def pose(frames: int, bones: int, seed: int) -> bytes:
    positions = bytearray()
    rotations = bytearray()
    for frame in range(frames):
        positions += struct.pack(
            "<3f", float(seed + frame), float(seed + frame) + 0.5, float(-seed - frame)
        )
        for bone in range(bones):
            rotations += struct.pack(
                "<4h", seed + frame + bone, 0, 0, 32767
            )
    return bytes(positions + rotations)


def controls(frames: int, seed: int) -> bytes:
    result = bytearray()
    for frame in range(frames):
        result += struct.pack(
            "<8f",
            float(seed + frame),
            float(seed + frame + 1),
            float(seed + frame + 2),
            float(seed + frame + 3),
            0.0,
            0.0,
            0.0,
            1.0,
        )
    return bytes(result)


def scalars(frames: int, seed: int) -> bytes:
    return b"".join(
        struct.pack("<2f", float(seed + frame), float(seed + frame + 1))
        for frame in range(frames)
    )


def shot(time: float, bone: int, kind: int) -> bytes:
    return struct.pack("<fIi", time, bone, kind)


def make_gfu5() -> bytes:
    out = bytearray(struct.pack("<4sIII", b"GFU5", 1, 1, 2))
    out += struct.pack("<I", BONE_ID)
    clip_offset = len(out)
    assert clip_offset == 20
    out += fixed("clip") + fixed("Clip")
    out += struct.pack("<II", 0x20, 0x24)
    out += struct.pack("<I", 1)  # orientation
    out += struct.pack("<I", 2)  # base frame count
    out += struct.pack("<ff", 1.5, 2.5)  # duration, placement
    out += struct.pack("<I", 1)  # active shot count
    out += shot(0.75, 0xABC, 1)
    for slot in range(1, 6):
        # Unused slots are retained and are not over-validated by the parser.
        out += shot(10.0 + slot, 0x1000 + slot, slot)
    assert len(out) == clip_offset + 0x84
    out += pose(2, 1, 10)  # player base
    out += pose(2, 1, 20)  # target base
    out += controls(2, 30)  # base control
    out += pose(2, 1, 40)  # player shot
    out += pose(2, 1, 50)  # target shot
    out += controls(2, 60)  # shot control
    assert len(out) == 440
    return bytes(out)


def make_gfh1() -> bytes:
    out = bytearray(struct.pack("<4sIIIf", b"GFH1", 1, 5, 2, 0.95))
    out += struct.pack("<I", BONE_ID)
    for index in range(5):
        frames = 2 + index
        shot_count = 2 if index == 1 else 0
        out += fixed(f"hold{index}")
        out += struct.pack("<I", frames)
        out += struct.pack("<f", 1.0 + index)
        out += struct.pack("<I", shot_count)
        out += shot(0.25 + index, 0x100 + index, 0)
        out += shot(0.75 + index, 0x200 + index, 1)
        out += pose(frames, 1, 100 + index * 10)
        out += pose(frames, 1, 200 + index * 10)
        out += controls(frames, 300 + index * 10)
        out += scalars(frames, 400 + index * 10)
    for index in range(2):
        count_a = 2 + index
        count_b = 2 + index * 2
        out += struct.pack("<II", count_a, count_b)
        out += b"".join(struct.pack("<f", -1.0 + 0.25 * i) for i in range(count_a))
        out += b"".join(struct.pack("<f", -0.5 + 0.5 * i) for i in range(count_b))
        out += pose(2, 1, 500 + index * 100)
        out += pose(2, 1, 600 + index * 100)
        out += pose(count_a * count_b, 1, 700 + index * 100)
        out += controls(1, 800 + index * 100)
    return bytes(out)


def replace_u32(data: bytes, offset: int, value: int) -> bytes:
    result = bytearray(data)
    struct.pack_into("<I", result, offset, value)
    return bytes(result)


class SyntheticGfu5Tests(unittest.TestCase):
    def setUp(self) -> None:
        self.data = make_gfu5()
        self.parsed = parse_gfu5(self.data)

    def test_exact_layout_and_field_order(self) -> None:
        resource = self.parsed
        self.assertIsInstance(resource, Gfu5)
        self.assertEqual(resource.bone_ids, (BONE_ID,))
        self.assertEqual(resource.phase_frame_count, 2)
        self.assertEqual(resource.trailing, b"")
        self.assertEqual(len(resource.clips), 1)
        clip = resource.clips[0]
        self.assertEqual(clip.offset, 20)
        self.assertEqual(clip.identifier, fixed("clip"))
        self.assertEqual(clip.display_name, fixed("Clip", 16) + struct.pack("<II", 0x20, 0x24))
        self.assertEqual(len(clip.display_name), 24)
        self.assertEqual(clip.display_name_text, "Clip")
        self.assertEqual(clip.orientation, 1)
        self.assertEqual(clip.frame_count, 2)
        self.assertEqual(clip.duration, 1.5)
        self.assertEqual(clip.placement, 2.5)
        self.assertEqual(clip.shot_count, 1)
        self.assertEqual(len(clip.shot_slots), 6)
        self.assertEqual(len(clip.shots), 1)
        self.assertEqual(clip.shots[0].bone_hash, 0xABC)
        self.assertEqual(clip.shots[0].shot_type, 1)
        self.assertEqual(clip.shot_slots[5].bone_hash, 0x1005)

        self.assertEqual(clip.player_base.offset, 152)
        self.assertEqual(clip.target_base.offset, 192)
        self.assertEqual(clip.base_control.offset, 232)
        self.assertEqual(clip.player_shots[0].offset, 296)
        self.assertEqual(clip.target_shots[0].offset, 336)
        self.assertEqual(clip.shot_controls[0].offset, 376)
        self.assertEqual(clip.shot_controls[0].offset + 64, len(self.data))
        self.assertEqual(clip.player_base.position(1), (11.0, 11.5, -11.0))
        self.assertEqual(clip.target_base.position(0), (20.0, 20.5, -20.0))
        self.assertEqual(clip.player_shots[0].position(0), (40.0, 40.5, -40.0))
        self.assertEqual(clip.target_shots[0].position(0), (50.0, 50.5, -50.0))
        self.assertEqual(clip.base_control.get(1).values, (31.0, 32.0, 33.0, 34.0))
        self.assertEqual(clip.shot_controls[0].get(0).values, (60.0, 61.0, 62.0, 63.0))

    def test_rotation_decoding_and_indices(self) -> None:
        track = self.parsed.clips[0].player_base
        self.assertEqual(track.rotation(0, 0), (10, 0, 0, 32767))
        quaternion = track.unit_quaternion(0, 0)
        self.assertAlmostEqual(math.sqrt(sum(value * value for value in quaternion)), 1.0)
        self.assertGreater(quaternion[0], 0.0)
        self.assertGreater(quaternion[3], 0.0)
        position, rotations = track.frame(0)
        self.assertEqual(position, (10.0, 10.5, -10.0))
        self.assertEqual(len(rotations), 1)
        with self.assertRaises(IndexError):
            track.position(2)
        with self.assertRaises(IndexError):
            track.rotation(0, 1)
        with self.assertRaises(IndexError):
            track.position(-1)

    def test_zero_quaternion_is_rejected_only_when_normalized(self) -> None:
        clip = self.parsed.clips[0]
        data = bytearray(self.data)
        data[clip.player_base.rotations_offset:clip.player_base.rotations_offset + 8] = bytes(8)
        parsed = parse_gfu5(data)
        self.assertEqual(parsed.clips[0].player_base.rotation(0, 0), (0, 0, 0, 0))
        with self.assertRaises(ValueError):
            parsed.clips[0].player_base.unit_quaternion(0, 0)

    def test_count_validation(self) -> None:
        cases = {
            "bones zero": (4, 0),
            "bones large": (4, 129),
            "clips zero": (8, 0),
            "clips large": (8, 33),
            "phase frames low": (12, 1),
            "phase frames high": (12, 301),
            "orientation": (60, 2),
            "base frames low": (64, 1),
            "base frames high": (64, 1001),
            "shots zero": (76, 0),
            "shots high": (76, 7),
        }
        for name, (offset, value) in cases.items():
            with self.subTest(name=name):
                with self.assertRaises(FormatError):
                    parse_gfu5(replace_u32(self.data, offset, value))

    def test_bad_magic_truncation_and_trailing(self) -> None:
        with self.assertRaises(FormatError):
            parse_gfu5(b"NOPE" + self.data[4:])
        for cut in (0, 1, 15, 16, 19, 20, 151, 152, 191, 439):
            with self.subTest(cut=cut):
                with self.assertRaises(FormatError):
                    parse_gfu5(self.data[:cut])
        with self.assertRaises(FormatError):
            parse_gfu5(self.data + b"junk")
        parsed = parse_gfu5(self.data + b"junk", allow_trailing=True)
        self.assertEqual(parsed.trailing, b"junk")

    def test_parser_takes_an_immutable_snapshot(self) -> None:
        data = bytearray(self.data)
        parsed = parse_gfu5(data)
        data[152:156] = struct.pack("<f", 999.0)
        self.assertEqual(parsed.clips[0].player_base.position(0)[0], 10.0)

    def test_fixed_bytes_use_first_nul_without_reading_past_field(self) -> None:
        self.assertEqual(decode_fixed_bytes(b"abc\0def"), "abc")
        self.assertEqual(decode_fixed_bytes(b"x" * 16), "x" * 16)


class SyntheticGfh1Tests(unittest.TestCase):
    def setUp(self) -> None:
        self.data = make_gfh1()
        self.parsed = parse_gfh1(self.data, expected_bone_ids=(BONE_ID,))

    def test_exact_hold_layout_and_variable_records(self) -> None:
        resource = self.parsed
        self.assertIsInstance(resource, Gfh1)
        self.assertEqual(resource.bone_ids, (BONE_ID,))
        self.assertEqual(resource.transition_frame_count, 2)
        self.assertAlmostEqual(resource.placement, 0.95, places=6)
        self.assertEqual(len(resource.holds), 5)
        self.assertEqual([hold.frame_count for hold in resource.holds], [2, 3, 4, 5, 6])
        self.assertEqual([hold.shot_count for hold in resource.holds], [0, 2, 0, 0, 0])
        first = resource.holds[0]
        self.assertEqual(first.offset, 24)
        self.assertEqual(first.player.offset, 76)
        self.assertEqual(first.target.offset, 116)
        self.assertEqual(first.control.offset, 156)
        self.assertEqual(first.scalars.offset, 220)
        self.assertEqual(resource.holds[1].offset, 236)
        self.assertEqual(first.player.position(1), (101.0, 101.5, -101.0))
        self.assertEqual(first.target.position(0), (200.0, 200.5, -200.0))
        self.assertEqual(first.control.get(0).values, (300.0, 301.0, 302.0, 303.0))
        self.assertEqual(first.scalars.get(1), (401.0, 402.0))
        second = resource.holds[1]
        self.assertEqual([item.time for item in second.shots], [1.25, 1.75])
        self.assertEqual([item.bone_hash for item in second.shots], [0x101, 0x201])
        self.assertEqual([item.shot_type for item in second.shots], [0, 1])
        self.assertEqual(len(second.shot_slots), 2)

    def test_grid_layout_axis_values_and_row_major_index(self) -> None:
        grids = self.parsed.grids
        self.assertEqual(len(grids), 2)
        self.assertEqual([(grid.count_a, grid.count_b) for grid in grids], [(2, 2), (3, 4)])
        first, second = grids
        self.assertEqual(first.player.frame_count, 2)
        self.assertEqual(first.target.frame_count, 2)
        self.assertEqual(first.grid.frame_count, 4)
        self.assertEqual(second.grid.frame_count, 12)
        self.assertEqual(first.axis_a, (-1.0, -0.75))
        self.assertEqual(first.axis_b, (-0.5, 0.0))
        self.assertEqual(first.grid_index(0, 0), 0)
        self.assertEqual(first.grid_index(1, 0), 1)
        self.assertEqual(first.grid_index(0, 1), 2)
        self.assertEqual(first.grid_index(1, 1), 3)
        self.assertEqual(second.grid_index(2, 3), 11)
        self.assertEqual(first.grid.position(3)[0], 703.0)
        self.assertEqual(second.grid.position(11)[0], 811.0)
        self.assertEqual(first.control.values, (800.0, 801.0, 802.0, 803.0))
        self.assertEqual(first.control.unit_quaternion(), (0.0, 0.0, 0.0, 1.0))
        self.assertEqual(second.control.offset + 32, len(self.data))
        with self.assertRaises(IndexError):
            second.grid_index(3, 0)

    def test_cross_resource_bone_table_is_enforced(self) -> None:
        with self.assertRaises(FormatError):
            parse_gfh1(self.data, expected_bone_ids=(BONE_ID + 1,))
        clips = parse_gfu5(make_gfu5())
        pair = parse_pair(make_gfu5(), self.data)
        self.assertEqual(pair[0].bone_ids, pair[1].bone_ids)
        self.assertEqual(clips.bone_ids, (BONE_ID,))

    def test_count_validation(self) -> None:
        cases = {
            "bones zero": (4, 0),
            "bones large": (4, 129),
            "hold count low": (8, 4),
            "hold count high": (8, 6),
            "transition frames low": (12, 1),
            "transition frames high": (12, 1001),
            "hold frames low": (40, 1),
            "hold frames high": (40, 1001),
            "hold shots high": (48, 3),
        }
        for name, (offset, value) in cases.items():
            with self.subTest(name=name):
                with self.assertRaises(FormatError):
                    parse_gfh1(replace_u32(self.data, offset, value))
        for grid in self.parsed.grids:
            for relative in (0, 4):
                for value in (0, 1, 101):
                    with self.subTest(grid=grid.offset, relative=relative, value=value):
                        with self.assertRaises(FormatError):
                            parse_gfh1(replace_u32(self.data, grid.offset + relative, value))

    def test_bad_magic_truncation_and_trailing(self) -> None:
        with self.assertRaises(FormatError):
            parse_gfh1(b"NOPE" + self.data[4:])
        for cut in (0, 1, 19, 20, 23, 24, 75, 76, len(self.data) - 1):
            with self.subTest(cut=cut):
                with self.assertRaises(FormatError):
                    parse_gfh1(self.data[:cut])
        with self.assertRaises(FormatError):
            parse_gfh1(self.data + b"junk")


@unittest.skipUnless(
    (RESOURCES / "GUNFU_CLIPS.gfu5").exists() and (RESOURCES / "GUNFU_HOLDS.gfh1").exists(),
    "run extract_resources.py first",
)
class ActualResourceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.gfu5_bytes = (RESOURCES / "GUNFU_CLIPS.gfu5").read_bytes()
        cls.gfh1_bytes = (RESOURCES / "GUNFU_HOLDS.gfh1").read_bytes()
        cls.gfu5 = parse_gfu5(cls.gfu5_bytes)
        cls.gfh1 = parse_gfh1(cls.gfh1_bytes, expected_bone_ids=cls.gfu5.bone_ids)

    def test_actual_gfu5(self) -> None:
        resource = self.gfu5
        self.assertEqual(len(self.gfu5_bytes), 960808)
        self.assertEqual(hashlib.sha256(self.gfu5_bytes).hexdigest(), GFU5_SHA256)
        self.assertEqual(resource.bone_count, 101)
        self.assertEqual(resource.phase_frame_count, 48)
        self.assertEqual(resource.trailing, b"")
        self.assertEqual(
            [clip.identifier_text for clip in resource.clips],
            ["head_off", "over_the_hip", "leg_and_head", "behind_you", "on_your_knees"],
        )
        self.assertEqual([clip.frame_count for clip in resource.clips], [34, 64, 64, 70, 54])
        self.assertEqual([clip.shot_count for clip in resource.clips], [1, 1, 2, 1, 1])
        self.assertEqual([clip.orientation for clip in resource.clips], [0, 0, 0, 0, 1])
        first = resource.clips[0]
        self.assertAlmostEqual(first.duration, 1.1, places=6)
        self.assertAlmostEqual(first.placement, 1.42087996, places=6)
        position = first.player_base.position(0)
        self.assertAlmostEqual(position[0], 0.0000669705, places=9)
        self.assertAlmostEqual(position[1], 0.01188738, places=8)
        self.assertAlmostEqual(position[2], 0.01060939, places=8)
        self.assertEqual(first.player_base.rotation(0, 0), (-500, -549, -10433, 31053))
        unit = first.player_base.unit_quaternion(0, 0)
        self.assertAlmostEqual(math.sqrt(sum(value * value for value in unit)), 1.0, places=6)
        self.assertEqual(first.base_control.get(0).values[0], 0.0)
        self.assertAlmostEqual(first.base_control.get(0).values[1], 0.79593116, places=7)
        third = resource.clips[2]
        self.assertEqual([shot.shot_type for shot in third.shots], [0, 1])
        self.assertEqual([shot.bone_hash for shot in third.shots], [0x364E7F26, 0x34C53E77])
        self.assertAlmostEqual(third.shots[0].time, 0.74, places=6)
        self.assertAlmostEqual(third.shots[1].time, 1.52, places=6)
        last = resource.clips[-1]
        self.assertEqual(last.shot_controls[-1].offset + len(last.shot_controls[-1].records), len(self.gfu5_bytes))

    def test_actual_gfh1(self) -> None:
        resource = self.gfh1
        self.assertEqual(len(self.gfh1_bytes), 953092)
        self.assertEqual(hashlib.sha256(self.gfh1_bytes).hexdigest(), GFH1_SHA256)
        self.assertEqual(resource.bone_ids, self.gfu5.bone_ids)
        self.assertEqual(resource.transition_frame_count, 120)
        self.assertAlmostEqual(resource.placement, 0.95, places=6)
        self.assertEqual(
            [hold.name_text for hold in resource.holds],
            ["throw", "execute_s", "down", "execute_g", "up"],
        )
        self.assertEqual([hold.frame_count for hold in resource.holds], [50, 30, 42, 34, 30])
        self.assertEqual([hold.shot_count for hold in resource.holds], [0, 2, 0, 2, 0])
        first = resource.holds[0]
        position = first.player.position(0)
        self.assertAlmostEqual(position[0], -4.438429e-16, places=20)
        self.assertAlmostEqual(position[1], 1.1941165e-7, places=13)
        self.assertAlmostEqual(position[2], -0.03, places=7)
        self.assertEqual(first.player.rotation(0, 0), (0, 0, 0, 32767))
        self.assertEqual(first.player.unit_quaternion(0, 0), (0.0, 0.0, 0.0, 1.0))
        self.assertEqual(first.scalars.get(0), (0.0, 0.0))
        second = resource.holds[1]
        self.assertEqual([shot.shot_type for shot in second.shots], [0, 1])
        self.assertEqual([shot.bone_hash for shot in second.shots], [0xA54D1D66, 0x34C53E77])
        self.assertAlmostEqual(second.shots[0].time, 0.44, places=6)
        self.assertAlmostEqual(second.shots[1].time, 0.72, places=6)
        self.assertEqual([(grid.count_a, grid.count_b) for grid in resource.grids], [(25, 7), (25, 5)])
        self.assertEqual([grid.grid.frame_count for grid in resource.grids], [175, 125])
        grid = resource.grids[0]
        self.assertAlmostEqual(grid.axis_a[0], -4.1887903, places=6)
        self.assertAlmostEqual(grid.axis_a[16], 0.0, places=6)
        self.assertAlmostEqual(grid.axis_b[0], -1.3089969, places=6)
        self.assertEqual(grid.grid_index(1, 1), 26)
        self.assertEqual(grid.control.values[0], 1.0)
        self.assertAlmostEqual(grid.control.values[1], 1.1210276, places=6)
        self.assertEqual(resource.grids[-1].control.offset + 32, len(self.gfh1_bytes))


@unittest.skipUnless(SOURCE.is_file(), "set GUNFU_SOURCE_ASI to the original inspection ASI")
class ExtractorTests(unittest.TestCase):
    def test_read_only_extraction_and_source_hash(self) -> None:
        before = hashlib.sha256(SOURCE.read_bytes()).hexdigest()
        self.assertEqual(before, SOURCE_SHA256)
        with tempfile.TemporaryDirectory(prefix="gunfu-resource-test-") as temporary:
            output = Path(temporary)
            manifest = extract_resources(SOURCE, output)
            self.assertEqual(manifest["source_sha256"], SOURCE_SHA256)
            clips = (output / "GUNFU_CLIPS.gfu5").read_bytes()
            holds = (output / "GUNFU_HOLDS.gfh1").read_bytes()
            self.assertEqual(hashlib.sha256(clips).hexdigest(), GFU5_SHA256)
            self.assertEqual(hashlib.sha256(holds).hexdigest(), GFH1_SHA256)
            self.assertTrue((output / "manifest.json").is_file())
            resources = manifest["resources"]
            self.assertEqual(resources["GUNFU_CLIPS"]["file_offset"], 0x5C900)
            self.assertEqual(resources["GUNFU_HOLDS"]["file_offset"], 0x147228)
        after = hashlib.sha256(SOURCE.read_bytes()).hexdigest()
        self.assertEqual(after, before)

    def test_pe_parser_rejects_non_pe(self) -> None:
        with self.assertRaises(PEError):
            PEImage(b"not a PE file")

    def test_actual_resource_directory_metadata(self) -> None:
        image = PEImage(SOURCE.read_bytes())
        resources = {
            resource.name_key[1]: resource
            for resource in image.resources()
            if resource.type_key == ("id", 10)
        }
        self.assertEqual(resources["GUNFU_CLIPS"].language, 1033)
        self.assertEqual(resources["GUNFU_CLIPS"].rva, 0x77100)
        self.assertEqual(resources["GUNFU_HOLDS"].rva, 0x161A28)


if __name__ == "__main__":
    unittest.main()
