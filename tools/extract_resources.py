#!/usr/bin/env python3
"""Extract Gun Fu's GFU5/GFH1 RT_RCDATA resources without executing the PE.

Only Python file reads and PE data-structure parsing are used.  The source ASI
is never memory-mapped as an executable, loaded, or modified.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import struct
import tempfile
from typing import Iterator, Sequence


RT_RCDATA = 10
RESOURCE_NAMES = ("GUNFU_CLIPS", "GUNFU_HOLDS")
OUTPUT_NAMES = {
    "GUNFU_CLIPS": "GUNFU_CLIPS.gfu5",
    "GUNFU_HOLDS": "GUNFU_HOLDS.gfh1",
}
ROOT = Path(__file__).resolve().parents[1]
DEFAULT_SOURCE = Path(os.environ.get("GUNFU_SOURCE_ASI") or (ROOT / "GunFu.asi"))
DEFAULT_OUTPUT = ROOT / "resources"


class PEError(ValueError):
    """The input is not a safely parseable PE resource container."""


@dataclass(frozen=True)
class Section:
    name: str
    virtual_address: int
    virtual_size: int
    raw_offset: int
    raw_size: int


@dataclass(frozen=True)
class Resource:
    type_key: tuple[str, int | str]
    name_key: tuple[str, int | str]
    language_key: tuple[str, int | str]
    rva: int
    file_offset: int
    data: bytes

    @property
    def language(self) -> int | str:
        return self.language_key[1]


class PEImage:
    """Minimal bounds-checked PE32/PE32+ and resource-directory reader."""

    def __init__(self, data: bytes | bytearray | memoryview):
        self.data = bytes(data)
        self.sections: list[Section] = []
        self.resource_rva = 0
        self.resource_size = 0
        self.machine = 0
        self._parse_headers()

    def _require(self, offset: int, size: int, what: str) -> None:
        if offset < 0 or size < 0 or offset > len(self.data) or size > len(self.data) - offset:
            raise PEError(f"truncated {what} at file offset {offset:#x}")

    def _u16(self, offset: int, what: str) -> int:
        self._require(offset, 2, what)
        return struct.unpack_from("<H", self.data, offset)[0]

    def _u32(self, offset: int, what: str) -> int:
        self._require(offset, 4, what)
        return struct.unpack_from("<I", self.data, offset)[0]

    def _parse_headers(self) -> None:
        self._require(0, 64, "DOS header")
        if self.data[:2] != b"MZ":
            raise PEError("missing MZ signature")
        pe_offset = self._u32(0x3C, "e_lfanew")
        self._require(pe_offset, 24, "PE and COFF headers")
        if self.data[pe_offset:pe_offset + 4] != b"PE\0\0":
            raise PEError("missing PE signature")
        coff = pe_offset + 4
        self.machine = self._u16(coff, "COFF machine")
        section_count = self._u16(coff + 2, "COFF section count")
        optional_size = self._u16(coff + 16, "COFF optional-header size")
        optional = coff + 20
        self._require(optional, optional_size, "optional header")
        if optional_size < 2:
            raise PEError("empty optional header")
        magic = self._u16(optional, "optional-header magic")
        if magic == 0x20B:
            directory_offset = optional + 112
        elif magic == 0x10B:
            directory_offset = optional + 96
        else:
            raise PEError(f"unsupported optional-header magic {magic:#x}")
        resource_entry = directory_offset + 2 * 8  # Data directory index 2: .rsrc.
        self._require(resource_entry, 8, "resource data-directory entry")
        if resource_entry + 8 > optional + optional_size:
            raise PEError("optional header has no resource data-directory entry")
        self.resource_rva = self._u32(resource_entry, "resource RVA")
        self.resource_size = self._u32(resource_entry + 4, "resource size")

        section_table = optional + optional_size
        self._require(section_table, section_count * 40, "section table")
        for index in range(section_count):
            offset = section_table + index * 40
            raw_name = self.data[offset:offset + 8].rstrip(b"\0")
            name = raw_name.decode("ascii", "backslashreplace")
            self.sections.append(
                Section(
                    name,
                    self._u32(offset + 12, "section RVA"),
                    self._u32(offset + 8, "section virtual size"),
                    self._u32(offset + 20, "section raw offset"),
                    self._u32(offset + 16, "section raw size"),
                )
            )

    def rva_to_offset(self, rva: int, size: int = 1) -> int:
        if size < 0:
            raise PEError("negative RVA mapping size")
        for section in self.sections:
            if rva < section.virtual_address:
                continue
            delta = rva - section.virtual_address
            mapped_size = max(section.virtual_size, section.raw_size)
            if delta > mapped_size or size > mapped_size - delta:
                continue
            if delta > section.raw_size or size > section.raw_size - delta:
                continue
            offset = section.raw_offset + delta
            self._require(offset, size, f"RVA {rva:#x}")
            return offset
        raise PEError(f"RVA {rva:#x} (size {size}) is not backed by section raw data")

    def _resource_offset(self, relative: int, size: int, what: str) -> int:
        if self.resource_rva == 0:
            raise PEError("PE has no resource directory")
        # Resource-directory strings and entries use offsets relative to the
        # resource root, not RVAs.  Check the declared resource bounds as well
        # as the underlying section mapping.
        if relative > self.resource_size or size > self.resource_size - relative:
            raise PEError(f"{what} lies outside the declared resource directory")
        return self.rva_to_offset(self.resource_rva + relative, size)

    def _resource_name(self, relative: int) -> str:
        offset = self._resource_offset(relative, 2, "resource-name length")
        length = self._u16(offset, "resource-name length")
        byte_length = length * 2
        offset = self._resource_offset(relative + 2, byte_length, "resource-name text")
        raw = self.data[offset:offset + byte_length]
        try:
            return raw.decode("utf-16le", "strict")
        except UnicodeDecodeError as exc:
            raise PEError(f"invalid UTF-16LE resource name at {offset:#x}") from exc

    def _directory(self, relative: int) -> list[tuple[tuple[str, int | str], int, bool]]:
        offset = self._resource_offset(relative, 16, "resource directory")
        named = self._u16(offset + 12, "named-resource count")
        by_id = self._u16(offset + 14, "ID-resource count")
        count = named + by_id
        entries_offset = self._resource_offset(relative + 16, count * 8, "resource entries")
        result = []
        for index in range(count):
            entry = entries_offset + index * 8
            raw_name = self._u32(entry, "resource-entry name")
            raw_target = self._u32(entry + 4, "resource-entry target")
            if raw_name & 0x80000000:
                key: tuple[str, int | str] = ("name", self._resource_name(raw_name & 0x7FFFFFFF))
            else:
                key = ("id", raw_name)
            result.append((key, raw_target & 0x7FFFFFFF, bool(raw_target & 0x80000000)))
        return result

    def resources(self) -> Iterator[Resource]:
        """Yield the standard type/name/language resource tree, rejecting cycles."""

        active: set[int] = set()
        visited: set[int] = set()

        def walk(relative: int, depth: int, path: list[tuple[str, int | str]]) -> Iterator[Resource]:
            if depth > 2:
                raise PEError("resource tree exceeds type/name/language depth")
            if relative in active:
                raise PEError(f"cycle in resource directory at {relative:#x}")
            if relative in visited:
                return
            active.add(relative)
            visited.add(relative)
            try:
                for key, target, is_directory in self._directory(relative):
                    child_path = path + [key]
                    if is_directory:
                        if depth == 2:
                            raise PEError("resource language node unexpectedly has a subdirectory")
                        yield from walk(target, depth + 1, child_path)
                    else:
                        if depth != 2 or len(child_path) != 3:
                            raise PEError("resource data entry appears before the language level")
                        entry = self._resource_offset(target, 16, "resource data entry")
                        data_rva = self._u32(entry, "resource data RVA")
                        size = self._u32(entry + 4, "resource data size")
                        file_offset = self.rva_to_offset(data_rva, size)
                        yield Resource(
                            child_path[0],
                            child_path[1],
                            child_path[2],
                            data_rva,
                            file_offset,
                            self.data[file_offset:file_offset + size],
                        )
            finally:
                active.remove(relative)

        if self.resource_rva:
            yield from walk(0, 0, [])


def _sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _atomic_write(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor, temporary_name = tempfile.mkstemp(prefix=path.name + ".", dir=path.parent)
    try:
        with os.fdopen(descriptor, "wb") as handle:
            handle.write(data)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary_name, path)
    except BaseException:
        try:
            os.unlink(temporary_name)
        except FileNotFoundError:
            pass
        raise


def extract_resources(
    source: Path = DEFAULT_SOURCE,
    output_directory: Path = DEFAULT_OUTPUT,
    *,
    language: int | None = None,
) -> dict[str, object]:
    """Extract both named resources and return a JSON-serializable manifest."""

    source = Path(source)
    output_directory = Path(output_directory)
    source_bytes = source.read_bytes()  # The only access mode used for the ASI.
    source_hash = _sha256(source_bytes)
    image = PEImage(source_bytes)

    selected: dict[str, list[Resource]] = {name: [] for name in RESOURCE_NAMES}
    for resource in image.resources():
        if resource.type_key != ("id", RT_RCDATA):
            continue
        if resource.name_key[0] != "name" or resource.name_key[1] not in selected:
            continue
        if language is not None and resource.language_key != ("id", language):
            continue
        selected[str(resource.name_key[1])].append(resource)

    output_directory.mkdir(parents=True, exist_ok=True)
    source_resolved = source.resolve()
    manifest_resources: dict[str, object] = {}
    for name in RESOURCE_NAMES:
        matches = selected[name]
        if len(matches) != 1:
            raise PEError(f"expected one unambiguous {name} resource, found {len(matches)}")
        resource = matches[0]
        output = output_directory / OUTPUT_NAMES[name]
        if output.resolve() == source_resolved:
            raise PEError("refusing to overwrite the source ASI")
        _atomic_write(output, resource.data)
        manifest_resources[name] = {
            "output": str(output),
            "type": RT_RCDATA,
            "language": resource.language,
            "rva": resource.rva,
            "file_offset": resource.file_offset,
            "size": len(resource.data),
            "sha256": _sha256(resource.data),
        }

    manifest: dict[str, object] = {
        "source": str(source),
        "source_size": len(source_bytes),
        "source_sha256": source_hash,
        "machine": image.machine,
        "resources": manifest_resources,
    }
    manifest_bytes = (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode("utf-8")
    manifest_path = output_directory / "manifest.json"
    if manifest_path.resolve() == source_resolved:
        raise PEError("refusing to overwrite the source ASI")
    _atomic_write(manifest_path, manifest_bytes)

    # Re-read and hash the source after all writes to detect any accidental
    # modification.  No source write API is present anywhere in this module.
    if _sha256(source.read_bytes()) != source_hash:
        raise RuntimeError("source ASI changed during read-only extraction")
    return manifest


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=DEFAULT_SOURCE)
    parser.add_argument("--output-directory", type=Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--language", type=int, help="require a numeric resource language ID")
    args = parser.parse_args(argv)
    manifest = extract_resources(args.source, args.output_directory, language=args.language)
    print(json.dumps(manifest, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
