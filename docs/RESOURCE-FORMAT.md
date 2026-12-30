# Gun Fu v1.0.4 `GFU5` / `GFH1` resource format

## Scope and evidence

This document describes the **packed bytes stored in the PE resources**, not the
pointer-filled structures that the Windows loader builds in memory. It was
derived using static decompilation and static PE/resource inspection only. The
ASI was never executed, loaded as a DLL, or modified.

Primary evidence was the statically cleaned decompilation (analysis artifacts are not bundled):

- `18000c440_FUN_18000c440.c`: `GUNFU_CLIPS` / `GFU5` loader.
- `18000cad0_FUN_18000cad0.c`: `GUNFU_HOLDS` / `GFH1` loader.
- `180005b70_FUN_180005b70.c`: helper that reads a 12-byte-per-item array followed
  by an 8-byte-per-item, per-bone array.
- `180008fb0_FUN_180008fb0.c`: root-position and compressed-quaternion
  interpolation.
- `180008e20_FUN_180008e20.c`: 32-byte control-record interpolation.
- `1800156b0_FUN_1800156b0.c`: quaternion multiplication, establishing component
  order as `x, y, z, w`.
- `18000b0f0_FUN_18000b0f0.c`: shot-descriptor consumption.
- `18000f440_FUN_18000f440.c`: clip metadata and track playback.
- `180010390_FUN_180010390.c`: hold and transition-track playback.
- `180007620_FUN_180007620.c` and `180013da0_FUN_180013da0.c`: pose-grid axis
  lookup, interpolation, and row-major indexing.

The layouts below were also checked against the actual resources. Every array
ends exactly where predicted, and both complete resources are consumed exactly.

### Extracted artifacts

Source ASI:

- Original: v1.0.4 Standalone `mods/GunFu.asi` (not bundled; set `GUNFU_SOURCE_ASI` to inspect it)
- Size: 2,295,808 bytes
- SHA-256: `c00e89585d4223ca27311755e0f1ceb7ec4ee1d99bbd8e0fe9510a9e46506877`

Both resources have PE resource type `10` (`RT_RCDATA`) and language `1033`.

| Resource | Resource RVA | ASI file offset | Size | SHA-256 | Extracted path |
|---|---:|---:|---:|---|---|
| `GUNFU_CLIPS` | `0x077100` | `0x05c900` | 960,808 (`0x0ea928`) | `fd4305c148109f39a22bba0cbc06c4a9a7f7e661c6002496d455ae522c175167` | `resources/GUNFU_CLIPS.gfu5` |
| `GUNFU_HOLDS` | `0x161a28` | `0x147228` | 953,092 (`0x0e8b04`) | `c00f16abd95f56ea570187cdc1cd5a5f91de95fbd9ebfdf48cb6f176a0ceb127` | `resources/GUNFU_HOLDS.gfh1` |

## Common conventions and record types

All integers and floats are **little-endian**. Disk structures are packed:
there is no alignment padding between headers, arrays, or records. In
particular, pointer alignment padding visible in the decompiled runtime structs
is not present in the resource.

Notation used below:

- `B`: bone count from the resource header.
- `A`: a clip's base-frame count, or a grid's A-axis count as explicitly stated.
- `N`: a hold's frame count.
- `F`: the global phase/transition frame count.
- `S`: active shot count.
- `P(N, B) = N * (12 + 8*B)`: byte size of one pose track.
- Offsets are relative to the start of the resource unless explicitly described
  as relative to a record.

### Fixed byte strings

Name fields are fixed-width byte arrays, not length-prefixed strings. The
original code uses them as C strings, so the first NUL terminates the consumed
text. The loaders do **not** validate NUL termination, text encoding, or bytes
after the first NUL. The Python parser preserves the raw bytes;
`decode_fixed_bytes()` applies the first-NUL rule only when text is requested.

### Root position: 12 bytes

| Offset | Type | Meaning |
|---:|---|---|
| `+0` | `float32` | Root translation X |
| `+4` | `float32` | Root translation Y |
| `+8` | `float32` | Root translation Z |

`FUN_180008fb0` reads exactly these three floats and linearly interpolates them.
The game's coordinate handedness and any external unit conversion remain a
consumer-side concern; see [Uncertainties](#uncertainties).

### Compressed bone rotation: 8 bytes

| Offset | Type | Meaning |
|---:|---|---|
| `+0` | `int16` | Quaternion X |
| `+2` | `int16` | Quaternion Y |
| `+4` | `int16` | Quaternion Z |
| `+6` | `int16` | Quaternion W (scalar) |

The actual data is consistent with unit quaternions multiplied by approximately
32,767 and rounded to signed 16-bit integers. For example, an identity rotation
is stored as `(0, 0, 0, 32767)`. The original interpolation code converts the
integers to floats, interpolates them, and normalizes the result; it does not
need a separate fixed-scale division because that scale cancels during
normalization. Zero or non-finite quaternions are not rejected by the resource
loader. The Python parser returns raw integers with `rotation()` and normalizes
only when `unit_quaternion()` is called.

### Pose track: split position and rotation arrays

A pose track with `N` frames and `B` bones is **not** an array of interleaved
frame structs. Its disk order is:

1. `positions[N]`: `N * 12` bytes, one root position per frame.
2. `rotations[N][B]`: `N * B * 8` bytes, frame-major and bone-minor.

Thus rotation `(frame, bone)` is at track-relative offset:

```text
N*12 + (frame*B + bone)*8
```

Total size: `P(N, B) = N*12 + N*B*8 = N*(12 + 8*B)` bytes.

The bone index maps through the resource's `bone_ids[B]` table. The table holds
32-bit game bone identifiers/hashes; it is not a list of animation-frame indices.

### Shot descriptor: 12 bytes

This record is shared by GFU5 clips and GFH1 holds.

| Offset | Type | Meaning |
|---:|---|---|
| `+0` | `float32` | Shot/phase time, in seconds in the playback code |
| `+4` | `uint32` | Target bone identifier/hash |
| `+8` | `int32` | Shot type; `1` selects the special-shot branch |

`FUN_180000b0f0` compares the bone identifier with game bone hashes including
`SKEL_Head`, `SKEL_R_Thigh`, and `SKEL_L_Thigh`. It tests `shot_type == 1`; other
values take the non-1 path. Actual resources use only `0` and `1`, but the loader
does not enforce that range. Shot times are compared with the playback clock by
the callers. The loader does not validate finite values, monotonic times, bone
IDs, or shot types.

### Rig control: 32 bytes

| Offset | Type | Meaning |
|---:|---|---|
| `+0` | `float32` | `values[0]`: control weight/enable |
| `+4` | `float32` | `values[1]`: scale input |
| `+8` | `float32` | `values[2]`: directional/control input |
| `+12` | `float32` | `values[3]`: directional/control input |
| `+16` | `float32` | Quaternion X |
| `+20` | `float32` | Quaternion Y |
| `+24` | `float32` | Quaternion Z |
| `+28` | `float32` | Quaternion W (scalar) |

`FUN_180008e20` linearly interpolates all eight floats and then normalizes only
the second four-float group. `FUN_180014180` establishes the partial semantics
of `values[0..3]` shown above. Their complete physical meaning is not recovered;
the raw values should be preserved. The second group uses the same `x,y,z,w`
quaternion convention as the compressed bone rotations.

### Scalar pair: 8 bytes

| Offset | Type | Meaning |
|---:|---|---|
| `+0` | `float32` | Player-associated scalar |
| `+4` | `float32` | Target-associated scalar |

GFH1 hold playback interpolates the two components independently and passes them
to the separate player and target pose-application paths. Their precise physical
units are uncertain; they are not quaternion data.

## `GFU5` — `GUNFU_CLIPS`

### Resource header

| Offset | Size | Type | Field | Original validation |
|---:|---:|---|---|---|
| `0x00` | 4 | bytes | Magic `GFU5` (`47 46 55 35`) | Exact match; at least 16 bytes required |
| `0x04` | 4 | `uint32` | `B`, bone count | `1..128` |
| `0x08` | 4 | `uint32` | `C`, clip count | `1..32` |
| `0x0c` | 4 | `uint32` | `F`, frames in each per-shot track | `2..300` |
| `0x10` | `4*B` | `uint32[B]` | Bone identifiers, in rotation-array order | Bounds-checked; no uniqueness/nonzero check |

The first clip starts at `0x10 + 4*B`. In v1.0.4, `B=101`, `C=5`, `F=48`, so the
first clip starts at `0x1a4`.

### Clip header: fixed 132 bytes (`0x84`)

| Record offset | Size | Type | Field | Original validation / use |
|---:|---:|---|---|---|
| `0x00` | 16 | bytes | Clip identifier | Fixed bytes; used as a C string |
| `0x10` | 24 | bytes | Display-name storage | C string begins at `+0x10`; see uncertainty note below |
| `0x28` | 4 | `uint32` | Orientation/selection class | Unsigned value must be `0..1`; compared with caller's facing test |
| `0x2c` | 4 | `uint32` | `A`, base-track frame count | `2..1000` |
| `0x30` | 4 | `float32` | Base-playback duration | Playback clamps time to this value and uses 30 fps |
| `0x34` | 4 | `float32` | Placement/distance scalar | Used in target-placement calculations; exact semantics uncertain |
| `0x38` | 4 | `uint32` | `S`, active shot count | `1..6`; also used by clip-selection/ammo logic |
| `0x3c` | `12*6` | `Shot[6]` | Shot slots | First `S` are active; all six slots occupy disk space |

The display-name storage is 24 bytes in the shared runtime metadata layout.
Only the first-NUL string at `+0x10` is consumed. The actual resource has zero
bytes after each terminator. Static evidence cannot prove whether the original
source declared `char[24]` or a smaller array followed by two 32-bit fields, so
the parser preserves all 24 bytes without assigning meanings to the final eight.
Unused shot slots are also preserved. They are zero in v1.0.4 but are not checked
by the loader.

### Clip body array order

Immediately after the 132-byte header:

| Order | Data | Count | Byte size |
|---:|---|---|---:|
| 1 | Player base positions | `A` | `12*A` |
| 2 | Player base rotations | `A*B` | `8*A*B` |
| 3 | Target base positions | `A` | `12*A` |
| 4 | Target base rotations | `A*B` | `8*A*B` |
| 5 | Base rig controls | `A` | `32*A` |
| 6 | Player shot-0 positions | `F` | `12*F` |
| 7 | Player shot-0 rotations | `F*B` | `8*F*B` |
| 8 | Target shot-0 positions | `F` | `12*F` |
| 9 | Target shot-0 rotations | `F*B` | `8*F*B` |
| 10 | Shot-0 rig controls | `F` | `32*F` |
| ... | Repeat orders 6–10 for each active shot | `S` times | ... |

Items 1–2 form one player base pose track, items 3–4 one target base pose track,
and each repeated group forms one player track, one target track, and one control
track. Player/target order is established by their distinct playback output
buffers in `FUN_18000f440` and `FUN_180010390`.

A clip's total disk size is:

```text
132 + 2*P(A,B) + 32*A + S*(2*P(F,B) + 32*F)
```

The complete resource size is:

```text
16 + 4*B + sum(clip_size for all C clips)
```

plus any trailing bytes that a lenient reader chooses to accept.

### Verified v1.0.4 clip map

| Clip | Identifier | Header offset | Byte size | End offset | `A` | `S` | Orientation |
|---:|---|---:|---:|---:|---:|---:|---:|
| 0 | `head_off` | `0x01a4` | `0x21814` | `0x219b8` | 34 | 1 | 0 |
| 1 | `over_the_hip` | `0x219b8` | `0x2dc04` | `0x4f5bc` | 64 | 1 | 0 |
| 2 | `leg_and_head` | `0x4f5bc` | `0x41584` | `0x90b40` | 64 | 2 | 0 |
| 3 | `behind_you` | `0x90b40` | `0x30334` | `0x0c0e74` | 70 | 1 | 0 |
| 4 | `on_your_knees` | `0x0c0e74` | `0x29ab4` | `0x0ea928` | 54 | 1 | 1 |

The final end offset equals the 960,808-byte resource size.

## `GFH1` — `GUNFU_HOLDS`

GFH1 depends on GFU5. The original loader requires GFU5 to have loaded first,
requires the same bone count, and compares the entire bone-ID array with
`memcmp`. `parse_pair()` enforces this automatically; `parse_gfh1()` accepts an
optional `expected_bone_ids` argument for the same check.

### Resource header

| Offset | Size | Type | Field | Original validation |
|---:|---:|---|---|---|
| `0x00` | 4 | bytes | Magic `GFH1` (`47 46 48 31`) | Exact match; at least 20 bytes required |
| `0x04` | 4 | `uint32` | `B`, bone count | Must equal GFU5's `B` (therefore `1..128` in a valid pair) |
| `0x08` | 4 | `uint32` | Hold count | Exactly `5` |
| `0x0c` | 4 | `uint32` | `F`, transition-track frame count | `2..1000` |
| `0x10` | 4 | `float32` | Shared placement/distance scalar | Copied to each hold's runtime placement field; no range/finite check |
| `0x14` | `4*B` | `uint32[B]` | Bone identifiers | Must exactly match GFU5's table |

The first hold starts at `0x14 + 4*B`. In v1.0.4, `B=101`, `F=120`, the shared
placement value is `0.95f`, and the first hold starts at `0x1a8`.

### Hold header: fixed 52 bytes (`0x34`)

| Record offset | Size | Type | Field | Original validation / use |
|---:|---:|---|---|---|
| `0x00` | 16 | bytes | Hold name | Fixed bytes; actual names are informational, not validated |
| `0x10` | 4 | `uint32` | `N`, hold frame count | `2..1000` |
| `0x14` | 4 | `float32` | Hold duration/end time | Playback clock threshold; no finite/range check |
| `0x18` | 4 | `uint32` | `S`, active shot count | Unsigned value must be `0..2` |
| `0x1c` | `12*2` | `Shot[2]` | Shot slots | First `S` are active; both slots occupy disk space |

The hold body then has this exact order:

| Order | Data | Count | Byte size |
|---:|---|---|---:|
| 1 | Player positions | `N` | `12*N` |
| 2 | Player rotations | `N*B` | `8*N*B` |
| 3 | Target positions | `N` | `12*N` |
| 4 | Target rotations | `N*B` | `8*N*B` |
| 5 | Rig controls | `N` | `32*N` |
| 6 | Scalar pairs | `N` | `8*N` |

A hold's total disk size is:

```text
52 + 2*P(N,B) + 32*N + 8*N
= 52 + N*(64 + 16*B)
```

There is no four-byte disk padding after this 52-byte header. The four bytes of
alignment visible before pointers in the loader's 0x68-byte runtime hold struct
are runtime-only. Similarly, the loader moves the two shot descriptors to offset
`0x3c` in its expanded 0x1a0-byte runtime object; their **disk** offset remains
`0x1c` as specified above.

### Two trailing throw-grid records

Exactly two variable-size grid records follow the five holds. There is no grid
count field; the count is fixed by the loader.

| Record offset | Size | Type | Field | Original validation / use |
|---:|---:|---|---|---|
| `+0` | 4 | `uint32` | `A`, A-axis count | `2..100` |
| `+4` | 4 | `uint32` | `B_axis`, B-axis count | `2..100` |
| `+8` | `4*A` | `float32[A]` | A-axis coordinates | Used to locate/interpolate grid cells |
| next | `4*B_axis` | `float32[B_axis]` | B-axis coordinates | Used to locate/interpolate grid cells |
| next | `P(F,B)` | pose track | Player transition track | `F` frames and the resource's `B` bones |
| next | `P(F,B)` | pose track | Target transition track | `F` frames and the resource's `B` bones |
| next | `P(A*B_axis,B)` | pose track | Pose grid | One pose per `(a,b)` cell |
| next | 32 | `RigControl` | Single grid control | Not an array |

To avoid confusing the bone count `B` with the grid's B-axis count, the grid
formula below calls the latter `D`:

```text
grid_size = 8 + 4*A + 4*D + 2*P(F,B) + P(A*D,B) + 32
```

The pose-grid index is row-major with A as the fastest-changing coordinate:

```text
grid_index(a, b) = b*A + a
0 <= a < A
0 <= b < D
```

`FUN_180007620` explicitly computes `A*b + a`, interpolates along A for adjacent
B rows, and then blends between those rows. The actual axis values are
radian-scale angular coordinates and are compared with `atan2`-derived direction
angles in `FUN_180013da0`. They are ascending in v1.0.4, but the loader does not
check finiteness, units, uniqueness, or monotonicity. Exact axis labels are a
consumer-side convention; the format-safe names are simply A axis and B axis.
Grid record index `0`/`1` is selected by the caller's ground-state flag.

### Verified v1.0.4 hold and grid map

| Record | Name / geometry | Start | Byte size | End | Frames / counts |
|---|---|---:|---:|---:|---|
| Hold 0 | `throw` | `0x001a8` | `0x14854` | `0x149fc` | `N=50`, `S=0` |
| Hold 1 | `execute_s` | `0x149fc` | `0x0c514` | `0x20f10` | `N=30`, `S=2` |
| Hold 2 | `down` | `0x20f10` | `0x113d4` | `0x322e4` | `N=42`, `S=0` |
| Hold 3 | `execute_g` | `0x322e4` | `0x0df54` | `0x40238` | `N=34`, `S=2` |
| Hold 4 | `up` | `0x40238` | `0x0c514` | `0x4c74c` | `N=30`, `S=0` |
| Grid 0 | standing/ground-flag-0 grid | `0x4c74c` | `0x531f4` | `0x9f940` | `A=25`, `D=7`, 175 poses |
| Grid 1 | ground-flag-1 grid | `0x9f940` | `0x491c4` | `0x0e8b04` | `A=25`, `D=5`, 125 poses |

The final end offset equals the 953,092-byte resource size. The complete resource
size is:

```text
20 + 4*B + sum(five hold sizes) + sum(two grid sizes)
```

with no trailing bytes accepted by the original loader.

## Timing and playback facts relevant to a native port

- The clip/transition playback code uses a 30.0 fps constant (`0x41f00000` at
  image VA `0x180043a88`). Base clip frame selection uses the clip duration and
  base frame count; per-shot and transition tracks contain `F` frames.
- Base and per-shot tracks have separate player and target streams. Their order
  in this document is the actual disk order, not an arbitrary naming choice.
- Root positions are linearly interpolated. Compressed bone quaternions are
  interpolated with sign correction and normalized. Control quaternions are
  interpolated and normalized; the first four control floats are only linearly
  interpolated.
- Shot descriptors refer to bone hashes, not bone-array indices. A native port
  must map both the resource's `bone_ids` and shot bone hashes to its own skeleton.
- Hold names and clip names do not drive binary parsing. Hold behavior is selected
  by record index in the original code, so record order must be preserved.

## Validation rules and parser safety

### Checks present in the original loaders

- Magic and minimum header sizes.
- All count ranges listed in the tables above.
- GFU5 orientation `0..1`.
- GFH1's fixed five holds, fixed two grids, and exact GFU5 bone-table match.
- Bounds checks before every header, position array, rotation array, control
  array, scalar array, axis array, and grid control.
- GFH1 requires the final cursor to equal the resource size.

### Checks deliberately not invented from the actual data

The original loaders do not reject:

- non-finite floats or NaNs;
- zero-length/non-unit quaternions;
- duplicate or zero bone IDs;
- unterminated/non-ASCII names or nonzero name-padding bytes;
- non-monotonic shot times or grid axes;
- inactive shot slots with nonzero contents;
- shot types other than `0` and `1`;
- GFU5 bytes trailing the last expected clip (there is no final equality check in
  `FUN_18000c440`).

The actual v1.0.4 resources have no GFU5 trailing bytes and no GFH1 trailing bytes.

### Python parser behavior

`gunfu_resources.py` uses only the standard library:

- It takes an immutable snapshot of the input and checks every slice against the
  actual byte length before creating it.
- Count ranges are checked before array-size products. Large tracks remain
  `memoryview` slices; the parser does not allocate Python objects for every frame
  or bone. Only bounded small arrays (at most 128 bone IDs, 100 axis values, six
  shot slots, 32 clips) are materialized as tuples.
- `parse_gfu5()` rejects trailing bytes by default. Its explicit
  `allow_trailing=True` option reproduces the original GFU5 leniency and stores
  the ignored bytes in `Gfu5.trailing`.
- `parse_gfh1()` always requires exact consumption. `parse_pair()` always checks
  the shared bone table.
- The standalone GFH1 parser applies `B=1..128`, which the original obtains
  indirectly through its mandatory GFU5 match.
- Float and quaternion contents are otherwise preserved rather than subjected to
  new format restrictions. Normalization and text decoding happen on demand and
  can raise `ValueError`/`UnicodeDecodeError` for values the binary loader accepted.
- `FormatError.offset` is relative to the start of the extracted resource.

## Uncertainties

The byte layout, array order, counts, and size formulas are exact and tested.
The following semantics are intentionally not overstated:

1. **Clip display-name declaration:** 24 bytes are present at clip `+0x10` in the
   shared metadata layout, but only the first-NUL C string is consumed. A source
   declaration of `char[24]` versus a shorter array plus two scalar fields cannot
   be proven from the binary. All 24 bytes are preserved.
2. **Placement/distance scalar:** GFU5 clip `+0x34` and GFH1 header `+0x10` feed
   target-placement calculations and occupy the same runtime metadata position.
   Their precise physical definition is not fully recovered.
3. **Control `values[0..3]`:** weight/enable, scale, and two directional inputs
   are established, but complete units and coordinate conventions are not.
4. **Hold scalar pairs:** player/target association and independent interpolation
   are established; precise physical units are not.
5. **Grid axis labels:** actual values and `atan2` consumers show angular
   coordinates, but exact axis names and wrapping rules belong to playback code.
6. **Coordinates and hashing:** root-position coordinate handedness/external unit
   conversion and the game's bone-hash algorithm were not needed to derive these
   resources and are not specified here. Use the stored 32-bit IDs for matching.
7. **Orientation geometry:** the field is a validated two-class selection value
   compared with a caller-side facing test. v1.0.4 uses `1` only for
   `on_your_knees`; this document does not generalize the geometric sign beyond
   that evidence.

## Reproduction and API

```bash
# Run from the repository root. Extraction writes only under ./resources and
# re-hashes the ASI; the ASI is parsed as data and is never executed.
GUNFU_SOURCE_ASI=/path/to/original/GunFu.asi python3 tools/extract_resources.py

# Human-readable summaries and GFU5/GFH1 bone-table cross-check.
python3 tools/gunfu_resources.py resources/GUNFU_CLIPS.gfu5
python3 tools/gunfu_resources.py resources/GUNFU_HOLDS.gfh1 \
  --clips resources/GUNFU_CLIPS.gfu5

# Synthetic boundary tests plus actual-resource tests. With GUNFU_SOURCE_ASI
# set, the three read-only original-ASI extraction tests also run.
GUNFU_SOURCE_ASI=/path/to/original/GunFu.asi \
  python3 -m unittest discover -s tests -v
```

Basic parser use:

```python
from pathlib import Path
from tools.gunfu_resources import parse_pair

root = Path("resources")
clips, holds = parse_pair(
    (root / "GUNFU_CLIPS.gfu5").read_bytes(),
    (root / "GUNFU_HOLDS.gfh1").read_bytes(),
)

clip = clips.clips[0]
position = clip.player_base.position(0)       # three floats
raw_xyzw = clip.player_base.rotation(0, 0)   # four signed int16 values
unit_xyzw = clip.player_base.unit_quaternion(0, 0)
shot_player_track = clip.player_shots[0]      # F-frame PoseTrack

hold = holds.holds[1]
hold_scalar_pair = hold.scalars.get(0)

grid = holds.grids[0]
frame_index = grid.grid_index(a=1, b=1)       # b*A + a
cell_position = grid.grid.position(frame_index)
```

Implementation and test paths:

- `tools/gunfu_resources.py`
- `tools/extract_resources.py`
- `tests/test_gunfu_resources.py`
- `resources/manifest.json` (generated by extraction)
- `resources/gfu5-summary.json` and `resources/gfh1-summary.json` (generated summaries)
