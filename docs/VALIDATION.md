# Validation record

## Offline proof completed

The initial port passed all of the following after the final native/build-system changes:

- Normal `make -j2 all test` build and test run.
- C++ resource tests: **594 checks**.
- C++ codec tests: **224 checks**.
- Transport, native-argument, deletion-fallback, ammo-failure, and cooperative time-scale tests: passed.
- Python resource/parser/pose-model suite: **31 tests passed** with `GUNFU_SOURCE_ASI` pointing to the hashed original v1.0.4 ASI. Without that optional input, the three original-ASI extraction tests skip.
- Official Luau 0.751 compiler and analyzer: both production scripts passed. The analyzer used a file-local VISE host typed as `any`, so this is not full VISE API validation.
- Official Luau VM dummy scenarios: **6/6 passed**, covering normal spawn/tag/delete, timeout plus late arrival, deletion failure/retry, configuration-failure cleanup, active hot-reload ownership, and cancelled hot-reload late cleanup.
- The same C++/Python/Luau suites passed with **AddressSanitizer and UndefinedBehaviorSanitizer**; no sanitizer finding was reported.

The Python pose-worker tests are explicitly model/source-contract tests. They are not represented as actual VISE runtime tests.

## Final native artifact inspected

The tested normal-build artifact had:

- Format: ELF 64-bit LSB shared object, x86-64, with debug info.
- Size: **2,474,768 bytes**.
- SHA-256: **`95b04c5a08011e3dc558e38129122c307f2dfbdfe496d956f428cc671fa27a90`**.
- Exported definitions: **only `pengvin_mod_entry`**. A linker version script and `--exclude-libs,ALL` prevent static libc++/unwind symbol interposition.
- Needed libraries: `libm.so.6`, `libgcc_s.so.1`, `libc.so.6`, and the ELF loader.
- No `RPATH` or `RUNPATH`; libc++, libc++abi, and libunwind are linked statically.
- Inside the PengVIn container, `ldd` resolved the dependencies under `/usr/lib`.
- Inside that container, Python `ctypes.CDLL(..., mode=RTLD_LOCAL)` successfully loaded the library and resolved `pengvin_mod_entry`.

The container check called **neither** `pengvin_mod_entry` **nor** any game native. It proves dynamic loading only.

## Launcher package check

- The package was installed under PengVIn’s standard `mods/gunfu-pengvin/` packaged-mod directory with `enabled = false`; no enabled override was written.
- The installed `libgunfu.so` hash matches the artifact above, and the installed copy also passed the container `dlopen`/entry-lookup check.
- PengVIn’s inventory implementation discovers `<id>/mod.toml` and stores launcher toggle changes in `.pengvin/state.toml`. The graphical toggle itself was not clicked during this offline check.

## Runtime proof still required

No claim is made yet for actual in-game behavior. The following remain unverified until observed in the title and logs:

1. PengVIn calls the entry point successfully with the supported title timestamp and ABI.
2. VISE discovers and runs both top-level Luau workers without script errors.
3. Dummy spawn, decoration tag, target preference, both facings, deletion, cancellation, timeout/late spawn, deletion retry, and hot reload.
4. All five execution clips and every shot phase, including two-shot clips.
5. Throw/hold/down/up and standing/ground finishing moves, ammunition accounting, and query-failure behavior.
6. Menu opening/closing input consumption, pause pose retention, actor-loss cleanup, release, disable, and shutdown cleanup.
7. Cooperative time-scale save/restore and preservation of a newer external value.
8. Actual active Steam Input virtual-controller input, including any user-mapped back-paddle/grip actions.
9. Animation placement and fidelity against the upstream mod. Sampled local rotations/nlerp and approximate root motion do not establish exact control-rig/IK or physics equivalence.

Use the two-facing practice scenario and checklist in [README.md](../README.md). Close the game before replacing or removing mod/script files, and keep a save backup.
