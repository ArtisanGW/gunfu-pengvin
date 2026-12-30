#!/usr/bin/env python3
"""Safe, read-only parsers for Gun Fu v1.0.4 GFU5 and GFH1 resources.

The parsers implement the packed little-endian disk formats; they do not use or
reproduce the original loader's in-memory pointer structures.  Large animation
arrays are retained as memoryview slices and decoded only when requested.

This module never loads or executes a PE image. See docs/RESOURCE-FORMAT.md for
the binary layout, validation rules, and the few semantics that remain uncertain.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import math
import operator
from pathlib import Path
import struct
from typing import Iterator, Sequence


GFU5_MAGIC = b"GFU5"
GFH1_MAGIC = b"GFH1"
GFU5_HEADER_SIZE = 16
GFU5_CLIP_HEADER_SIZE = 0x84
GFH1_HEADER_SIZE = 20
GFH1_HOLD_HEADER_SIZE = 0x34
GFH1_GRID_COUNT = 2
GFH1_HOLD_COUNT = 5
POSITION_SIZE = 12
ROTATION_SIZE = 8
CONTROL_SIZE = 32
SCALAR_PAIR_SIZE = 8
SHOT_SIZE = 12


class FormatError(ValueError):
    """A resource is malformed or inconsistent with its cross-resource contract."""

    def __init__(self, message: str, offset: int | None = None):
        self.offset = offset
        self.message = message
        super().__init__(f"{message} at resource offset {offset:#x}" if offset is not None else message)


class _Cursor:
    """Bounds-checked cursor; array views are created only after size checks."""

    __slots__ = ("data", "view", "offset")

    def __init__(self, data: bytes | bytearray | memoryview):
        # An immutable copy prevents callers from changing parsed data in place.
        self.data = bytes(data)
        self.view = memoryview(self.data)
        self.offset = 0

    def __len__(self) -> int:
        return len(self.data)

    @property
    def remaining(self) -> int:
        return len(self.data) - self.offset

    def take(self, size: int, what: str) -> memoryview:
        if size < 0:
            raise FormatError(f"negative size for {what}", self.offset)
        if size > self.remaining:
            raise FormatError(
                f"truncated {what}: need {size} bytes, only {self.remaining} remain",
                self.offset,
            )
        start = self.offset
        self.offset += size
        return self.view[start:self.offset]

    def array(self, count: int, stride: int, what: str) -> memoryview:
        if count < 0 or stride <= 0:
            raise FormatError(f"invalid array geometry for {what}", self.offset)
        # Python integers cannot overflow.  take() checks the product against
        # the actual input before any frame-dependent allocation is attempted.
        return self.take(count * stride, what)

    def u32(self, what: str) -> int:
        return struct.unpack("<I", self.take(4, what))[0]

    def i32(self, what: str) -> int:
        return struct.unpack("<i", self.take(4, what))[0]

    def f32(self, what: str) -> float:
        return struct.unpack("<f", self.take(4, what))[0]

    def finish(self, what: str, allow_trailing: bool = False) -> bytes:
        trailing = self.view[self.offset:].tobytes()
        if trailing and not allow_trailing:
            raise FormatError(f"{len(trailing)} trailing bytes after {what}", self.offset)
        return trailing


def _range(value: int, minimum: int, maximum: int, what: str, offset: int) -> int:
    if not minimum <= value <= maximum:
        raise FormatError(f"{what}={value} is outside {minimum}..{maximum}", offset)
    return value


def _index(value: int, count: int, what: str = "index") -> int:
    try:
        result = operator.index(value)
    except TypeError as exc:
        raise TypeError(f"{what} must be an integer") from exc
    if not 0 <= result < count:
        raise IndexError(f"{what} {result} is outside 0..{count - 1}")
    return result


def _unit_xyzw(values: Sequence[float]) -> tuple[float, float, float, float]:
    if len(values) != 4:
        raise ValueError("a quaternion must have four components")
    norm = math.sqrt(math.fsum(float(value) * float(value) for value in values))
    if not math.isfinite(norm) or norm == 0.0:
        raise ValueError("cannot normalize a zero or non-finite quaternion")
    return tuple(float(value) / norm for value in values)  # type: ignore[return-value]


def decode_fixed_bytes(value: bytes, encoding: str = "utf-8", errors: str = "strict") -> str:
    """Decode a fixed-width char field using the original's first-NUL rule.

    The binary format does not require NUL termination or a particular text
    encoding.  The raw bytes remain available on every parsed record.
    """

    return value.split(b"\0", 1)[0].decode(encoding, errors)


@dataclass(frozen=True)
class ShotDescriptor:
    """The packed 12-byte shot description shared by GFU5 and GFH1."""

    time: float
    bone_hash: int
    shot_type: int
    offset: int


@dataclass(frozen=True)
class RigControl:
    """One 32-byte control record: four floats followed by an xyzw quaternion."""

    values: tuple[float, float, float, float]
    quaternion_xyzw: tuple[float, float, float, float]
    offset: int

    def unit_quaternion(self) -> tuple[float, float, float, float]:
        return _unit_xyzw(self.quaternion_xyzw)


@dataclass(frozen=True)
class PoseTrack:
    """A root-position array followed by a frame-major compressed-quaternion array."""

    positions: memoryview
    rotations: memoryview
    frame_count: int
    bone_count: int
    offset: int

    def __post_init__(self) -> None:
        if self.frame_count < 0 or self.bone_count < 0:
            raise ValueError("negative track count")
        if len(self.positions) != self.frame_count * POSITION_SIZE:
            raise ValueError("position array length does not match frame_count")
        if len(self.rotations) != self.frame_count * self.bone_count * ROTATION_SIZE:
            raise ValueError("rotation array length does not match track geometry")

    def __len__(self) -> int:
        return self.frame_count

    @property
    def rotations_offset(self) -> int:
        return self.offset + self.frame_count * POSITION_SIZE

    def position(self, frame: int) -> tuple[float, float, float]:
        frame = _index(frame, self.frame_count, "frame")
        return struct.unpack_from("<3f", self.positions, frame * POSITION_SIZE)

    def rotation(self, frame: int, bone: int) -> tuple[int, int, int, int]:
        """Return the stored signed-int16 quaternion in x, y, z, w order."""

        frame = _index(frame, self.frame_count, "frame")
        bone = _index(bone, self.bone_count, "bone")
        offset = (frame * self.bone_count + bone) * ROTATION_SIZE
        return struct.unpack_from("<4h", self.rotations, offset)

    def unit_quaternion(self, frame: int, bone: int) -> tuple[float, float, float, float]:
        """Convert a stored rotation to a unit xyzw quaternion.

        The original interpolation code normalizes the signed-int16 values
        directly, so their approximately-32767 storage scale cancels out.
        """

        return _unit_xyzw(self.rotation(frame, bone))

    def frame(
        self, frame: int, *, normalize: bool = True
    ) -> tuple[tuple[float, float, float], tuple[tuple[float, ...], ...]]:
        """Decode one complete frame; at most the validated bone count is allocated."""

        frame = _index(frame, self.frame_count, "frame")
        position = self.position(frame)
        if normalize:
            rotations: tuple[tuple[float, ...], ...] = tuple(
                self.unit_quaternion(frame, bone) for bone in range(self.bone_count)
            )
        else:
            rotations = tuple(
                tuple(float(component) for component in self.rotation(frame, bone))
                for bone in range(self.bone_count)
            )
        return position, rotations

    def iter_positions(self) -> Iterator[tuple[float, float, float]]:
        for frame in range(self.frame_count):
            yield self.position(frame)


@dataclass(frozen=True)
class ControlTrack:
    """An array of packed 32-byte RigControl records."""

    records: memoryview
    frame_count: int
    offset: int

    def __post_init__(self) -> None:
        if self.frame_count < 0 or len(self.records) != self.frame_count * CONTROL_SIZE:
            raise ValueError("control array length does not match frame_count")

    def __len__(self) -> int:
        return self.frame_count

    def get(self, frame: int) -> RigControl:
        frame = _index(frame, self.frame_count, "frame")
        offset = frame * CONTROL_SIZE
        values = struct.unpack_from("<4f", self.records, offset)
        quaternion = struct.unpack_from("<4f", self.records, offset + 16)
        return RigControl(values, quaternion, self.offset + offset)


@dataclass(frozen=True)
class ScalarTrack:
    """An array of two-float records used by GFH1 holds."""

    records: memoryview
    frame_count: int
    offset: int

    def __post_init__(self) -> None:
        if self.frame_count < 0 or len(self.records) != self.frame_count * SCALAR_PAIR_SIZE:
            raise ValueError("scalar array length does not match frame_count")

    def __len__(self) -> int:
        return self.frame_count

    def get(self, frame: int) -> tuple[float, float]:
        frame = _index(frame, self.frame_count, "frame")
        return struct.unpack_from("<2f", self.records, frame * SCALAR_PAIR_SIZE)


@dataclass(frozen=True)
class Clip:
    offset: int
    identifier: bytes
    display_name: bytes  # All 24 raw bytes at +0x10; text ends at the first NUL.
    orientation: int
    frame_count: int
    duration: float
    placement: float
    shot_count: int
    shot_slots: tuple[ShotDescriptor, ...]
    player_base: PoseTrack
    target_base: PoseTrack
    base_control: ControlTrack
    player_shots: tuple[PoseTrack, ...]
    target_shots: tuple[PoseTrack, ...]
    shot_controls: tuple[ControlTrack, ...]

    @property
    def shots(self) -> tuple[ShotDescriptor, ...]:
        return self.shot_slots[: self.shot_count]

    @property
    def identifier_text(self) -> str:
        return decode_fixed_bytes(self.identifier)

    @property
    def display_name_text(self) -> str:
        return decode_fixed_bytes(self.display_name)


@dataclass(frozen=True)
class Gfu5:
    bone_ids: tuple[int, ...]
    phase_frame_count: int
    clips: tuple[Clip, ...]
    trailing: bytes

    @property
    def bone_count(self) -> int:
        return len(self.bone_ids)


@dataclass(frozen=True)
class Hold:
    offset: int
    name: bytes
    frame_count: int
    duration: float
    shot_count: int
    shot_slots: tuple[ShotDescriptor, ...]
    player: PoseTrack
    target: PoseTrack
    control: ControlTrack
    scalars: ScalarTrack

    @property
    def shots(self) -> tuple[ShotDescriptor, ...]:
        return self.shot_slots[: self.shot_count]

    @property
    def name_text(self) -> str:
        return decode_fixed_bytes(self.name)


@dataclass(frozen=True)
class ThrowGrid:
    offset: int
    count_a: int
    count_b: int
    axis_a: tuple[float, ...]
    axis_b: tuple[float, ...]
    player: PoseTrack
    target: PoseTrack
    grid: PoseTrack
    control: RigControl

    def grid_index(self, a: int, b: int) -> int:
        """Return the original row-major pose-grid index: b * count_a + a."""

        a = _index(a, self.count_a, "a")
        b = _index(b, self.count_b, "b")
        return b * self.count_a + a


@dataclass(frozen=True)
class Gfh1:
    bone_ids: tuple[int, ...]
    transition_frame_count: int
    placement: float
    holds: tuple[Hold, ...]
    grids: tuple[ThrowGrid, ...]

    @property
    def bone_count(self) -> int:
        return len(self.bone_ids)


def _read_shot(cursor: _Cursor) -> ShotDescriptor:
    offset = cursor.offset
    return ShotDescriptor(
        cursor.f32("shot time"),
        cursor.u32("shot bone hash"),
        cursor.i32("shot type"),
        offset,
    )


def _read_pose(cursor: _Cursor, frames: int, bones: int, what: str) -> PoseTrack:
    offset = cursor.offset
    positions = cursor.array(frames, POSITION_SIZE, f"{what} positions")
    rotations = cursor.array(frames * bones, ROTATION_SIZE, f"{what} rotations")
    return PoseTrack(positions, rotations, frames, bones, offset)


def _read_controls(cursor: _Cursor, frames: int, what: str) -> ControlTrack:
    offset = cursor.offset
    records = cursor.array(frames, CONTROL_SIZE, what)
    return ControlTrack(records, frames, offset)


def _read_rig_control(cursor: _Cursor, what: str) -> RigControl:
    offset = cursor.offset
    record = cursor.take(CONTROL_SIZE, what)
    return RigControl(
        struct.unpack_from("<4f", record, 0),
        struct.unpack_from("<4f", record, 16),
        offset,
    )


def parse_gfu5(data: bytes | bytearray | memoryview, *, allow_trailing: bool = False) -> Gfu5:
    """Parse a GUNFU_CLIPS GFU5 resource.

    The original loader ignores bytes after the last clip.  This parser rejects
    them by default; allow_trailing=True reproduces that specific leniency and
    returns the ignored bytes in Gfu5.trailing.
    """

    cursor = _Cursor(data)
    magic_offset = cursor.offset
    if cursor.take(4, "GFU5 magic").tobytes() != GFU5_MAGIC:
        raise FormatError("bad GFU5 magic", magic_offset)

    offset = cursor.offset
    bones = _range(cursor.u32("GFU5 bone count"), 1, 128, "GFU5 bone count", offset)
    offset = cursor.offset
    clip_count = _range(cursor.u32("GFU5 clip count"), 1, 32, "GFU5 clip count", offset)
    offset = cursor.offset
    phase_frames = _range(
        cursor.u32("GFU5 phase frame count"), 2, 300, "GFU5 phase frame count", offset
    )
    bone_data = cursor.array(bones, 4, "GFU5 bone IDs")
    bone_ids = struct.unpack(f"<{bones}I", bone_data)

    clips: list[Clip] = []
    for clip_index in range(clip_count):
        clip_offset = cursor.offset
        identifier = cursor.take(16, f"clip {clip_index} identifier").tobytes()
        # The shared runtime layout provides 24 bytes of display-name storage.
        # Only the first-NUL string is consumed; retain the entire raw field.
        display_name = cursor.take(24, f"clip {clip_index} display name storage").tobytes()
        offset = cursor.offset
        orientation = _range(
            cursor.u32(f"clip {clip_index} orientation"),
            0,
            1,
            f"clip {clip_index} orientation",
            offset,
        )
        offset = cursor.offset
        frames = _range(
            cursor.u32(f"clip {clip_index} frame count"),
            2,
            1000,
            f"clip {clip_index} frame count",
            offset,
        )
        duration = cursor.f32(f"clip {clip_index} duration")
        placement = cursor.f32(f"clip {clip_index} placement")
        offset = cursor.offset
        shot_count = _range(
            cursor.u32(f"clip {clip_index} shot count"),
            1,
            6,
            f"clip {clip_index} shot count",
            offset,
        )
        shot_slots = tuple(_read_shot(cursor) for _ in range(6))

        player_base = _read_pose(cursor, frames, bones, f"clip {clip_index} player base")
        target_base = _read_pose(cursor, frames, bones, f"clip {clip_index} target base")
        base_control = _read_controls(cursor, frames, f"clip {clip_index} base controls")

        player_shots: list[PoseTrack] = []
        target_shots: list[PoseTrack] = []
        shot_controls: list[ControlTrack] = []
        for shot_index in range(shot_count):
            prefix = f"clip {clip_index} shot {shot_index}"
            player_shots.append(_read_pose(cursor, phase_frames, bones, prefix + " player"))
            target_shots.append(_read_pose(cursor, phase_frames, bones, prefix + " target"))
            shot_controls.append(_read_controls(cursor, phase_frames, prefix + " controls"))

        clips.append(
            Clip(
                clip_offset,
                identifier,
                display_name,
                orientation,
                frames,
                duration,
                placement,
                shot_count,
                shot_slots,
                player_base,
                target_base,
                base_control,
                tuple(player_shots),
                tuple(target_shots),
                tuple(shot_controls),
            )
        )

    trailing = cursor.finish("GFU5 clips", allow_trailing)
    return Gfu5(tuple(bone_ids), phase_frames, tuple(clips), trailing)


def _read_hold(cursor: _Cursor, hold_index: int, bones: int) -> Hold:
    hold_offset = cursor.offset
    name = cursor.take(16, f"hold {hold_index} name").tobytes()
    offset = cursor.offset
    frames = _range(
        cursor.u32(f"hold {hold_index} frame count"),
        2,
        1000,
        f"hold {hold_index} frame count",
        offset,
    )
    duration = cursor.f32(f"hold {hold_index} duration")
    offset = cursor.offset
    shot_count = _range(
        cursor.u32(f"hold {hold_index} shot count"),
        0,
        2,
        f"hold {hold_index} shot count",
        offset,
    )
    shot_slots = tuple(_read_shot(cursor) for _ in range(2))
    player = _read_pose(cursor, frames, bones, f"hold {hold_index} player")
    target = _read_pose(cursor, frames, bones, f"hold {hold_index} target")
    control = _read_controls(cursor, frames, f"hold {hold_index} controls")
    scalar_offset = cursor.offset
    scalar_data = cursor.array(frames, SCALAR_PAIR_SIZE, f"hold {hold_index} scalar pairs")
    scalars = ScalarTrack(scalar_data, frames, scalar_offset)
    return Hold(
        hold_offset,
        name,
        frames,
        duration,
        shot_count,
        shot_slots,
        player,
        target,
        control,
        scalars,
    )


def _read_grid(cursor: _Cursor, grid_index: int, bones: int, transition_frames: int) -> ThrowGrid:
    grid_offset = cursor.offset
    offset = cursor.offset
    count_a = _range(
        cursor.u32(f"grid {grid_index} count A"), 2, 100, f"grid {grid_index} count A", offset
    )
    offset = cursor.offset
    count_b = _range(
        cursor.u32(f"grid {grid_index} count B"), 2, 100, f"grid {grid_index} count B", offset
    )
    axis_a_data = cursor.array(count_a, 4, f"grid {grid_index} axis A")
    axis_a = struct.unpack(f"<{count_a}f", axis_a_data)
    axis_b_data = cursor.array(count_b, 4, f"grid {grid_index} axis B")
    axis_b = struct.unpack(f"<{count_b}f", axis_b_data)
    player = _read_pose(cursor, transition_frames, bones, f"grid {grid_index} player")
    target = _read_pose(cursor, transition_frames, bones, f"grid {grid_index} target")
    grid = _read_pose(cursor, count_a * count_b, bones, f"grid {grid_index} pose grid")
    control = _read_rig_control(cursor, f"grid {grid_index} control")
    return ThrowGrid(
        grid_offset,
        count_a,
        count_b,
        tuple(axis_a),
        tuple(axis_b),
        player,
        target,
        grid,
        control,
    )


def parse_gfh1(
    data: bytes | bytearray | memoryview, *, expected_bone_ids: Sequence[int] | None = None
) -> Gfh1:
    """Parse a GUNFU_HOLDS GFH1 resource, optionally checking the GFU5 bone table.

    The original loader requires GFU5 to have been loaded first and compares the
    complete bone-ID array.  Pass Gfu5.bone_ids as expected_bone_ids to enforce
    that same cross-resource rule.  GFH1 always requires exact input consumption.
    """

    cursor = _Cursor(data)
    magic_offset = cursor.offset
    if cursor.take(4, "GFH1 magic").tobytes() != GFH1_MAGIC:
        raise FormatError("bad GFH1 magic", magic_offset)

    offset = cursor.offset
    bones = _range(cursor.u32("GFH1 bone count"), 1, 128, "GFH1 bone count", offset)
    offset = cursor.offset
    hold_count = cursor.u32("GFH1 hold count")
    if hold_count != GFH1_HOLD_COUNT:
        raise FormatError(f"GFH1 hold count={hold_count}, expected 5", offset)
    offset = cursor.offset
    transition_frames = _range(
        cursor.u32("GFH1 transition frame count"),
        2,
        1000,
        "GFH1 transition frame count",
        offset,
    )
    placement = cursor.f32("GFH1 placement")
    bone_data = cursor.array(bones, 4, "GFH1 bone IDs")
    bone_ids = tuple(struct.unpack(f"<{bones}I", bone_data))
    if expected_bone_ids is not None:
        expected = tuple(operator.index(value) for value in expected_bone_ids)
        if bone_ids != expected:
            raise FormatError("GFH1 bone IDs do not match the GFU5 bone table", 20)

    holds = tuple(_read_hold(cursor, index, bones) for index in range(GFH1_HOLD_COUNT))
    grids = tuple(
        _read_grid(cursor, index, bones, transition_frames) for index in range(GFH1_GRID_COUNT)
    )
    cursor.finish("GFH1 grids")
    return Gfh1(bone_ids, transition_frames, placement, holds, grids)


def parse_pair(
    gfu5_data: bytes | bytearray | memoryview,
    gfh1_data: bytes | bytearray | memoryview,
    *,
    allow_gfu5_trailing: bool = False,
) -> tuple[Gfu5, Gfh1]:
    """Parse both resources and enforce their exact shared bone-table contract."""

    clips = parse_gfu5(gfu5_data, allow_trailing=allow_gfu5_trailing)
    holds = parse_gfh1(gfh1_data, expected_bone_ids=clips.bone_ids)
    return clips, holds


def _summary(resource: Gfu5 | Gfh1, size: int) -> dict[str, object]:
    if isinstance(resource, Gfu5):
        return {
            "format": "GFU5",
            "bytes": size,
            "bone_count": resource.bone_count,
            "clip_count": len(resource.clips),
            "phase_frame_count": resource.phase_frame_count,
            "clips": [
                {
                    "index": index,
                    "id": decode_fixed_bytes(clip.identifier, errors="backslashreplace"),
                    "display_name": decode_fixed_bytes(
                        clip.display_name, errors="backslashreplace"
                    ),
                    "frames": clip.frame_count,
                    "shots": clip.shot_count,
                    "orientation": clip.orientation,
                }
                for index, clip in enumerate(resource.clips)
            ],
            "trailing_bytes": len(resource.trailing),
        }
    return {
        "format": "GFH1",
        "bytes": size,
        "bone_count": resource.bone_count,
        "hold_count": len(resource.holds),
        "transition_frame_count": resource.transition_frame_count,
        "holds": [
            {
                "index": index,
                "name": decode_fixed_bytes(hold.name, errors="backslashreplace"),
                "frames": hold.frame_count,
                "shots": hold.shot_count,
            }
            for index, hold in enumerate(resource.holds)
        ],
        "grids": [
            {"index": index, "count_a": grid.count_a, "count_b": grid.count_b}
            for index, grid in enumerate(resource.grids)
        ],
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("resource", type=Path, help="extracted GFU5 or GFH1 file")
    parser.add_argument("--kind", choices=("auto", "gfu5", "gfh1"), default="auto")
    parser.add_argument("--clips", type=Path, help="GFU5 file used to cross-check a GFH1 bone table")
    parser.add_argument("--allow-gfu5-trailing", action="store_true")
    args = parser.parse_args(argv)

    data = args.resource.read_bytes()
    kind = args.kind
    if kind == "auto":
        if data.startswith(GFU5_MAGIC):
            kind = "gfu5"
        elif data.startswith(GFH1_MAGIC):
            kind = "gfh1"
        else:
            parser.error("unrecognized resource magic")
    if kind == "gfu5":
        resource: Gfu5 | Gfh1 = parse_gfu5(data, allow_trailing=args.allow_gfu5_trailing)
    else:
        expected = parse_gfu5(args.clips.read_bytes()).bone_ids if args.clips else None
        resource = parse_gfh1(data, expected_bone_ids=expected)
    print(json.dumps(_summary(resource, len(data)), indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
