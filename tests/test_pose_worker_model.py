#!/usr/bin/env python3
"""MODEL tests for the Gun Fu VISE pose worker; NOT Luau runtime tests.

The Python decoder and worker below mirror the wire-format and generation logic
in scripts/gunfu_pose.luau so fixtures and boundary conditions can be checked
without a game or VISE. Native calls are recording fakes. Nothing here executes
Luau, loads VISE, invokes a native, or executes the original Windows ASI.

The separate source-contract tests are textual checks only, not a Luau analyzer.
"""

from __future__ import annotations

from dataclasses import dataclass
import json
import math
from pathlib import Path
import struct
import unittest


POSE_HEADER_BYTES = 46
POSE_ROW_BYTES = 36
MAX_PACKET_BYTES = 4096
MAX_POSE_ROWS = 101
UINT32_MAX = 0xFFFFFFFF
LOWER_HEX = frozenset("0123456789abcdef")
SHARED_OPTIONS = {"weight": 1.0, "additive": False, "ttl_ms": 250}
IDENTITY_BITS = ("00000000", "00000000", "00000000", "3f800000")
HANDLE_LO = "0123456789abcdef"
HANDLE_HI = "fedcba9876543210"
HANDLE = HANDLE_LO + HANDLE_HI

# Exact ASCII fixture: 46 header bytes plus two 36-byte rows (118 bytes total).
FIXTURE_PACKET = (
    "G1"
    "00000001"
    "0123456789abcdef"
    "fedcba9876543210"
    "0002"
    "0000" "3f800000" "00000000" "bf800000" "3f000000"
    "0064" "40000000" "c0000000" "3eaaaaab" "7f7fffff"
)


class PacketError(ValueError):
    """The model rejected a malformed packet."""


@dataclass(frozen=True)
class PoseRowModel:
    bone: int
    rot: tuple[float, float, float, float]


@dataclass(frozen=True)
class PosePacketModel:
    generation: int
    handle: str
    rows: tuple[PoseRowModel, ...]


def _ascii(payload: object) -> bytes:
    if not isinstance(payload, str):
        raise PacketError("payload is not a string")
    try:
        return payload.encode("ascii")
    except UnicodeEncodeError as exc:
        raise PacketError("payload is not ASCII") from exc


def _hex_field(payload: str, start: int, length: int) -> str:
    field = payload[start : start + length]
    if len(field) != length or any(char not in LOWER_HEX for char in field):
        raise PacketError(f"invalid lowercase hex at byte {start}")
    return field


def _uint(payload: str, start: int, length: int) -> int:
    if not 1 <= length <= 8:
        raise PacketError("model numeric field exceeds uint32")
    return int(_hex_field(payload, start, length), 16)


def _float_from_bits(payload: str, start: int) -> float:
    bits = _uint(payload, start, 8)
    # Models buffer.writeu32 followed by buffer.readf32 (little-endian).
    value = struct.unpack("<f", struct.pack("<I", bits))[0]
    if not math.isfinite(value):
        raise PacketError("non-finite rotation component")
    return value


def decode_pose_model(payload: object) -> PosePacketModel:
    """Python model of decode_pose; it does not execute the Luau function."""

    data = _ascii(payload)
    if len(data) > MAX_PACKET_BYTES:
        raise PacketError("pose packet exceeds 4096 bytes")
    if len(data) < POSE_HEADER_BYTES:
        raise PacketError("truncated pose header")
    assert isinstance(payload, str)  # Established by _ascii for type checkers.
    if payload[:2] != "G1":
        raise PacketError("bad pose magic")

    generation = _uint(payload, 2, 8)
    handle = _hex_field(payload, 10, 32)
    if handle == "0" * 32:
        raise PacketError("zero handle")
    row_count = _uint(payload, 42, 4)
    if row_count > MAX_POSE_ROWS:
        raise PacketError("more than 101 rows")
    expected_bytes = POSE_HEADER_BYTES + row_count * POSE_ROW_BYTES
    if len(data) != expected_bytes:
        raise PacketError("pose length does not match row count")

    rows: list[PoseRowModel] = []
    for row_index in range(row_count):
        start = POSE_HEADER_BYTES + row_index * POSE_ROW_BYTES
        bone = _uint(payload, start, 4)
        rot = (
            _float_from_bits(payload, start + 4),
            _float_from_bits(payload, start + 12),
            _float_from_bits(payload, start + 20),
            _float_from_bits(payload, start + 28),
        )
        rows.append(PoseRowModel(bone=bone, rot=rot))
    return PosePacketModel(generation=generation, handle=handle, rows=tuple(rows))


def decode_clear_model(payload: object) -> int:
    """Python model of decode_clear; returns the generation."""

    data = _ascii(payload)
    if len(data) != 10:
        raise PacketError("clear packet must be exactly 10 bytes")
    assert isinstance(payload, str)
    if payload[:2] != "C1":
        raise PacketError("bad clear magic")
    return _uint(payload, 2, 8)


def make_pose_packet(
    generation: int,
    rows: list[tuple[int, tuple[str, str, str, str]]],
    *,
    handle_lo: str = HANDLE_LO,
    handle_hi: str = HANDLE_HI,
) -> str:
    """Build test input; production parsing does not use this helper."""

    if not 0 <= generation <= UINT32_MAX:
        raise ValueError("generation outside uint32")
    if len(handle_lo) != 16 or len(handle_hi) != 16:
        raise ValueError("handle halves must be 16 hex digits")
    encoded_rows: list[str] = []
    for bone, components in rows:
        if not 0 <= bone <= 0xFFFF or len(components) != 4:
            raise ValueError("invalid model row")
        encoded_rows.append(f"{bone:04x}" + "".join(components))
    return (
        f"G1{generation:08x}{handle_lo}{handle_hi}{len(rows):04x}"
        + "".join(encoded_rows)
    )


def make_clear_packet(generation: int) -> str:
    if not 0 <= generation <= UINT32_MAX:
        raise ValueError("generation outside uint32")
    return f"C1{generation:08x}"


class WorkerModel:
    """Generation/call-order model with recording fakes, not a VISE runtime."""

    def __init__(self) -> None:
        self.invalid_before = -1
        self.latest_generation = {"player": -1, "target": -1}
        self.unloading = False
        self.errors: list[str] = []
        self.pose_calls: list[tuple[str, tuple[PoseRowModel, ...], dict[str, object]]] = []
        self.clear_calls = 0

    def handle_pose(self, actor: str, payload: object) -> str:
        if self.unloading:
            return "unloading"
        try:
            packet = decode_pose_model(payload)
        except PacketError as exc:
            self.errors.append(str(exc))
            return "malformed"
        if packet.generation <= self.invalid_before:
            return "stale-clear"
        latest = self.latest_generation[actor]
        if packet.generation < latest:
            return "stale-actor"
        self.latest_generation[actor] = packet.generation
        self.pose_calls.append((packet.handle, packet.rows, dict(SHARED_OPTIONS)))
        return "accepted"

    def handle_clear(self, payload: object) -> str:
        if self.unloading:
            return "unloading"
        try:
            generation = decode_clear_model(payload)
        except PacketError as exc:
            self.errors.append(str(exc))
            return "malformed"
        self.invalid_before = generation
        self.clear_calls += 1
        return "cleared"

    def unload(self) -> None:
        self.unloading = True
        self.invalid_before = UINT32_MAX
        self.clear_calls += 1


class PoseWorkerModelTests(unittest.TestCase):
    """MODEL ONLY: no Luau interpreter, analyzer, VISE, or game is executed."""

    def test_exact_pose_fixture_decodes_fields(self) -> None:
        self.assertEqual(len(FIXTURE_PACKET.encode("ascii")), 118)
        packet = decode_pose_model(FIXTURE_PACKET)
        self.assertEqual(packet.generation, 1)
        self.assertEqual(packet.handle, HANDLE)
        self.assertEqual(len(packet.rows), 2)
        self.assertEqual(packet.rows[0].bone, 0)
        self.assertEqual(packet.rows[0].rot, (1.0, 0.0, -1.0, 0.5))
        self.assertEqual(packet.rows[1].bone, 100)
        self.assertEqual(packet.rows[1].rot[:2], (2.0, -2.0))
        self.assertAlmostEqual(packet.rows[1].rot[2], 1.0 / 3.0, places=7)
        self.assertEqual(packet.rows[1].rot[3], struct.unpack("<f", struct.pack("<I", 0x7F7FFFFF))[0])

    def test_host_transport_is_one_json_string(self) -> None:
        # Runtime::on_host_event expects a JSON value. The packet itself is the
        # string contents, not a dense JSON array of row objects.
        transported = json.dumps(FIXTURE_PACKET, separators=(",", ":"))
        self.assertEqual(transported, f'"{FIXTURE_PACKET}"')
        self.assertEqual(json.loads(transported), FIXTURE_PACKET)
        self.assertEqual(len(transported.encode("ascii")), len(FIXTURE_PACKET) + 2)
        with self.assertRaises(json.JSONDecodeError):
            json.loads(FIXTURE_PACKET)

    def test_clear_fixture_and_generation_boundaries(self) -> None:
        self.assertEqual(decode_clear_model("C100000000"), 0)
        self.assertEqual(decode_clear_model("C100000002"), 2)
        self.assertEqual(decode_clear_model("C1ffffffff"), UINT32_MAX)
        zero = decode_pose_model(make_pose_packet(0, []))
        maximum = decode_pose_model(make_pose_packet(UINT32_MAX, []))
        self.assertEqual(zero.generation, 0)
        self.assertEqual(zero.rows, ())
        self.assertEqual(maximum.generation, UINT32_MAX)

    def test_pose_call_model_preserves_handle_rows_and_shared_options(self) -> None:
        worker = WorkerModel()
        self.assertEqual(worker.handle_pose("player", FIXTURE_PACKET), "accepted")
        self.assertEqual(len(worker.pose_calls), 1)
        handle, rows, options = worker.pose_calls[0]
        self.assertEqual(handle, HANDLE)
        self.assertEqual([row.bone for row in rows], [0, 100])
        self.assertTrue(all(isinstance(row.bone, int) for row in rows))
        self.assertEqual(options, {"weight": 1.0, "additive": False, "ttl_ms": 250})

    def test_malformed_pose_packets_are_rejected_without_side_effects(self) -> None:
        uppercase_generation = FIXTURE_PACKET[:2] + "0000000A" + FIXTURE_PACKET[10:]
        uppercase_handle = FIXTURE_PACKET[:10] + HANDLE.upper() + FIXTURE_PACKET[42:]
        uppercase_float = FIXTURE_PACKET[:50] + "3F800000" + FIXTURE_PACKET[58:]
        infinite_float = FIXTURE_PACKET[:50] + "7f800000" + FIXTURE_PACKET[58:]
        nan_float = FIXTURE_PACKET[:50] + "7fc00000" + FIXTURE_PACKET[58:]
        zero_handle = FIXTURE_PACKET[:10] + "0" * 32 + FIXTURE_PACKET[42:]
        wrong_count = FIXTURE_PACKET[:42] + "0001" + FIXTURE_PACKET[46:]
        non_ascii = FIXTURE_PACKET[:9] + "é" + FIXTURE_PACKET[10:]
        cases = {
            "nil": None,
            "number": 7,
            "table": {"packet": FIXTURE_PACKET},
            "empty": "",
            "short header": "G1",
            "bad magic": "X1" + FIXTURE_PACKET[2:],
            "clear as pose": make_clear_packet(1),
            "uppercase generation": uppercase_generation,
            "uppercase handle": uppercase_handle,
            "uppercase float": uppercase_float,
            "non-hex": FIXTURE_PACKET[:2] + "0000000g" + FIXTURE_PACKET[10:],
            "non-ASCII": non_ascii,
            "truncated row": FIXTURE_PACKET[:-1],
            "trailing byte": FIXTURE_PACKET + "0",
            "count mismatch": wrong_count,
            "zero handle": zero_handle,
            "infinite float": infinite_float,
            "NaN float": nan_float,
        }
        for name, payload in cases.items():
            with self.subTest(name=name):
                worker = WorkerModel()
                self.assertEqual(worker.handle_pose("player", payload), "malformed")
                self.assertEqual(worker.pose_calls, [])
                self.assertEqual(worker.clear_calls, 0)
                self.assertEqual(worker.invalid_before, -1)
                self.assertEqual(worker.latest_generation, {"player": -1, "target": -1})
                self.assertEqual(len(worker.errors), 1)

    def test_malformed_clear_packets_are_rejected_without_side_effects(self) -> None:
        cases = {
            "nil": None,
            "pose as clear": FIXTURE_PACKET,
            "short": "C1",
            "long": "C100000002" + "0",
            "bad magic": "G100000002",
            "uppercase": "C1000000A",
            "non-hex": "C10000000g",
            "non-ASCII": "C1000000é",
        }
        for name, payload in cases.items():
            with self.subTest(name=name):
                worker = WorkerModel()
                self.assertEqual(worker.handle_clear(payload), "malformed")
                self.assertEqual(worker.clear_calls, 0)
                self.assertEqual(worker.invalid_before, -1)
                self.assertEqual(len(worker.errors), 1)

    def test_stale_generations_and_equal_generation_rule(self) -> None:
        worker = WorkerModel()
        one_row = [(0, IDENTITY_BITS)]
        self.assertEqual(worker.handle_pose("player", make_pose_packet(10, one_row)), "accepted")
        self.assertEqual(worker.handle_pose("player", make_pose_packet(9, one_row)), "stale-actor")
        # The requirement says "older than latest" (<), not "<="; an equal
        # generation is therefore eligible in this model.
        self.assertEqual(worker.handle_pose("player", make_pose_packet(10, one_row)), "accepted")
        # Player and target are independent fixed actor lanes.
        self.assertEqual(worker.handle_pose("target", make_pose_packet(9, one_row)), "accepted")
        self.assertEqual(len(worker.pose_calls), 3)

        self.assertEqual(worker.handle_clear(make_clear_packet(10)), "cleared")
        self.assertEqual(worker.clear_calls, 1)
        self.assertEqual(worker.invalid_before, 10)
        self.assertEqual(worker.handle_pose("target", make_pose_packet(10, one_row)), "stale-clear")
        self.assertEqual(worker.handle_pose("player", make_pose_packet(9, one_row)), "stale-clear")
        self.assertEqual(worker.handle_pose("player", make_pose_packet(11, one_row)), "accepted")
        self.assertEqual(len(worker.pose_calls), 4)

    def test_malformed_newer_packet_does_not_advance_latest(self) -> None:
        worker = WorkerModel()
        row = [(0, IDENTITY_BITS)]
        self.assertEqual(worker.handle_pose("player", make_pose_packet(5, row)), "accepted")
        malformed = make_pose_packet(6, row)[:2] + "0000000A" + make_pose_packet(6, row)[10:]
        self.assertEqual(worker.handle_pose("player", malformed), "malformed")
        self.assertEqual(worker.latest_generation["player"], 5)
        self.assertEqual(worker.handle_pose("player", make_pose_packet(4, row)), "stale-actor")
        self.assertEqual(worker.handle_pose("player", make_pose_packet(6, row)), "accepted")

    def test_maximum_101_row_packet_size_and_contents(self) -> None:
        rows = [(bone, IDENTITY_BITS) for bone in range(MAX_POSE_ROWS)]
        packet = make_pose_packet(7, rows)
        size = len(packet.encode("ascii"))
        self.assertEqual(size, POSE_HEADER_BYTES + MAX_POSE_ROWS * POSE_ROW_BYTES)
        self.assertEqual(size, 3682)
        self.assertLessEqual(size, MAX_PACKET_BYTES)
        decoded = decode_pose_model(packet)
        self.assertEqual(len(decoded.rows), 101)
        self.assertEqual(decoded.rows[0].bone, 0)
        self.assertEqual(decoded.rows[-1].bone, 100)
        self.assertTrue(all(row.rot == (0.0, 0.0, 0.0, 1.0) for row in decoded.rows))

    def test_102_rows_rejected_even_though_packet_is_under_4096_bytes(self) -> None:
        rows = [(bone % 101, IDENTITY_BITS) for bone in range(102)]
        packet = make_pose_packet(7, rows)
        self.assertEqual(len(packet.encode("ascii")), 3718)
        self.assertLess(len(packet), MAX_PACKET_BYTES)
        worker = WorkerModel()
        self.assertEqual(worker.handle_pose("player", packet), "malformed")
        self.assertEqual(worker.pose_calls, [])

    def test_over_4096_byte_packet_rejected(self) -> None:
        packet = FIXTURE_PACKET + "0" * (MAX_PACKET_BYTES + 1 - len(FIXTURE_PACKET))
        self.assertEqual(len(packet.encode("ascii")), 4097)
        worker = WorkerModel()
        self.assertEqual(worker.handle_pose("player", packet), "malformed")
        self.assertEqual(worker.pose_calls, [])

    def test_unload_model_clears_and_blocks_later_callbacks(self) -> None:
        worker = WorkerModel()
        worker.unload()
        self.assertEqual(worker.clear_calls, 1)
        self.assertEqual(worker.invalid_before, UINT32_MAX)
        self.assertEqual(worker.handle_pose("player", FIXTURE_PACKET), "unloading")
        self.assertEqual(worker.handle_clear(make_clear_packet(1)), "unloading")
        self.assertEqual(worker.clear_calls, 1)


class WorkerSourceContractTests(unittest.TestCase):
    """Textual source checks only; these are NOT Luau runtime/analyzer tests."""

    @classmethod
    def setUpClass(cls) -> None:
        root = Path(__file__).resolve().parents[1]
        cls.source = (root / "scripts" / "gunfu_pose.luau").read_text(encoding="utf-8")

    def test_required_vise_registrations_and_calls_are_present(self) -> None:
        required = (
            'pcall(vise.events.on, "gunfu.pose.player"',
            'pcall(vise.events.on, "gunfu.pose.target"',
            'pcall(vise.events.on, "gunfu.pose.clear"',
            "vise.anim.pose.set_many",
            "last_accepted_log",
            '" accepted "',
            "pcall(vise.anim.pose.clear_all)",
            "vise.on_unload(function()",
            "packet.handle,",
            "weight = 1.0",
            "additive = false",
            "ttl_ms = 250",
        )
        for needle in required:
            with self.subTest(needle=needle):
                self.assertIn(needle, self.source)

    def test_bounds_and_buffer_decoder_are_present_without_bit32_calls(self) -> None:
        for needle in (
            "local MAX_PACKET_BYTES = 4096",
            "local MAX_POSE_ROWS = 101",
            "local POSE_HEADER_BYTES = 46",
            "local POSE_ROW_BYTES = 36",
            "buffer.create(4)",
            "buffer.writeu32",
            "buffer.readf32",
            "string.byte",
        ):
            with self.subTest(needle=needle):
                self.assertIn(needle, self.source)
        self.assertNotIn("bit32.", self.source)


if __name__ == "__main__":
    unittest.main()
