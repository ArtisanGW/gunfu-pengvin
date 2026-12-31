# Validation record

## Current scope: 0.1.0 pre-validation checkpoint

The implementation version is **0.1.0**; **1.0.0** is reserved for the first runtime/visually approved release. The sequential runner is undergoing safety hardening and is not approved for installation. This record applies to the **behavior-preserving Rust rewrite**, not to a completed pose fix. The rewrite intentionally retains the previous sampled-pose submission and root-motion logic. Those poses were visually rejected during the C++ prototype's runtime testing; offline parity does not make them correct. A separate packed-bone/pose investigation and fresh in-game visual approval are still required.

The previously installed `1.0.4-pengvin.3` C++ package has not been replaced by this checkpoint. Earlier C++ runtime results are not presented as Rust runtime proof.

## Offline proof completed

The following commands passed on the Rust checkpoint:

- `rustfmt --edition 2024 --check src/*.rs` for all Gun Fu Rust sources. The vendored upstream SDK is retained unchanged rather than reformatted.
- `cargo clippy --workspace --all-targets --offline -- -D warnings`.
- `cargo test --workspace --all-targets --offline`: **66 Gun Fu tests plus 1 PengVIn SDK ABI test passed**. These cover resource parsing/sampling, packet codecs, native argument packing and failure paths, nearby-ped reads, deletion fallback, transport encoding, HUD layout/visibility, motion math, and cooperative time-scale ownership.
- `cargo build --workspace --release --offline` using only the vendored `pengvin-mod` 0.3.3 path dependency.
- Python discovery: **31 tests run; 28 passed and 3 skipped**. The skips are the optional original-ASI extraction/hash tests when `GUNFU_SOURCE_ASI` is unset. The ASI is parsed as data only and is never executed.
- Official Luau 0.751 compiler and analyzer: both production scripts passed. The analyzer used a file-local VISE host typed as `any`, so this is not full VISE API type validation.
- Official Luau VM dummy scenarios: **6/6 scenario groups passed** (eight reported checkpoints), covering normal spawn/tag/delete, timeout plus late arrival, deletion failure/retry, configuration-failure cleanup, active reload capture/ownership, and cancelled reload capture/late cleanup.

The Python pose-worker tests are model/source-contract tests. They are not actual VISE runtime tests or visual-pose proof. No Rust sanitizer run is claimed here.

An independent C++-versus-Rust review found no unconditional rewrite blocker and no additional concrete divergence in native hashes/argument cells, input edges, target selection, state machines, timing/ammo, normal cleanup, codecs, single-threaded VISE event sequencing, motion math, HUD, or normal resource parsing/ownership.

## Rust release artifact inspected

Checkpoint artifact:

- Path: `target/release/libgunfu.so`.
- Format: ELF 64-bit LSB shared object, x86-64, with debug info.
- Size: **5,840,032 bytes**.
- SHA-256: **`d61e56e134980dec2639cac6357e2d54b12f989ae9e9fd10ab6c532b38d5dfe6`**.
- Exported definitions: **only `pengvin_mod_entry`**.
- Needed libraries: `libgcc_s.so.1`, `libm.so.6`, `libc.so.6`, and the ELF loader.
- No `RPATH` or `RUNPATH`.
- Python `ctypes.CDLL(..., mode=RTLD_LOCAL)` successfully loaded the library on the build host and resolved `pengvin_mod_entry`. The check called **neither** the entry point nor any game native. A PengVIn-container load check remains to be repeated for the final installed artifact.

Resource identity was rechecked:

- `GUNFU_CLIPS.gfu5`: **960,808 bytes**, SHA-256 `fd4305c148109f39a22bba0cbc06c4a9a7f7e661c6002496d455ae522c175167`.
- `GUNFU_HOLDS.gfh1`: **953,092 bytes**, SHA-256 `c00f16abd95f56ea570187cdc1cd5a5f91de95fbd9ebfdf48cb6f176a0ceb127`.

Checkpoint evidence is saved at:

`/var/home/artisan/.local/share/gunfu-pengvin/validation/rust-rewrite-checkpoint.sIDHQ5`

## Port-boundary notes and preserved edge cases

- Normal PengVIn `finish_play` shutdown occurs after the title main thread has joined. If a shutdown callback is off the script thread, Rust skips native time-scale/actor/ammo restoration with an explicit warning instead of making invalid native calls. It still emits pose-clear/dummy-delete events and resets local state. Script-thread shutdown and normal in-tick cleanup retain the prototype path.
- The mechanical port preserves the prototype's config-registration failure sentinel behavior. The SDK defines ID 0 as registration failure while the old accessor sentinel is `u32::MAX`; therefore a failed registration can still lead to a query using ID 0. Successful registration is unaffected. This shared failure-path issue was not silently changed during the rewrite.
- The vendored SDK represents C table entries as bare Rust function pointers. The supported PengVIn host supplies the required non-null entries; alternative hosts that expose nullable entries are outside that representation's safe contract.
- Bundled resource names are ASCII and are unchanged. For custom malformed/non-ASCII resources, Rust's fixed-name `String` representation does not preserve arbitrary C++ bytes exactly. Default constructed tracks also use empty `Arc` storage rather than C++ null `shared_ptr` storage, so their diagnostic category can differ. Parsed production tracks always have shared storage.
- Existing prototype limitations remain intentional in this checkpoint: parsed-but-unused control tracks, approximate actor-state restoration, current ground-state latch, ammo/lethal timing, generation-wrap behavior, and the 101-row pose-packet limit. They are not represented as new Rust fixes.

## Runtime and visual proof still required

1. PengVIn calls the Rust entry point successfully with the supported title timestamp and ABI; both VISE workers are discovered without script errors.
2. The known pose defects are diagnosed and fixed separately. Compare the current script-native bone index with the original packed-FK resolver for the same ped/hash and verify the resulting VISE record/channel, rather than treating accepted packet rows as proof.
3. All five executions and every shot phase, throw/hold/down/up, standing/ground finishes, ammunition failures, and cleanup/menu/pause/actor-loss/disable behavior.
4. Dummy spawn, tag, target preference, both facings, deletion, cancellation, timeout/late spawn, deletion retry, and hot reload with the Rust module.
5. Hideable status HUD and persistent overlay setting, while the menu remains available.
6. Cooperative time-scale save/restore and preservation of a newer external value.
7. Actual Steam Input virtual-controller input, including user-mapped paddle/grip actions.
8. Fresh recordings and explicit visual approval for placement, bone identities, quaternion basis, and motion. Sampled quaternion/nlerp playback does not establish exact procedural control-rig/IK, physics, or root-motion equivalence.

Use the two-facing practice scenario and checklist in [README.md](../README.md). Keep a save/package backup. Close the game before replacement/removal unless PengVIn’s exact supported hot-swap procedure has first been verified for the live installation.
