# Provenance and redistribution notes

## Upstream source

- Project: **Gun Fu** by **gunfumastered / Continental Mods**
- Releases: <https://github.com/gunfumastered/gun-fu/releases>
- Version used: **v1.0.4**, superseding the initially requested v1.0.2
- Release: <https://github.com/gunfumastered/gun-fu/releases/tag/v1.0.4>
- Package baseline: **Standalone**, not Kerosene

| Artifact | Size | SHA-256 |
|---|---:|---|
| `GunFu-1.0.4-Standalone.zip` | 829,034 bytes | `035565186bdd8a340d8568d50f76263b3c4e354532ebc98b8db0dd62952fbd9f` |
| Standalone `mods/GunFu.asi` | 2,295,808 bytes | `c00e89585d4223ca27311755e0f1ceb7ec4ee1d99bbd8e0fe9510a9e46506877` |
| `resources/GUNFU_CLIPS.gfu5` | 960,808 bytes | `fd4305c148109f39a22bba0cbc06c4a9a7f7e661c6002496d455ae522c175167` |
| `resources/GUNFU_HOLDS.gfh1` | 953,092 bytes | `c00f16abd95f56ea570187cdc1cd5a5f91de95fbd9ebfdf48cb6f176a0ceb127` |

The two resource files are included because the native port needs them at runtime. The original ASI and ZIP are deliberately not committed. `UPSTREAM-README.txt` is the unmodified upstream Windows readme, retained for attribution and historical context; it does not describe this Linux port.

## Analysis and porting method

- The ASI was inspected only as data. It was never loaded, executed, or modified.
- Static decompilation and disassembly were used to recover behavior, native hashes, resource layouts, and relevant title ABI details.
- `tools/extract_resources.py` performs bounds-checked, read-only PE resource extraction. `tools/gunfu_resources.py` parses the packed GFU5/GFH1 data without loading a PE image.
- The native C++ runtime, packet codecs, Luau pose/dummy workers, and tests form an AI-assisted reconstruction prepared for the repository owner. No upstream endorsement is implied.
- PengVIn cannot load a renamed Windows `.asi`; this port therefore uses a native Linux x86-64 shared object and VISE services rather than copying or renaming the original binary.

See [docs/RESOURCE-FORMAT.md](docs/RESOURCE-FORMAT.md) for the binary layouts and remaining uncertainties, and [README.md](README.md) for playback and cleanup fidelity limits.

## License and notices

The upstream repository provided third-party notices but **no mod `LICENSE`** during this analysis. No new license is asserted for the upstream Gun Fu code, animation resources, or other upstream material, and publication of this repository must not be interpreted as a grant of those rights. Review redistribution permission before distributing the recovered resources further.

- Upstream notices are preserved in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). They include Kerosene/ViceHook/NativeDB notices from the upstream package even though this port uses the Standalone baseline and does not load Kerosene.
- The build statically links LLVM libc++, libc++abi, and libunwind to avoid a build-host dependency in PengVIn’s container. Their upstream license and exceptions are preserved in [LICENSE-llvm.txt](LICENSE-llvm.txt).
- PengVIn and VISE are separate projects with their own terms; this repository does not relicense them.
- No license file is invented for the port as a whole. Applicable rights remain with their respective owners.
