# Gun Fu PengVIn durable handoff

Updated: **2026-12-31T13:03:09.188Z**.

This file is the working handoff for the Rust pose fix and the new sequential validation runner. Update it after every milestone and before any context compaction. Keep **verified facts** separate from **hypotheses/unresolved questions**. Do not turn an accepted packet, an offline model test, or a static disassembly into a claim of visual/runtime correctness.

## Current status snapshot — 2026-12-31T10:27Z

- The sequential runner implementation exists in uncommitted `src/gunfu.rs`, `src/lib.rs`, `src/validation.rs`, and `src/validation/tests.rs`. It has **not** been installed or runtime-tested.
- Parent review confirmed a stale-progress restart bug. `ValidationRunner::start` now resets the timeout counter and all scenario/dummy/observation progress; regression test `restart_clears_stale_timeout_and_scenario_progress` was added.
- Latest parent checks passed: rustfmt, Clippy `-D warnings`, **80 Gun Fu tests + 1 PengVIn SDK ABI test = 81 passed**. These are offline results only.
- Independent reviewer `/root/runner-code-review` completed at 2026-12-31T10:29Z and found **five high-severity blockers plus three medium findings**. Do not install the current runner. See the detailed review milestone below; fixes and regression tests are now the immediate task.
- No production pose-mapping code has been changed. No fresh runtime/visual pose evidence or user approval exists. Do not install the runner diff as a pose fix.
- Earlier user authorization for live mod hot-swap is limited by the now-verified host procedure: PengVIn explicitly does **not** hot-unload native mods; enable/disable and native library replacement take effect on the next launch. Do not attempt native hot-swap. Disabling unrelated mods still requires backups and the exact supported procedure. Preserve Steam Input, all files/settings, and Agii’s existing `false` value.
- **Checkpoint policy — 2026-12-31T10:39Z:** the user chose **Keep every checkpoint**. Create a local commit at each meaningful checkpoint and push the full history when done; this supersedes the earlier exactly-two-commits delivery limit. Do not commit while a child is mid-edit. Label WIP/NO-GO checkpoints accurately and use the required trailer.
- **Metadata policy — 2026-12-31T10:40Z:** author is **ArtisanGW**. Present this as a standalone implementation **based on [Gun Fu](https://github.com/gunfumastered/gun-fu)** by gunfumastered / Continental Mods; do not require or execute the original ASI. Reset the implementation to **0.1.0** (SemVer form of 0.1); reserve **1.0.0** for the first runtime/visually approved release, then patch/minor/major versioning. Upstream 1.0.4 remains provenance only. Preserve required upstream/third-party notices.
- **Metadata checkpoint verified — 2026-12-31T10:48Z:** a Python/tomllib assertion script passed for author/version in `mod.toml`, `Cargo.toml`, and `Cargo.lock`; README contains the upstream link and 0.1.0/1.0.0 policy; `src/gunfu.rs` contains `GUN FU 0.1.0 - standalone` and `Gun Fu 0.1.0 standalone initialized`. `git diff --check` also passed. These edits remain uncommitted while the runner child is mid-edit; do not make a partial/racing checkpoint commit.
- **Capture review update:** the simpler script-name/file-correlation proposal was rejected at `/root/vise-capture-design` turn 2. Exact versioned caller context and a mandatory two-lane in-worker allowlist are required; see the capture milestone below. No capture implementation has been installed or run.
- **Capture isolation correction — 2026-12-31T10:55Z:** `/root/vise-capture-build` had copied `gunfu-temp` from the actively edited main working tree. The parent ordered it to discard/quarantine any mixed artifacts, recreate `gunfu-temp` from a read-only `git archive de1a464`, and reapply only capture-specific changes. Verify no `src/validation.rs` or runner WIP exists and diff against a fresh archive before any build/install. The main repository remains untouched by that child. A later explicit check found no `gunfu-temp/src/validation.rs`; this is only a clean-tree check, not a build/test pass.
- **Runner hardening child report — 2026-12-31T11:11Z; parent verification pending:** `/root/runner-hardening` completed and reports B1-B5/M1-M3 addressed: staged lethal context gates, expectation-driven start, retained cleanup/retry with observed removal, shared outer cancellation, tri-state native queries and invocation-gated counters, UNVERIFIED shot attribution, host/menu-only chord triggers, unwind ownership restoration, transform readback, and serial-scoped D2 dummy deletion with Luau sole ownership. Child-reported offline checks: rustfmt/Clippy/diff-check passed; **109 Gun Fu + 1 SDK = 110 Rust tests**, Python **31 run/28 passed/3 skipped**, Luau **2 scripts compiled/analyzed and 7/7 VM scenarios**. These are not parent-reproduced results and not runtime/visual/Steam Input proof. Parent must inspect the diff, rerun all suites, and obtain independent review before a checkpoint commit or installation. Native shot/lethal attribution and some flag/off-script restoration remain explicitly UNVERIFIED.
- **Parent-independent offline verification — 2026-12-31T11:13Z:** reran `rustfmt --edition 2024 --check src/*.rs`, workspace/all-target Clippy with `-D warnings`, all Rust tests, Python discovery, and `tests/run_luau_tests.py`; all passed. Exact results: **109 Gun Fu + 1 PengVIn ABI = 110 Rust tests passed**, Python **31 run: 28 passed/3 skipped** (original-ASI tests intentionally unset), official Luau compile/analyzer **2 scripts OK**, and **7/7 VM scenario groups passed** (normal, timeout/late arrival, deletion retry, serial scope/stale/reuse, config failure, active reload, cancelled reload). `git diff --check` passed. Independent `/root/runner-hardening-review` is in flight; no commit/installation yet. These remain offline results, not runtime/visual/native-shot proof.
- **Latest independent runner review — NO-GO, recorded 2026-12-31T11:22Z:** `/root/runner-hardening-review` completed after the parent's 110-test run and confirmed three HIGH blockers; the current runner is not approved for a WIP checkpoint commit or installation. (1) `ValidationRunner::prepare` emits D1 before assigning `self.dummy_requested`; a post-acceptance panic can lose the only runner serial, and Runtime's marker is not merged into every abort/cleanup path. Required regression: driver accepts D1 then panics before returning; cleanup must emit D2 for that exact serial and remove a late arrival. (2) Unobserved requests collapse to a default-handle identity and then `exists=Some(false)`; transport-only D2 success plus quiet time can be logged as `observed-removal`/COMPLETE although no worker terminal acknowledgement or removal occurred. Unknown handles must remain Unknown, cleanup pending/FAIL until observed removal or a separately reviewed durable worker handoff, late valid handles must be reconciled by serial with D2 reissued, and D2-before-D1/worker-reload cases need tests. Worker timeout is not deletion acknowledgement. (3) Native reload resets `dummy_request_serial` and allocation restarts at 1 while Luau hot state retains active/cancelled serial 1; delayed old D2 and new D1 can collide or cross-delete. A native+Luau reload regression and serial-limit fail-closed test are required. The existing test `unobserved_spawn_cleanup_requires_worker_timeout_and_retains_worker_ownership` currently codifies the unsafe early finalization and must be changed.
- **Serial recovery design review — NO-GO for the unchanged proposal, received 2026-12-31T11:34Z:** `/root/runner-serial-design-review` rejected numeric high-water + persisted floor + ready flag as an unsafe reload/terminal protocol. It requires pre-emit recovery and exact outstanding-request journaling; worker cancellation memory/tombstones for D2-before-D1; no readiness/terminal meaning from numeric status; explicit Unknown cleanup with no quiet-time success; verified single-writer durable persistence if floors are used; codec range alignment; and independently contained shutdown recovery. It also flagged off-script active-sequence recovery being dropped after best-effort D2 and invalid-handle-as-false in `Natives::exists_checked` / actor cleanup. No part of that protocol has been implemented. A follow-up was sent at 11:35Z with newly verified no-native-reload host evidence and a narrower bounded-journal/worker-high-water design.
- **Runner follow-up review — still NO-GO, received 2026-12-31T11:47Z:** the no-live-native-reload contract is sufficient to eliminate persistent floors/boot IDs/cross-native journals for allocation, but three HIGH issues remain. (1) Supported VISE script `removed`/re-add destroys worker ownership while native Runtime/world survive; declare it unsupported and add fail-closed lifecycle detection/latch or design a reviewed generation handshake. Watched `reload` is distinct. (2) Worker high-water alone does not clean older asynchronous spawns: received pending D1(1), dropped/refused D1(2), later D2(2), then result 1 can activate dummy 1 because exact D2(2) does not cancel request 1. Outer emit success hides inner VISE drops. Every manual delete, validation abort/cleanup, and shutdown must reconcile the complete unresolved journal. (3) Unknown handoff must have a live recovery owner that continues full-journal D2/observation, blocks all new D1, and remains active after runner FAIL/UNVERIFIED; passive serials plus inactive runner are unsafe. Unknown has no quiet-time success; full game restart is the escape. The reviewer also requires journal insertion before recovery slot/emit with no rollback/eviction, independent shutdown containment, codec MAX alignment, invalid-handle `None`, and real host integration tests. Same-sender FIFO was observed but drops are confirmed; arbitrary reordering was not established. No fixes from this review have been implemented.
- **Verified PengVIn native-load contract — 2026-12-31T11:36Z:** source `/var/home/artisan/.local/share/PengVIn/versions/179c92924238-152200be/source` at `179c9292` states in `mods/mods.md` **“No hot-unloading”** and in `crates/pengvin-runtime/src/mods/mod.rs:1-4` that libraries stay mapped and `dlclose` is intentionally avoided. Live load near `mod.rs:2470+` requires `MODS.get().is_none()` and sets `MODS` once; `InitEnv::open` near `2410+` wraps `Library` in `ManuallyDrop`. Thus native Runtime recreation with retained Luau state is not a supported live transition; full process restart destroys native, Luau hot state, queues, and world together. Luau watched-script reload remains separate. This evidence may eliminate the proposed persistent serial floor, but the runner remains NO-GO until the follow-up review and fixes land.
- **Confirmed restart feature decision — 2026-12-31T11:38Z:** the user chose **Confirmed Gun Fu action** and authorized **Yes, isolated host change**. Add an explicit Gun Fu menu/action with an unsaved-progress warning and restart only after confirmation; never automatically restart on recovery failure. Develop a minimal PengVIn SDK/runtime/app addition in a separate worktree, reusing the resolution restart path.
- **Running-game authorization — 2026-12-31T11:40Z:** the user subsequently granted **full authorization on the running game**, which is waiting for testing in an isolated location. Eventual checkpointed installation/restart/testing is authorized, with care to avoid a police chase or pedestrian reports. This does not permit blind replacement or automatic recovery-triggered restarts; preserve backups/settings and verify exact processes/artifacts first.
- **Repository transition and preservation checkpoint — 2026-12-31T13:03:09.188Z:** the new active main project is `/var/home/artisan/jason-vvick` with private origin `https://github.com/ArtisanGW/jason-vvick.git`; it currently has no commits. The bone animation tool will **not** be embedded there: the user selected exact separate repository name **`gtavi-bone-tools`**, planned local root `/var/home/artisan/gtavi-bone-tools` and private GitHub `ArtisanGW/gtavi-bone-tools`, with a push for each verified meaningful milestone. The old public GitHub repository was archived, then temporarily unarchived at the user's direction so the complete local main-tree WIP could be committed and pushed **before the final archive**. This handoff is part of that preservation snapshot; the sequential runner remains **NO-GO**, not a working release. Final remote HEAD/archive verification will be recorded outside the repository at `/var/home/artisan/.local/share/gunfu-pengvin/validation/repository-transition-final.json`. The commit covers the main working tree only; linked snapshots, capture workspaces, and other local artifacts remain separate and are enumerated in that final report. Do not continue old-tree development after the final archive.
- **Clean-room plan completed; current derived tree remains NO-GO for rename/integration:** `/root/refactor-planner` turn 2 produced the component/mention audit and replacement → provenance review → modularization → Jason rename sequence. Condensed durable plan: `/var/home/artisan/.local/share/gunfu-pengvin/validation/cleanroom-plan-20261231T125750Z.md` (12,985 bytes; SHA-256 `2e7f2df2e409c066c611b34b5645709c71d6efb1b683255e38578e355d4aa115`). It records 433 main/423 snapshot textual old-name occurrences, derived code/data classifications, current production dependence on both legacy resources, exact line counts, dependency cycle, future rename map, and verification gates. Parent verified main/snapshot resource `cmp` and hashes identical. A fresh implementation agent was started for independent Jason work, then interrupted for repository naming/tool-scope changes; no milestone has been pushed and no old mentions have been scrubbed. Latest scope keeps bone tooling in the separate `gtavi-bone-tools` repository.
- **VISE capture candidate completed offline; runtime/installation review still required:** `/root/vise-capture-build` turn 1 reports a corrected clean `de1a464` capture candidate, not runner WIP, with exactly five Gun Fu file modifications and a singular existing `0x04DA5740` detour/`skip_shared_standin=true`. Final candidate `/tmp/gunfu-vise-capture-vise-gcc-zig238-target-20261231/release/libvise.so`: 32,634,928 bytes, SHA-256 `38dd444eb9f4d6b49dbadd2555a186f298c5ba85276179f6f97413628452ee97`, max GLIBC 2.38. Candidate `/tmp/gunfu-vise-capture-gunfu-zig238-target-20261231/release/libgunfu.so`: 5,995,664 bytes, SHA-256 `425ca7b8b1641b5a2f3ad06374ee635c21afaa8a1d456dfcefa858a0dbb3a506`, only `pengvin_mod_entry`, max GLIBC 2.35. Corrected token-bound profile: `/tmp/gunfu-vise-capture-isolated-profile-corrected-final-20261231` (34 files, exactly `gunfu-pengvin` + `vise` enabled, one unique `gunfu_pose.luau`, both required resources); do not move it or reuse its token elsewhere. Child-reported VISE **176 tests**, isolation **20 groups**, publication **6 groups**, corrected-profile native **3/3**, Gun Fu 69 debug + 69 release, Python 35 passed/3 skipped, Luau 2 scripts and 8/8 groups. Evidence: `/tmp/gunfu-vise-capture-evidence-20261231/final-delivery-summary.json` (SHA-256 `175f31970f661623747484601b8e93bf31bdf8fea1b1009d081858937e390b17`). Superseded/incompatible/quarantined libraries and the incomplete profile must not be staged. **No installation, real launch, runtime capture, visual evidence, pose fix, or user approval has occurred.** Parent diff review and fresh independent runtime/installation review are required before any next-launch staging; practice-dummy coverage is excluded by the one-script profile.
- **Current refactor / Jason vVIck clean-room scope — 2026-12-31T12:40:55.230Z:** the user first asked to implement modularization immediately, then requested project display name **Jason vVIck**, deletion of Gun Fu mentions, and renamed files/comments/README/markdown. After being shown the verified derived-code/resource provenance, the user selected **“Clean-room replacement first”** and slug **`jason-vvick`**. Future identifiers are `jason-vvick` for paths/mod ID, `jason_vvick` for Rust crate/modules, and `libjason_vvick.so`; current animation resources remain byte-identical test fixtures. Derived implementation/assets must be replaced or audited and new provenance verified **before** remaining Gun Fu mentions are removed; do not erase accurate attribution/notices while current bytes still depend on them. The latest “implement already” instruction supersedes the earlier wait-until-after-push delay, but work remains isolated and no main-tree/game/install changes are authorized. Created `/var/home/artisan/gunfu-modularize-work` at `de1a464ed870695ccf7d68b8ba5e3e87ace3b9a6` plus exact current WIP: tracked diff SHA-256 `a777d1bed534a811c4108fef3ee69144cd7e352a6cfe66fe6098d4048fba28b0` matches main, and untracked source/test files matched byte-for-byte. Old-scope `/root/refactor-planner` and `/root/refactor-implement` turns were interrupted at 12:38Z; parent verified no source edits resulted. Planner was redirected to a read-only file-by-file derived-component audit, clean-room replacement sequence, future exact Jason vVIck rename map, and modularization dependencies. Implementation agent was limited to baseline offline tests only until the revised plan. **Latest line-count rule at 12:45:48.214Z (supersedes all earlier thresholds):** **1,500 adjusted lines is the normal upper threshold and 1,750 is the absolute hard extreme; both 1,250 and 2,000 are discarded.** Adjusted lines exclude complete import declarations **and blank/whitespace-only lines**; comments and implementation code still count. This is only a measurement rule: preserve readable blank lines, use short useful comments and clear cohesive design, and do not golf logic, strip useful comments, or split arbitrarily to game the metric. Report raw `wc -l`, adjusted count, import-excluded lines, blank-excluded lines, total unique exclusions (without double-counting overlap), and the exact counting script/command. Parent-run adjusted counts: `src/gunfu.rs` **4,185**, `src/validation/tests.rs` **2,294**, and `src/validation.rs` **2,024** remain above 1,750; `src/native.rs` **1,594** is above 1,500 but below 1,750; `src/resources.rs` **1,396** is now within the normal 1,500 threshold. Audit script: `/var/home/artisan/.local/share/gunfu-pengvin/validation/count_non_import_lines.py` (SHA-256 `b53aaae0ee9d024e0eae086f05c0691e99741ccc8cc74687b0fe86d8dd5deb2e`); identical snapshot/main tables were saved as `line-counts-20261231T124318Z-snapshot.txt` and `line-counts-20261231T124318Z-main.txt` in the same validation directory. `vendor/pengvin-mod` remains third-party/excluded. No refactor source edits, commits, installation, game action, or publication has occurred.
- **Isolated refactor baseline passed; no source edits — child report received at 12:42:31Z:** `/root/refactor-implement` turn 2 completed baseline-only work in `/var/home/artisan/gunfu-modularize-work`; tracked diff remained `a777d1bed534a811c4108fef3ee69144cd7e352a6cfe66fe6098d4048fba28b0`, untracked source/test hashes and both animation fixtures remained unchanged, and only ignored `target/` artifacts were created. Child-reported checks: first-party rustfmt exit 0; Clippy `-D warnings` exit 0; **109 Gun Fu + 1 SDK = 110 Rust tests passed**; Python **31 run/28 passed/3 intentional ASI skips**; official Luau **2 scripts OK and 7/7 scenario groups passed**; `git diff --check HEAD` exit 0. Full commands/results and line-count evidence are saved at `/var/home/artisan/.local/share/gunfu-pengvin/validation/refactor-baseline-20261231T124231Z.md` (SHA-256 `d4d350547f1b64c36009ee90c4a9cfbee62082c806a2c38eec1425665fb34819`; thresholds updated to the current 1,500/1,750 rule at 12:45:48Z). These are offline results only: runner remains NO-GO, no runtime/visual/Steam Input proof exists, and no rename/scrub/modularization source edit, commit, install, game action, or publication occurred.
- **Release and maintainability requirements — 2026-12-31T12:02Z:** after the next checkpoint push and before any first release, refactor production **and test** code into correctly named, explorable modules for a mid-level engineer with a bachelor’s degree and ~5 years of experience, not necessarily Rust-specific. Target **about 1,250 lines maximum per code file**, **1,500 only as an exceptional upper bound**, and **2,000 as the hard extreme limit**. Current oversized files include `src/gunfu.rs`, `src/native.rs`, `src/validation.rs`, and `src/validation/tests.rs`; do not mix this refactor into the active safety diffs. After approval and modularization, create a GitHub release asset compatible with PengVIn Mod Browser. Research official Mod Browser packaging/catalog requirements and the current GTAHub publishing process; initial web results are untrusted leads, not verified instructions. Do not publish the current NO-GO build.
- **GTAHub scope resolved — 2026-12-31T12:09:35.247Z:** the user clarified **“don't focus on the .fr hub, just the one refrenced inside pengvin by default”**. PengVIn `179c9292` verifies the default forge as **`https://git.gtahub.st`**: `apps/pengvin/src/mod_browser/sources.rs:30-31` sets `GTAHUB_HOST = "git.gtahub.st"`; `apps/pengvin/src/mod_browser.rs:30-32` sets `GTAHUB_REPOSITORY = "pengvin-community/pengvin-community-mods"` and `GTAHUB_BRANCH = "main"`. Exclude `gta6hub.fr`, `gta-hub.org`, and all other domains from this research. `/root/release-research` was redirected accordingly; no registration, fork, publication, PR, or other external effect is authorized by this research task. The local official guide `/var/home/artisan/.cache/PengVIn/mod-browser/source-sparse/PORTING-GUIDE.md` links registration, the default repository/fork flow, catalog/open-PR checks, full-commit source links, standalone dependency pinning, prebuilt `.zip`/`.tar.gz` assets with SHA-256/size, and the PR process. It also states that a public upstream repository without a license is not permission and written author permission may be required; this is a release-blocking licensing question to verify, not permission to invent a license. The follow-up primary-source research has now completed; see the next milestone and its saved raw report.
- **Release research completed — retrieval snapshot 2026-12-31T12:10:18.728Z:** `/root/release-research` returned a read-only primary-source report; no registration, fork, tag, release, post, PR, catalog edit, or other external effect occurred. Full report and exact S1–S18 citations are saved at `/var/home/artisan/.local/share/gunfu-pengvin/validation/release-research-20261231T121018Z.md` (15,528 bytes; SHA-256 `7c0f17da55263b2b8f95f0751759755635996bca334cd1807d2c621b25a2a339`). The parent independently verified the default host/repository/branch and local guide; remote pin/count claims below are the child's snapshot evidence and must be rechecked at submission. The child pinned live catalog `main` to `c3780af9ab1f62400334e6ab8577752bd4546266` and reported its guides/PR template byte-identical to local copies. At that snapshot: 121 `mods`, 57 `linked`, no Gun Fu catalog entry, and 21 open PRs with no Gun Fu title/body match. Official routes are in-catalog source (`mods` + `path`), external prebuilt-only (`mods` + `prebuilt`/`updated`, no `path`/`workspace`/`cxx`), or external source (`linked` + full 40-hex `source` commit, independently buildable with locked Cargo metadata/rust-toolchain and exact-rev or vendored SDK). Prebuilt guide route is `.zip`/`.tar.gz` containing real `mod.toml`, `.so`, and all required resources/scripts; catalog integrity uses exact asset name plus SHA-256 and requested byte size, with a fresh immutable tag/asset for every build. Contribution checks include Linux x86-64, GLIBC `<=2.38`, `ldd` without missing libraries, and normally only `pengvin_mod_entry` exported. Current GTAHub process is Fluxer announcement/check → rights clearance → registration → fork/branch from `upstream/main` → build/test/package → PR against `pengvin-community/pengvin-community-mods` `main` → completed testing/permission template → maintainer review/merge; updates use another PR. **Release remains NO-GO:** runtime/visual approval and modularization are incomplete, and official rules require written upstream permission for no-license/restrictive code/artwork/data. The guide's port-version convention also needs explicit reconciliation with the user's higher-priority standalone `0.1.0` → approved `1.0.0` policy; do not silently change either. Unresolved at snapshot: post-registration activation, GTAHub asset cap/authenticated release UI, authenticated token screen, branch protections/review timing/CI, and final version/ABI/category/license/entry type. Do not publish or create a release asset yet.
- **Animation data identified and retained for current testing — 2026-12-31T12:21:49.691Z:** the user asked what the two resources contain, requested a dedicated bone-animation tool, then clarified **“for now, keep the animation data so that we can test our new implementation, we will extract those animations later down the line”**. Read-only parser runs verified that `resources/GUNFU_CLIPS.gfu5` (960,808 bytes) is a GFU5 database with a 101-bone ID table, 48-frame shot phases, and five clips: `head_off` 34 frames/1 shot, `over_the_hip` 64/1, `leg_and_head` 64/2, `behind_you` 70/1, and `on_your_knees` 54/1/orientation 1. It stores separate player/target root-position tracks, 101 compressed xyzw quaternion rotations per bone/frame, 32-byte rig-control records, shot time/bone-hash/type descriptors, orientation/duration/placement metadata. `resources/GUNFU_HOLDS.gfh1` (953,092 bytes) has the same 101-bone table, 120-frame transitions, five holds (`throw` 50/0 shots, `execute_s` 30/2, `down` 42/0, `execute_g` 34/2, `up` 30/0), player/target poses, rig controls and scalar pairs, plus two angular throw grids: 25×7 = 175 poses and 25×5 = 125 poses with player/target transition tracks. These are animation databases, **not fabric/hair textures or models**. Direct read-only slicing also proved both current files byte-identical to upstream ASI embedded data at offsets `0x05c900` and `0x147228`; see `docs/RESOURCE-FORMAT.md:30-43`. The latest user direction keeps both unchanged for development/testing and defers future extraction/replacement; do not delete or replace them now. Earlier idea-only/clean-room release discussion is not proof that the current package is clean-room or release-approved.
- **Dedicated animation-tool agent started — 2026-12-31T12:21:27.219Z:** `/root/animation-tool` is working only in new isolated workspace `/var/home/artisan/gunfu-animation-tools`. Blender was absent from PATH; Flatpak/rpm-ostree/distrobox are present, and the user expressly authorized Blender installation. Assigned first milestone: install/verify Blender; build an outside-game bone-only viewer with timeline/frame inspection; prove an original create → keyframe → save → reload → play loop; add a clean-room export/import design or minimal implementation; add headless tests and a visual artifact; document exact commands/limits. Legacy-resource import is development-only and separate from original authoring. The 12:21:49Z follow-up explicitly ordered the agent to preserve both current resources for testing and defer future extraction/replacement. No main-tree, installed-mod, game, PengVIn, commit, push, or release changes were made by this child. **Vertical slice completed and parent visually/report inspected:** Blender 5.3.0 user-scope Flathub installed; original 13-bone/130-F-curve wave at 30 fps/frames 1–61; child-reported **11/11 Python tests and 3/3 headless Blender tests passed**, plus UI launcher smoke. Original save/reload matrix error 0.0 over 61 frames; clean-room import/reload maximum armature-space error 5.07e-7 against 2e-5 tolerance; exact Python JSON round-trip passed; source/imported/reloaded scenes had zero mesh objects. Parent viewed `/var/home/artisan/gunfu-animation-tools/artifacts/original_wave_contact_sheet.png` (117,368 bytes): frames 1/31/46 show only bone-direction cylinders/joint markers and the orange arm changing pose. Numeric evidence: `artifacts/verification-report.json` (status PASS; scope explicitly original authoring vertical slice only). Child reports manifest verification for 74 project files and before/after legacy resource SHA-256/size/mtime identical; parent independently rechecked current resource hashes and read `logs/legacy-resources-comparison.txt`. These test counts are child-reported unless separately rerun by parent. Limits: integer-frame baked JSON; sparse keys/Bezier/constraints/IK/subframe interpolation not preserved; numeric re-export not byte-identical; actual mouse-driven play/pause not manually tested; **no legacy importer, production GFU5/GFH1 exporter, real bone/rest/coordinate mapping, or in-game compatibility claim**. Workspace `/var/home/artisan/gunfu-animation-tools`; use confined `scripts/blender.sh`, not unconfined direct Flatpak host access.
- **Release-provenance follow-up completed; development may continue, release remains NO-GO:** the user says the whole code was rewritten, Gun Fu is referenced only for the idea, and upstream approval is not needed. `/root/release-research` turn 2 treated that as the user's project position, not a verified legal conclusion. Official pinned guides distinguish “porting someone else's mod” from “adding a mod I made” but do not define when a rewrite qualifies as independent and contain no express code-rewrite/clean-room exception; they require written permission for no-license/restrictive ports and reused artwork/data. Current `PROVENANCE.md` documents static decompilation/reconstruction and recovered resources, so it does not establish clean-room authorship. The child also found both Luau workers predate Rust commit `de1a464`; their history still needs file-by-file provenance review. Upstream main at `02ba745ebf1141d92697ce46d7cf649a84a72fc7` reported `license: null`. Primary citations: pinned `PORTING-GUIDE.md` lines 24-31 and `CONTRIBUTING.md` lines 59-63 at catalog commit `c3780af9ab1f62400334e6ab8577752bd4546266`, plus https://api.github.com/repos/gunfumastered/gun-fu and https://api.github.com/repos/gunfumastered/gun-fu/license . No contact, registration, fork, PR, release, catalog edit, or project-file modification occurred. Latest user direction allows current implementation/testing with the data; final classification, provenance, rights, and any future asset replacement remain deferred release checkpoints, not a reason to stop current development or to publish.
- **In-game readiness check and parent ETA — 2026-12-31T12:24:36.348Z:** the isolated VISE capture work is actively compiling/testing, including a release build using `/tmp/gunfu-vise-capture-vise-zig238-target-20261231` and a targeted `dev_bridge` test using `/tmp/gunfu-vise-capture-target-container-20261231`; no new candidate has completed parent/independent review or installation. The existing `/tmp/gunfu-vise-capture-target-container-20261231/release/libvise.so` timestamp predates this active build and is not approved by this check. Installed Gun Fu remains the old disabled diagnostic (`enabled = false`, manifest `1.0.4-pengvin.4`, library 6,137,048 bytes); do not run it. Blender **5.3** is now visible as Flatpak `org.blender.Blender`, and `/root/animation-tool` has created initial `bone_anim/` and docs/logs in its isolated workspace; no final tool test report or visual approval exists yet. **ETA is an estimate, not verified fact or a promise:** if the active capture build/tests and reviews pass, a first diagnostic in-game capture is roughly **45–90 minutes** including backup/install/manual Steam UI relaunch; an actual pose-fix test is likely **at least a few hours**, because runtime FK evidence and a justified fix do not yet exist and will require another build/review/relaunch. The NO-GO runner and unreviewed restart work will not be installed to shorten this. The Blender tool is parallel work and does not block the capture path.
- **Dolphin request:** opened `/var/home/artisan/gunfu-pengvin` in a Dolphin window. Raw-path D-Bus navigation produced an `Invalid protocol` tab; corrected it with `file:///var/home/artisan/gunfu-pengvin`, and Dolphin `isUrlOpen` returned **true** at 12:03Z.
- **Restart worktree/design:** created `/var/home/artisan/pengvin-restart-work` as a detached worktree at `179c9292`. At the latest parent snapshot during the 12:09Z handoff update, `/root/restart-api-implement` had modified `apps/pengvin/src/pengvin_menu/menu.rs`, `apps/pengvin/src/title.rs`, `crates/pengvin-mod/include/pengvin_mod.h`, `crates/pengvin-mod/src/lib.rs`, `crates/pengvin-mod/src/session.rs`, `crates/pengvin-runtime/src/mods/mod.rs`, and `crates/pengvin-runtime/src/mods/session.rs`; it had added `crates/pengvin-runtime/src/mods/close.rs`, `crates/pengvin-runtime/src/mods/tests/abi.rs`, and `crates/pengvin-runtime/src/mods/tests/restart.rs`. `git diff --check` passed. At that snapshot the child was in flight; its later completion report is recorded separately below. Parent review is still required. `/root/restart-api-design` returned **GO for an appended direct pointer, NO-GO for synchronous mod-callback invocation** at 11:50Z. Append `request_restart: Option<unsafe extern "C" fn(ctx: usize) -> bool>` directly after `presents` as ABI v1.13, using root `HostApi.ctx`: old size 1816, new size 1824, new offset 1816. Mirror Rust/C SDK and legacy bind; a v1.12 host must preserve its valid `presents` and gain `request_restart=None`, with partial tails never copied. Keep Gun Fu minimum `abi="1.2"`. Runtime must queue and drain on a later title-script tick **before** `ModRuntime::enter()`/mod dispatch locks; `true` means queued only, never saved/launcher-accepted/completed. App callback saves settings then calls `run::restart::request`. Follow-up arbitration review required explicit ExitStarting, PSM-ending rechecks, expected-state CAS, a dedicated drain/shutdown lifecycle mutex, owned requester ID/generation, and weak revocable queued semantics. `/root/restart-api-implement` is now implementing those requirements only in the isolated worktree, with ABI/legacy-bind/state/lock tests; no commit/install/restart. These are isolated child edits only; the parent has not reviewed, copied, committed, installed, or restarted them.
- **Restart implementation child report completed — parent review pending:** `/root/restart-api-implement` finished its isolated pass at detached `179c92924238239213740dac98beaa500971dc5c`; no commit, installation, game/process restart, or real PSM trigger occurred. It reports ABI v1.13 append after `presents` (1816→1824, offset 1816), legacy `presents` preservation/partial-tail rejection, owned requester close states, later-tick drain before dispatch with lifecycle/shutdown exclusion, exit cancellation/restoration, and app draft/alert rejection plus `config::try_save()` before `run::restart::request()`. Child-reported checks: `cargo test --offline -p pengvin-mod -p pengvin-runtime` passed **1 + 36 tests** plus doc-tests; `cargo check --offline -p pengvin --no-default-features` passed with existing unrelated warnings; targeted menu restart test passed **1 test/49 filtered**; targeted rustfmt on three new files, C11/C++11 header-consumer syntax checks with `-Wall -Wextra -Werror`, and `git diff --check` passed. Child found no unresolved HIGH in its own pass. Real launcher/PSM completion and default-feature app build were intentionally not exercised. Latest parent tracked diff snapshot: 280 insertions/24 deletions across seven tracked files plus three new files; `git diff --check` passed. **Do not copy the SDK, add Gun Fu UI, commit, install, or restart until parent diff inspection and fresh independent review pass.**
- **Verified restart mechanism:** resolution restart is launcher-mediated through `apps/pengvin/src/run/restart.rs`: `request()` calls `psm::restart_title(notify)`, which sends private `Message::Restart` after clean suspension; `Launcher::after` relaunches while preserving the instance lock. `apps/pengvin/src/pengvin_menu/restart.rs` provides save/warning/confirmation flow. Public `SessionApi::request_exit` in `crates/pengvin-runtime/src/mods/session.rs` only calls the `exit_game` service and cannot relaunch. Existing `title.restart` console command uses the same private path but is optional (`dev.console_socket`) and is not a production dependency. Planned host seam: add a restart service alongside `HostServices::exit_game` (`crates/pengvin-runtime/src/mods/mod.rs:171+`), expose it through a versioned SessionApi/SDK addition, and supply a callback from `apps/pengvin/src/title.rs:1271+` to `run::restart::request`, with settings save and confirmation handled explicitly.
- **Workstreams snapshot — 2026-12-31T11:08Z:** both children had not returned final reports at that timestamp; runner hardening subsequently completed as recorded above, while `/root/vise-capture-build` remained in flight at the last check. Main runner sources/tests were still growing (latest snapshot `validation/tests.rs` 1,949 lines, `gunfu.rs` 4,279 lines); capture had expanded into `port/luau_services.inc`, `port/pengvin_vise.cpp`, core capture files, and tests. Do not treat either as complete. `git diff --check` passed in both trees at the last check. No checkpoint commit, installation, runtime capture, or push has occurred. A PengVIn GUI process (`66943/66945`, `distrobox enter -n pengvin ... pengvin gui`) is present; do not kill or duplicate it, and recheck exact live-title processes immediately before any installation.
- **Post-pose deletion request — 2026-12-31T10:56Z:** after pose works and before new implementation, the user said **“delete old C++ backup and cleanup code”**. No deletion is authorized yet because the pose milestone has not passed and exact paths/meaning are ambiguous. At that checkpoint, inventory and confirm obsolete C++ backups/artifacts and dead C++-era code before deletion. Do not remove active Rust cleanup/safety paths (actor restoration, dummy ownership, time-scale recovery, runner recovery) without explicit path-level confirmation. Complete this deletion checkpoint before starting the roll feature. Read-only inventory at 2026-12-31T10:59Z found candidate artifacts `build/` (14M), `build-static/` (4.6M), `build-sanitize/` (34M), and backups `validation/pose-diagnostic/cpp-before-rust-pose-diagnostic` plus `cpp-before-rust-pose-diagnostic-complete`. HEAD tracks no project C/C++ source except `vendor/pengvin-mod/include/pengvin_mod.h`; historical C++ exists in commits `f1616f3`, `b1c842d`, and the parent of `de1a464`. Do not rewrite git history, delete the vendored SDK header, original inspection-only ASI/ZIP, or required notices without separate explicit authorization.
- **Post-pose feature request — clarified 2026-12-31T10:51Z:** after pose work is done, try a roll while crouched and a cover-to-cover roll when close enough. The user clarified: **“It's when the user is in the crouched position (B) uses the A button to execute a roll instead of jumping currently”**. Controller **B** enters the crouched position; while crouched, controller **A** should roll instead of the current jump. The earlier request also says **“if the user is behind something he should (RB/Cover) he should try to roll to the next possible cover if close enough”**. Keyboard equivalence, RB/Cover activation details, next-cover direction/selection, and maximum distance still need clarification. Do not implement or conflict existing A/B/RB bindings yet; this is queued behind pose evidence/fix/approval.

## 1. Active requests and delivery state

### Verified facts

- Main repository: `/var/home/artisan/gunfu-pengvin`.
- Remote: `https://github.com/ArtisanGW/gunfu-pengvin.git`.
- At the start of this handoff, `git status --short --branch` returned:
  ```text
  ## main...origin/main [ahead 1]
  ```
  This `HANDOFF.md` is a new file and had not yet been written when that status was captured.
- HEAD is **`de1a464 Rewrite native Gun Fu mod in Rust`**. `origin/main` is **`b1c842d Fix HUD scaling and practice dummy visibility`**.
- **Nothing has been pushed as of this update.** The original plan was existing `de1a464` plus one final commit. The newer user decision **Keep every checkpoint** supersedes that limit: make a local commit at each meaningful checkpoint and eventually push the full history, including `de1a464`.
- No production pose or test-runner edits had been made when this handoff was created.
- Current user requests:
  - Fix poses using Rust; the user suspects fabric/hair more than bones.
  - Add a test runner that sequentially tests every pose and interaction at one button press or controller chord.
  - Make the runner keyboard-testable with **Shift+T**; retain a controller chord and menu action.
  - Create and maintain this handoff, and make durable handoff updates the default compaction behavior for both `vibe` and `vibe-host`.
  - Preserve the hideable overlay and the completed Rust rewrite.
  - Keep every meaningful checkpoint commit and push the full history when done.
  - Metadata author **ArtisanGW**; standalone implementation based on the linked upstream Gun Fu; implementation version **0.1.0**, with **1.0.0** reserved for the first approved release and SemVer patch/minor/major updates thereafter.
- The user said the game was exited and installation was allowed. An exact process scan during this handoff returned `live_title_candidates 0`. Recheck immediately before every installation; do not rely on this snapshot.
- Required commit trailer:
  ```text
  Generated by Mistral Vibe.
  Co-Authored-By: Mistral Vibe <vibe@mistral.ai>
  ```

### Constraints that remain active

- PengVIn loads native Linux x86-64 `.so` mods, not Windows `.asi` files.
- Use **Standalone only**; never install Standalone and Kerosene together.
- Supported title: **1.0.2.1**, timestamp **1794606036** / `0x6af783d4`; manifest ABI **1.2**.
- Original inspection-only ASI:
  `/tmp/pengvin-gunfu-v1.0.4-inspect/Standalone/mods/GunFu.asi`
  - Size `2295808`.
  - SHA-256 `c00e89585d4223ca27311755e0f1ceb7ec4ee1d99bbd8e0fe9510a9e46506877`.
  - Never execute or modify it. Static inspection/disassembly is allowed.
- Gun Fu must render through **VISE Luau**. Do not add another detour on VISE’s `0x04DA5740` pose pass and do not copy VI-Emotes’ native hook architecture into this mod.
- `scripts/gunfu_dummy.luau` is the sole dummy-handle owner. Do not resurrect a native dummy-result bridge or `vise:register_plugin` bridge.
- Preserve Steam Input and its virtual controller. Do not change `hid_steam`, `lizard_mode`, kernel configuration, raw HID, or the user’s Steam layout.
- Do not use Steam URI launches. Use a manual launch or the Steam menu entry **Grand Theft Auto VI**, and prove game focus before injecting input.
- Preserve cooperative time-scale behavior: if another writer changes the value, Gun Fu relinquishes control instead of overwriting the newer value.
- Do not permanently disable/edit Agii’s Euphoria. Preserve its existing `agiis-euphoria = false` setting unchanged.
- Avoid the user’s uncommitted PengVIn source changes:
  - `apps/pengvin/src/pengvin_menu/config.rs`
  - `apps/pengvin/src/settings.rs`
  - `crates/pengvin-game/src/resolution.rs`
- The latest running-game authorization does **not** override the verified host contract: PengVIn has no native hot-unload/hot-swap, so native library replacement and enable/disable take effect on the next launch. Back up first and use only the exact supported procedure before changing installed libraries or `.pengvin/state.toml`; do not blindly edit live state or attempt live `.so` replacement. Disabling unrelated mods still requires backups and the supported next-launch procedure. The live process is named `pengvin`; `pgrep game_scarlett_master.exe` is unreliable. Use exact `/proc/<pid>/cmdline` plus `/memfd:title` in `/proc/<pid>/maps`, excluding the scanning command and its parents.
- The repository is intentionally **PUBLIC**. Upstream has no mod `LICENSE`; preserve notices and do not invent one. External repositories are behavioral evidence only.
- Do not claim exact procedural control-rig/IK, physics, placement, cloth-solver, or root-motion fidelity from sampled quaternion/nlerp playback. `ControlTrack` remains parsed but unused.
- Runtime acceptance requires fresh visual evidence and explicit user approval.

## 2. Current production and installed artifacts

### Verified facts

- Production `src/` is Rust only:
  `lib.rs`, `gunfu.rs`, `native.rs`, `resources.rs`, `codec.rs`, `motion.rs`, `hud.rs`, `time_scale.rs`, `transport.rs`, plus the uncommitted runner files `validation.rs` and `validation/tests.rs`.
- Do not recreate the removed C++ production sources, headers, C++ tests, or `exports.map`.
- Historical C++ remains available with:
  ```bash
  git -C /var/home/artisan/gunfu-pengvin show b1c842d:src/gunfu.cpp
  git -C /var/home/artisan/gunfu-pengvin show b1c842d:src/native.hpp
  ```
- Pre-pose-fix Rust checkpoint artifact:
  `/var/home/artisan/gunfu-pengvin/target/release/libgunfu.so`
  - Size **5,840,032 bytes**.
  - SHA-256 **`d61e56e134980dec2639cac6357e2d54b12f989ae9e9fd10ab6c532b38d5dfe6`**.
  - Only exported definition: `pengvin_mod_entry` at `0x3e350`.
  - Recompute the hash before using it; a later build can replace this path.
- Resources are unchanged:
  - `resources/GUNFU_CLIPS.gfu5`: **960808 bytes**, SHA-256 `fd4305c148109f39a22bba0cbc06c4a9a7f7e661c6002496d455ae522c175167`.
  - `resources/GUNFU_HOLDS.gfh1`: **953092 bytes**, SHA-256 `c00f16abd95f56ea570187cdc1cd5a5f91de95fbd9ebfdf48cb6f176a0ceb127`.
- Currently installed package:
  `/var/home/artisan/.local/share/PengVIn/mods/gunfu-pengvin`
  - It contains a **temporary diagnostic binary, not the final production fix**.
  - Diagnostic SHA-256 `272de0edd01658d9e5b9147047570209aa8476694ebe6f82cf38dd1422c078ca`.
  - Size `6137048`, mode `755`.
  - Manifest version `1.0.4-pengvin.4`, `enabled = false`; `.pengvin/state.toml` previously had `gunfu-pengvin = true` and `vise = true`.
  - Do not install/rerun this diagnostic unchanged. Its original-bytes-only `GROUP_HELPER` guard disables it on PengVIn’s verified replacement.
- Installed config/settings/state:
  - `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/config/gunfu-pengvin.toml`
  - `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/settings/gunfu-pengvin.toml`
  - `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/state.toml`
- VISE staged scripts:
  `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/data/vise/scripts`
- Complete pre-diagnostic C++ backup:
  `/var/home/artisan/.local/share/gunfu-pengvin/validation/pose-diagnostic/cpp-before-rust-pose-diagnostic-complete`

## 3. Verified pose-mapping and writer facts

### Current Rust → Luau → VISE path

- `src/gunfu.rs:625` `resolve_bones` calls:
  ```rust
  shared.natives.bone_index(actor.handle, hash)
  ```
  and stores the returned integer by **resource slot**.
- `src/gunfu.rs:543` `emit_pose` sends each numeric index directly as `PoseRow.bone`, paired with `sample.rotations[resource_slot]`. Missing rows are skipped without compacting the remaining resource-slot association.
- `src/native.rs:482-493` calls native hash **`0x3893EDB145357016`** with `[handle.lo, handle.hi, bone_hash]`.
- `scripts/gunfu_pose.luau` decodes numeric rows and passes them unchanged to `vise.anim.pose.set_many`.
- VISE `resolve_pose_bone_known` treats numeric rows as direct indices; it does not translate them again.
- VISE then selects `records[bone]`, and the rotation float index is `records[bone].rotation & 0x7fff`.
- `ChannelRecord` is 12 bytes: translation `+0`, rotation `+2`, scale `+4`.
- VISE’s own comment states that bone identity is the record’s index in the packed array (the FK running bone counter), not a field in the record.
- Quaternion wire order is **x, y, z, w**. No quaternion-lane swap is justified.

### Native wrapper/RVA discrepancy is resolved

Static disassembly of the hash-verified game executable proves:

- **`0x03C09B00`** is the script-native wrapper. It contains the immediate hash **`0x3893EDB145357016`** and calls **`0x03C30BA0`**.
- **`0x03C30BA0`** is the implementation previously identified in the earlier analysis. These RVAs are not competing implementations.
- The implementation calls script ped resolver **`0x0C51680`**, then calls the ped vtable function at **`+0xA8` twice**, reloading the vtable before the second call, and passes the second result to packed resolver **`0x000746E0`**.
- Do not replace this with a direct function-pointer read at `ped + 0xA8`.
- `PED::GET_PED_BONE_INDEX` **`0x41A551CEC0BD72F7`**, wrapper RVA **`0x04BCBFF0`**, is a distinct native and is not a justified replacement.

Generated evidence:

- `/tmp/gunfu-analysis/native-rva-conflict.txt`
- `/tmp/gunfu-analysis/title_resolvers.txt`
- `/tmp/gunfu-analysis/vi-emotes-bone-index.txt`
- `/tmp/gunfu-analysis/get-ped-bone-index.txt`

### Additional static resolver evidence (2026-12-31T09:10Z; not a runtime fix)

- The public VI-Emotes behavioral reference declares `kBoneIndex` at RVA **`0x04BEA240`** with signature `int(void* ped, uint32_t tag)`. Its prologue matches the game bytes. This reference is evidence only; its native detour architecture must not be copied into Gun Fu.
- Disassembly of **`0x04BEA240`** shows a third, distinct resolution path: it calls the ped vtable at **`+0x288`** with the tag as a gate, then calls the ped vtable at **`+0xA8`** to obtain a skeleton state, calls title RVA **`0x0006E840`** with a stack output structure and the tag, and returns the output dword at **`+4`** when the output status byte is nonzero. It returns `-1` on failure. Further disassembly shows **`0x0006E840` is a small wrapper around the same packed resolver `0x000746E0`**, so this is not evidence of a third index space; the remaining difference is the ped/state path and the `+0x288` gate.
- The **`0x41A551CEC0BD72F7` / `0x04BCBFF0`** wrapper was further resolved: after handle-to-ped resolution it calls **`0x04BEA240`**. Thus it is related to the VI-Emotes resolver, but remains distinct from the currently used **`0x3893EDB145357016` → `0x03C30BA0` → `0x000746E0`** path. No native-hash substitution is justified solely by this relationship.
- A static pointer scan found 12 raw pointers to VA `0x144E258A0` in `.rdata`, at section RVAs `0x61f76f8`, `0x62e65b8`, `0x62f7218`, `0x633e228`, `0x6510b68`, `0x6510ff8`, `0x65114d8`, `0x6511978`, `0x6512278`, `0x6512708`, `0x6512ba8`, and `0x6513048`. Several have exactly 21 preceding code-pointer qwords, consistent with `0x04E258A0` occupying vtable slot `+0xA8` (`21 * 8 = 0xA8`). Other runs contain 27 or 80 preceding code qwords because adjacent data also contains pointers.
- **Static-scan limit at that stage:** the actual player/target ped vtable and runtime state equivalence had not yet been identified. The newer resolver-probe section below now establishes same-ped/same-state and identical native/read-only indices for one captured player instant; it still does not prove actual `ChannelRecord` identity, channel disposition, world transforms, target/dummy behavior, or visual correctness.

Game executable:
`/var/mnt/Storage/Jeux/Jeux - Installations/Grand Theft Auto VI/game_scarlett_master.exe`

Previously verified game SHA-256:
`e95020b2fa4a721db3df59fdecf75621730ac559d8835252f6c3b658d5a08993`.

### Packed resolver and PengVIn replacement

- Packed resolver RVA **`0x000746E0`** returns status in **AL only** and writes the packed running index through the output pointer.
- Signature:
  ```text
  RCX = state
  EDX = resource bone hash
  R8  = writable uint32/int32 output pointer
  AL  = found/status
  ```
- It walks `state + 0x14` group count and group pointers at `state + 0x18`, adding each preceding group’s `uint16` bone count at `group + 0x6c`.
- Original group helper RVA is **`0x00047DC0`**.
- Available PengVIn source defines an `index_lookup` replacement with equivalent direct/open-addressing behavior:
  `/var/home/artisan/.local/share/PengVIn/versions/179c92924238-152200be/source/crates/pengvin-title-jobs/src/native_jobs.rs`.
- The same file SHA-256 was observed at:
  - `/var/home/artisan/.local/share/PengVIn/versions/e212917bc03c-e92be9f4/source/crates/pengvin-title-jobs/src/native_jobs.rs`
  - `/var/home/artisan/pengvin-dynamic-work/crates/pengvin-title-jobs/src/native_jobs.rs`
  - Hash: `b46dc486629b0832fda2c75f95279923cb344747188eaf300150222e15894f27`.
- Its `Indices` layout has `capacity = 0x18`, `entries = 0x1c`, `slots = 0x20`, `single = 0x28`, and `count = 0x6c`.
- Previous live analysis resolved the hooked `GROUP_HELPER` jump to `pengvin_title_jobs::native_jobs::lookup`. The old staging directory has since been cleaned, so reverify the next live build before relying on a direct call.
- Do not merely delete or bypass the diagnostic’s byte guard. Any direct-call design must explicitly recognize and verify the justified PengVIn replacement or use a separately justified safe contract.

### VISE state and shared-channel behavior

- Matching VISE source:
  `/var/home/artisan/.cache/PengVIn/mod-browser/source-sparse/vise`.
- VISE ped resolution uses:
  - ped from handle RVA **`0x0526E340`**
  - ped skeleton RVA **`0x04E258A0`**
- `port/luau_services.inc` calls:
  ```cpp
  manager.apply_to_frame(ctx.frame, frame_floats, ctx.records, bone_count,
                         state_addr, /*skip_shared_standin=*/true);
  ```
  before calling the original pose function.
- With `skip_shared_standin=true`, VISE refuses to write:
  - channels whose raw record value has `0x8000` set;
  - channels whose four float words are all `0xFFFFFFFF`.
- Therefore `101/101 accepted` rows do not prove that every row was written or that it affected the intended bone.
- Simply setting `skip_shared_standin=false` is **not** a justified fix: shared channels can affect more than one consumer.

### Original Gun Fu’s two distinct paths

Static disassembly of the hash-verified original ASI proves:

1. **Mapping construction — `0x18001E1A0`**
   - Calls packed resolver wrapper `0x18001D9C0`, which calls title `base + 0x746E0`.
   - Also calls second mapper `0x180020DD0`.
   - Stores packed index at actor entry `+0x34` and second index at `+0x36`.
   - Do not globally replace the packed mapping with the second mapper; they serve different paths.

2. **Direct frame writer — `0x18001F9D0`**
   - Uses the packed word at `+0x34` to select `records[packed]`.
   - Reads rotation at record `+2`.
   - Skips direct writes when the rotation channel high bit is set.
   - Does not skip the `0xFFFFFFFF` sentinel in the same way current VISE does.
   - Root position is handled only when the packed word is `0`.

3. **Separate shared/stand-in callback — `0x18001CFD0`**
   - Reads the second word at `+0x36` and validates it against `[state + 0x1D8]`.
   - Computes a 48-byte stand-in/state entry from the second index while selecting the packed record with the first index.
   - If packed rotation `[record + 2]` is negative/high-bit-set, calls `0x18001D890`.
   - If packed index is `0` and translation `[record]` is negative/high-bit-set, calls `0x180020CB0` with stand-in `+0x10`.
   - If either shared path ran, calls title **`base + 0x04DA4DB0`** for reevaluation.
   - This is strong evidence that the original handles some shared/helper channels indirectly rather than dropping them as current VISE does.

Generated original-ASI evidence:

- `/tmp/gunfu-analysis/map_store-range.txt`
- `/tmp/gunfu-analysis/pose_write-range.txt`
- `/tmp/gunfu-analysis/pose_callbacks-range.txt`
- `/tmp/gunfu-analysis/shared_rotation.txt`
- `/tmp/gunfu-analysis/shared_position.txt`
- `/tmp/gunfu-analysis/180020dd0.txt`
- `/tmp/gunfu-analysis/before_shared.txt`
- `/tmp/gunfu-analysis/original_convert.txt`
- `/tmp/gunfu-analysis/title_title_reeval.txt`
- `/tmp/gunfu-analysis/title_eval_pose.txt`
- `/tmp/gunfu-analysis/title_channel_apply.txt`

Use range disassembly with Capstone `skipdata=True`; some PE exception entries split hot/cold regions and function-boundary-only extraction can truncate control flow.

## 4. Current pose-mapping conclusion

### Verified conclusion

- **No global bone-index permutation, second-mapper substitution, native-hash substitution, quaternion-lane swap, blanket shared-row enable, or blanket row filter is currently justified.**
- The native wrapper/implementation RVAs are now reconciled, and the script native does use the packed resolver. This reduces the possibility of a completely unrelated resolver, but does not prove that the native and VISE resolve the same skeleton state or that every resulting record is the intended FK bone.
- Independent follow-up review `/root/pose-contract-review` (turn 2, received 2026-12-31T09:10Z) reached the same conditional verdict: the smallest candidate is a **resolver-only** change anchored to the exact VISE state/record generation, but same-frame state and actual record identity must be observed first. It independently confirmed that title FK `0x04DA5740` walks the same group count/pointer/count layout and advances `records` by 12 bytes, which is strong static support for packed ordinals, not runtime proof.
- The review confirmed the resolver distinction precisely: script resolver `0x0C51680` validates tag `0x9423CDDB`; VISE handle resolver `0x0526E340` validates tag `0x94821659`. `PED::GET_PED_BONE_INDEX` uses the VISE handle resolver and `0x04BEA240`, but its extra vtable `+0x288` gate and different skeleton path mean it is a measurement candidate, not a proven replacement.
- **No supported VISE-Luau-only route was found for the original high-bit/shared-channel behavior.** `skip_shared_standin=true` is hardcoded in `port/luau_services.inc`; the Luau pose options expose only rotation/translation/scale/additive/weight/TTL, and `PoseRow` has no independent original `+0x36` stand-in index. The original shared helpers also update actor state and invoke title `0x04DA4DB0`, so a Luau frame write is not evidenced as equivalent. If runtime evidence shows those writes are required, a native/VISE-core change or a separately verified existing native interface is necessary; simply flipping the skip flag is unsafe.
- The 2026-12-31T09:59Z resolver probe has now obtained a limited runtime comparison: for one captured player/state, all 101 current/alternate native results agree with both guarded read-only lookups, and script/VISE resolve the same ped and skeleton state. Direct packed calls were skipped by the intact PengVIn-replacement guard. See section 6 for exact values and limits.
- This rules out a simple global resolver/index mismatch only for that sample. It does not establish actual FK record/channel identity, shared-channel disposition, world transforms, or visual correctness.
- No production pose fix has been selected or implemented yet.

### Hypotheses and unresolved questions — not established facts

- **Skeleton-state/index-space hypothesis:** `ENTITY::GET_ENTITY_BONE_INDEX_BY_NAME` uses a vtable-derived state, while VISE uses `0x04E258A0`. They may or may not be the same state. A wrong-but-in-range index would pass all current bounds checks and pose the wrong bone.
- **Candidate direction, not yet approved by runtime evidence:** resolve through the same ped/skeleton functions VISE uses, then apply the packed resolver or a verified read-only equivalent, so the hash→record mapping is anchored to VISE’s own state. Safety, exact title-call contracts, and PengVIn’s replacement must be verified before implementation.
- **Fabric/hair/shared-channel hypothesis:** the user’s lead is plausible because the original has a separate stand-in/reevaluation path and VISE skips shared/sentinel channels. It is not visually proven to be the only defect or even the primary defect.
- **Root-motion hypothesis:** earlier diagnostics still showed unresolved heading/root anomalies. Do not let the cloth/hair lead erase this evidence:
  ```text
  target{yaw=0.001480->3.141593,absolute=-78.539848,...}
  target{...absolute=-113.097382,...}
  target{...absolute=-116.268066,...}
  player{...computed=(...)@-0.849309,actual=(...)@5.433876}
  target{...computed=(...)@-0.455768,actual=(...)@5.827417}
  ```
  These are diagnostic observations, not proof of final production behavior.
- Unknown resource hashes are not automatically cloth/hair. Only **54/101** matched the classic 98-name ScriptHookVDotNet list by JOAAT; classic helper hashes cannot simply be assumed to match this title.
- VISE Luau string bone names are not a shortcut: script `GET_ENTITY_BONE_INDEX_BY_NAME` is tried first, and the optional directory resolver requires magic `VBO N` at `state + 0x1e0`, which real skeletons may not have.

## 5. Sequential validation runner request

### Verified facts

- An uncommitted runner implementation now exists in `src/validation.rs`, `src/validation/tests.rs`, `src/gunfu.rs`, and `src/lib.rs`; full child report: `/tmp/gunfu-runner-child-report.md`.
- Implemented triggers: **Shift+T**, host/polled **LB+RB** (`0xC00`), and menu action **Run sequential validation** at index 8, immediately before Close at index 9 (`MENU_ITEM_COUNT = 10`). Ordered-versus-simultaneous controller behavior still needs review/runtime verification.
- The implementation drives the real `update_sequence` path and reports 16 scenarios covering every execution and shot phase, throw/hold/down/up, standing/ground finishes, ammunition failures, and cleanup/menu/pause/disable behavior. Production actor-loss injection is an explicit **SKIP** because the worker has no validation-only actor-loss request; actual outer-runtime actor loss still requires testing.
- Existing runtime checklist also requires both dummy facings, overlay hiding/restoring, cooperative time scale, and actual Steam Input virtual-controller/paddle/grip actions.
- Parent review found and fixed a restart bug: `start` previously left `ticks` and other progress intact, so a restart after timeout/cancellation could fail before initialization. All stale progress is now reset and covered by a regression test.

### Independent runner integration review — received 2026-12-31T09:10Z

Read-only reviewer `/root/runner-integration-review` inspected the current input, menu, and state-machine paths. Its findings are static review facts, not runtime validation:

- **Current Shift+T bug:** Shift is not sampled; both Shift+T and plain T currently produce the same T edge and can start Throw. A correct router must classify Shift+T as validation, suppress Throw before both idle entry and active sequence handling, and consume the chord through release so it cannot leak into the title.
- **Recommended controller chord:** **LB + RB** (`0x400 | 0x800 = 0xC00`) is statically nonconflicting with the existing Gun Fu actions. RB may still have a title or user-Steam-layout meaning; actual virtual-controller behavior and title consumption remain runtime checks. This is a recommendation, not yet an implemented/final choice.
- **Recommended menu integration:** insert `Run sequential validation` at row/index 8, immediately before Close; move Close to index 9 and change the item count from 9 to 10. Enqueue the same thread-safe request as keyboard/pad and close the menu rather than doing native work directly in `activate_menu`.
- **Required implementation seam:** reuse `try_start`, normal tick ordering, `handle_sequence_input`, `update_execution`, `update_hold_transition`, `update_holding`, `fire_shot`/`account_ammo` through real paths, and `cleanup` on every exit. Do not call `finish_cleanup` as a substitute or merely emit canned pose packets.
- **Existing state-machine blocker:** `ground` starts false and is only assigned in `begin_hold_execution`; Hold/Down transitions do not update it, and completed Down/Up transitions return to `Mode::Hold`. Thus the intended persistent `Down → ground Hold → Up → standing Hold` and ground-finish routes are currently blocked or mischaracterized. The runner must report this rather than forcing fields to make it pass.
- **Timing/async risks:** fire is cleared each tick and must be injected only after the waiting phase is observable; dummy spawn/deletion has no native completion acknowledgement; lethal shots and ammo refill/accounting require independent scenarios and restoration; disable/shutdown/actor loss must cancel separate runner state as well as sequence state.
- **Test seam:** a pure input/scenario module plus crate-visible native fakes is the smallest practical deterministic testing approach; `Shared` concretely owns `Host`, and the existing native mock/constructor are private. Actual Shift+T consumption, LB+RB, menu activation, Steam Input, and title non-leakage still require in-game tests.

The runner must drive the real production state machine rather than merely emit canned pose packets. It must log each scenario, expected/actual phase, failures, and cleanup, and leave actors/mod state safe on completion or cancellation. Automated input must not be injected without proving `PengVIn Title` focus. Earlier automated F7 attempts through X11 and `ydotool` failed; do not repeat them blindly. Actual Steam Controller **LB + View** opened the menu in an earlier runtime; preserve that path.

### Parent review and restart-fix milestone — 2026-12-31T10:27Z

- Parent independently ran rustfmt, Clippy with `-D warnings`, and all offline Rust tests after the restart fix: **80 Gun Fu + 1 SDK = 81 passed, 0 failed**. The earlier parent run before this fix had 79 Gun Fu + 1 SDK = 80 passed.
- **Fixed:** `MAX_SCENARIO_TICKS = 2_400`; `tick` checks the counter before `prepare()` resets it, while old `start` did not reset `ticks`. Restart now clears `ticks`, `progress`, `dummy`, `retired`, `retired_gone`, `dummy_requested`, `observed_waiting_shot`, `allow_dead_target`, and `time_scale_skip_logged`, in addition to the existing run totals/index/step. Test: `restart_clears_stale_timeout_and_scenario_progress`.
- **Unresolved controller semantics:** PengVIn `crates/pengvin-runtime/src/mods/actions.rs:824` `step_pad_gate` fires a multi-button host chord only when its first button was held before the rest. The polled `ChordRouter` detects a simultaneous LB+RB edge, but `let validation_trigger = !host_action_registered && (keyboard_edge || pad_edge);` suppresses that polled edge when the host action is registered. Ordered **hold LB, then RB** follows the host path; a simultaneous press may be consumed without starting validation. Choose and test either documented ordered semantics or proven deduplication for simultaneous presses; do not naively enable both paths and cause consecutive-tick start/cancel.
- **Weaker fake async coverage:** fake `request_dummy` immediately removes the old handle and creates the new one, so it does not faithfully exercise delayed deletion/retired-handle waiting. Production has a timeout, but a delayed-fake regression test is still needed.
- Host `drain_pending()` runs before mod tick callbacks at `crates/pengvin-runtime/src/mods/mod.rs:2166`, which may help coalescing but is not proof of safe simultaneous-chord deduplication.
- Scenario clip prechecks use preferred clip `index + 1`, so `select_clip` returns the preferred clip without advancing `clip_rotation`. Ground mapping currently makes completed Down return to ground Hold, completed Up return to standing Hold, and selects standing/ground finishes from `ground`. Pause edges and paused ticks return before `handle_sequence_input`.
- Synthetic scenario cancellation and actual outer-runtime cancellation are different paths; both need runtime testing. No other parent-proven blocker was established. Independent reviewer `/root/runner-code-review` remained in flight at this update.

### Independent runner code review — completed 2026-12-31T10:29Z; NO-GO

Read-only reviewer `/root/runner-code-review` inspected the uncommitted diff. It did not execute tests, install anything, inject input, or contact the title. These are static code findings; live occurrence is runtime-unverified unless stated otherwise.

- **B1 blocker — delayed lethal fallback bypasses target guards.** `src/gunfu.rs:1505` calls `update_lethal_fallback` before mode updates; `src/gunfu.rs:2743-2783` issues `shoot_bullet`, `damage`, and `set_health(...,0)` without expected-handle/tag/liveness checks. `shot_guard` at `2093-2134` covers only current execution/finish shots, and `src/validation.rs:1287-1305` waives tag/liveness after predicted death. Fix at every initial/fallback native call site; separate actual death from `valid_target`; cancel pending lethal stages on identity/tag mismatch; add stage-0/1/2 tag-loss, reuse, deletion, and invalid-but-alive tests.
- **B2 blocker — start validates after re-resolution/mutation.** `src/validation.rs:713-778` calls `driver.try_start` at 744 and compares target only at 767. The adapter `src/gunfu.rs:2085-2091` discards production `try_start` early-return detail and always returns `Ok(())`. Production `try_start` recaptures weapon at 1288, searches target at 1309, teleports at 1359-1375, then mutates health/freeze/damage. Loadout is checked only in `configure_scenario` at 1938-1970 before asynchronous dummy wait. Pass expected player/weapon/ammo/target into a fallible start; check immediately before any native write; do not perform an unconstrained second search; recheck player/loadout every runner tick and before every shot. Test mutations during WaitDummy, after start, and between shots.
- **B3 blocker — recovery state is discarded before restoration/deletion is established.** Cancellation logs errors at `src/validation.rs:576-603` but unconditionally clears active/saved/dummy state at 606-614 and remains CANCELLED. Normal failure clears dummy recovery at 1420-1425. Completion at 1382-1445 does not require validated handle removal. Luau deletion can fail/remain pending (`scripts/gunfu_dummy.luau:158-172`); delete command `D1` is unscoped (`src/gunfu.rs:2984`, worker 356-361). Add explicit cleanup-pending state; retain saved state/identity until restoration readback and observed removal succeed or transfer to a persistent cleanup owner; failures must be FAIL; require handle gone before COMPLETE; serial-scope worker spawn/delete observations while Luau remains sole owner. Off-script shutdown native restoration limits at `src/gunfu.rs:2881-2894` remain an acceptance blocker if safe shutdown cannot be guaranteed.
- **B4 validation blocker — synthetic scenarios bypass production cancellation routes.** `src/validation.rs:1182-1270` directly calls `menu_tick`, `cleanup`, `set_enabled`, and `inject_actor_loss` inside `tick_validation`, after outer cancellation checks. Real routes are `src/gunfu.rs:1611-1614`, 1653, 1701, 1632-1634, 1671-1674, 1691-1694. Test at outer `Runtime::tick` or a shared production cancellation function; keep pause-barrier coverage separate. Actor loss remains an explicit production SKIP/manual runtime item; do not add native `delete_ped`.
- **B5 validation blocker — shot oracle counts requests, not outcomes.** `src/native.rs:852-930` discards `shoot_trigger`, `shoot_bullet`, and `damage` invocation results; `src/gunfu.rs:2693-2694` increments `shots_fired` unconditionally. Passage checks at `src/validation.rs:896-897` and 1168-1174 require only counter/status. Fake tests assume immediate success/death at `src/validation/tests.rs:160-174`. Propagate invocation failure and independently observe ammo and target health/damage asynchronously; otherwise report SKIP/UNVERIFIED, never PASS.
- **M1 — host/polled chord mismatch.** Polled trigger is enabled only when `host_action_registered` is false (`src/validation.rs:69`), but registration is mandatory (`src/gunfu.rs:3401-3418`), making fallback unreachable after successful init. Hardcoded suppression continues after rebind/unbind. Host pad gate requires LB first (`actions.rs:672-678,811-836`); polled router accepts either order. Query live binding/use one edge gate or explicitly reserve defaults and document LB-first; deduplicate and test rebind/unbind, press/release orders, disabled states, and menu-close ticks.
- **M2 — panic drops recovery state.** `src/gunfu.rs:1522-1555` uses `std::mem::take`; unwinding from start/tick/cancel drops the local runner and leaves `self.validation` default-inactive, so outer recovery cannot restore it. Contain panics while runner is local and attempt cleanup/restoration, or use an unwind-safe ownership guard; add panicking-fake tests.
- **M3 — player transform is not restored.** `ValidationState` at `src/validation.rs:158-167` lacks position/heading; `apply_motion` writes coordinates at `src/gunfu.rs:710`; cleanup at 2810-2850 does not restore transforms. Capture and restore player coordinates/heading at suite start, after cleanup, and between independent scenarios with readback.
- **Additional runtime-unverified risks:** constant dummy tag/no request serial cannot prove freshness; test delayed spawn, late old arrival, stale delete, deletion failure, invalid/reused handles. Tick timeout cannot fire when ticks stop; test stalled VISE, zero dt, low FPS, pause, and 2400-tick boundary. Verify real input/title non-leakage, Steam Input, cancellation during every phase/lethal stage, cooperative time-scale writers, and manual ground/pause/HUD routes.
- **Statically checked without a blocker:** action callback ownership/threading is coherent; host drains actions on script thread before mod ticks. `fire_requested` is cleared before validation dispatch and first observable waiting tick withholds fire; no double-drive path found. Ground helper and ten-row menu constants are internally consistent. Runner does not directly call `finish_cleanup` or native dummy deletion. The diff contains no pose-mapping/resource/vendored-SDK rewrite.

## 6. Tests and evidence already run

### Rust rewrite checkpoint — historical verified result, not a final pose-fix result

The following passed at checkpoint `de1a464`:

```bash
rustfmt --edition 2024 --check src/*.rs
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --all-targets --offline
cargo build --workspace --release --offline
```

- **66 Gun Fu tests + 1 PengVIn SDK ABI test = 67 passed**.
- Python: **31 tests run: 28 passed, 3 skipped**. Skips were optional original-ASI extraction/hash tests.
- Official Luau 0.751: both production scripts compiled/analyzed and **6/6 dummy scenario groups passed**.
- `cargo fmt --all --check` is not the correct command because the unmodified vendored SDK has upstream formatting differences. Do not reformat vendor; use the explicit `rustfmt` command above.

Checkpoint evidence:
`/var/home/artisan/.local/share/gunfu-pengvin/validation/rust-rewrite-checkpoint.sIDHQ5`.

### Temporary diagnostic — not production proof

- A diagnostic-only tree at `/tmp/gunfu-pose-diagnostic-src` was built and then cleared; it was never merged into main.
- It had **74 Gun Fu tests + 1 SDK ABI test = 75 passed**, Clippy, release build, Python **28 passed/3 skipped**, and Luau **6/6** scenario groups.
- Independent reviewer `/root/pose-diagnostic-review` found no blocker on the revised temporary diagnostic, but did not validate visual poses.
- Its original-bytes-only `GROUP_HELPER` guard is now known to be too strict for PengVIn’s own replacement.

### Runtime evidence already present

- Previous overlay evidence:
  `/var/home/artisan/.local/share/gunfu-pengvin/validation/motion-overlay-20261230T235935Z`.
- Previous two-minute recording:
  `/var/home/artisan/.local/share/gunfu-pengvin/validation/motion-overlay-20261230T235935Z/poses-2min-full.mp4`
  - Duration `122.064667` seconds, `2560×1600`, 60 fps.
  - **Diagnostic only; the user rejected all poses.**
- Cooperative time-scale behavior was observed earlier:
  ```text
  [WARN] Gun Fu detected another time-scale writer; leaving the newer value untouched; Gun Fu time scale update result=external-change baseline=0.100000 last=0.100000 current=1.000000 desired=0.100000 mode=execution
  ```
- Dummy visibility was fixed in `scripts/gunfu_dummy.luau` with `SET_ENTITY_VISIBLE true` and `SET_ENTITY_ALPHA 255`, including maintenance.
- Hideable overlay, nine-row controller menu, and actual Steam Controller **LB + View** were observed earlier, but must be revalidated on the final Rust artifact.
- Working recorder under Wayland is native Spectacle, not X11 grab:
  ```bash
  spectacle -b -n -R s -o <file.mp4>
  ```
  Stop it cleanly. Spectacle version `6.8.4`. X11 recording produced a black/empty stream.

### Resolver probe runtime result — 2026-12-31T09:59Z

#### Verified launch/runtime facts

- The two CLI attempts did fail, but the later **manual Steam UI launch succeeded**. Steam console records show launch beginning at local `10:55:49`, the correct AppID **3166370705**, controller config loading at `10:55:50` from:
  `/var/home/artisan/.local/share/Steam/steamapps/common/Steam Controller Configs/52561758/config/grand theft auto vi/controller_neptune.vdf`
  (18,869 bytes), game process addition, `WaitingGameWindow`, and `Completed`; Steam overlay started at `10:56:03`.
- The earlier CLI attempts were rewritten to AppID **1018887057** and failed with `AppError_9`. Do not retry either CLI form, use a Steam URI, delete caches, or recreate the shortcut. The visible error dialog belonged to those earlier attempts; no Steam repair is justified by the newer successful UI launch.
- At the latest explicit check, live title PID **65971** had cmdline:
  ```text
  /var/home/artisan/.local/share/PengVIn/versions/179c92924238-152200be/pengvin title --handoff-fd 13 --channel-fd 15
  ```
  and `/proc/65971/maps` contained `memfd:title`. This is a snapshot; recheck before installation or input injection.
- The user then reported **“in-game”**, said all mods appeared disabled, and asked whether that was normal. Yes: the intended diagnostic state is `gunfu-pengvin = false`, `gunfu-resolver-probe = true`, `vise = true`. Production Gun Fu and the old diagnostic are intentionally disabled; the temporary probe has no normal Gun Fu menu/HUD. Do not enable a second pose writer beside the probe.

#### Verified probe artifact facts

- Probe log:
  `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/logs/gunfu-resolver-probe.log`
- Raw JSONL:
  `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/data/gunfu-resolver-probe/resolver-probe.jsonl`
- The log contains start and finish records and:
  ```text
  current_accepted=101 alternate_accepted=101 script_hits=101 vise_hits=101 current_equals_script=101 direct_packed_permitted=false
  ```
- Parsed result: **107 records / 68,955 bytes**, comprising 101 `bone` rows plus one each of `header`, `guards`, `ped`, `state_calls`, `states`, and `summary`; **zero malformed JSON rows**. Bone slots are exactly sequential `0..100`.
- For the captured player handle, script and VISE resolution returned the same ped **`0x1590886c0`** and same skeleton state **`0x1b42f7cd0`**. Script first/second vtable `+0xA8` calls and VISE first/second calls all returned that state through function VA **`0x144e258a0`** (RVA **`0x04e258a0`**). Both state snapshots declared 10 readable groups.
- Across all **101/101** rows:
  - current native `0x3893EDB145357016` equals alternate native `0x41A551CEC0BD72F7`;
  - current equals script guarded read-only lookup;
  - current equals VISE guarded read-only lookup;
  - script equals VISE guarded read-only lookup;
  - there are no negative results and no mismatches.
- The 101 current indices are unique, range **0..448**, are monotonically increasing by resource slot, and all resolved in group 0 in this snapshot. Examples: slot 0/hash `0x6686685c` → index 0; slot 6/hash `0x3d8f0672` → index 8/record offset 96; slot 7/hash `0x1ab4c1e2` → index 9/record offset 108; slot 100/hash `0x0e4a4ee7` → index 448/record offset 5376.
- Guard record: packed prologue matched; original group-helper prefix did not; `direct_packed_permitted=false`. Every direct packed call was explicitly skipped with the PengVIn-replacement reason. The script/VISE packed results above are therefore **guarded read-only layout evaluation**, not direct `0x000746e0` calls. The current and alternate native results themselves were obtained through their native interfaces.

#### Limits and resulting conclusion

- This is one player handle at one captured instant, not the target/dummy, not every actor, and not a same-frame generation-stability proof.
- It did **not** capture the actual dynamic FK `ChannelRecord` array, same-invocation row write/skip disposition, high-bit/shared/sentinel channels, resulting world transforms, or visual poses. It does not identify any unknown hash as cloth/hair.
- A simple global native/index-space mismatch is ruled out **for this sampled player/state**. No global permutation, native-hash swap, quaternion-lane swap, or resolver-only production edit is justified by this artifact.
- Fabric/hair/shared-channel handling and root motion remain hypotheses. The next pose evidence requires actual FK record/channel disposition and world-transform observation. Existing public interfaces were already reviewed and found insufficient; complete capture requires instrumentation of the **existing** VISE detour, never a second `0x04DA5740` hook.
- **Authorization milestone — 2026-12-31T10:02Z:** the user explicitly selected **Authorize temporary capture** for temporary instrumentation of the existing VISE pose detour to capture actual FK channels and world transforms. This requires closing the game, backing up VISE, installing a temporary diagnostic build, and restoring VISE afterward. It does not authorize a second hook or an unjustified production pose-mapping change. No VISE files have been edited or installed yet.
- **Temporary VISE build setup — 2026-12-31T10:05Z:** source was copied to `/tmp/gunfu-vise-capture-workspace-20261231`; the original source-sparse tree remains unedited. The first host baseline build (process `process-083f9650b4eb-239cdbb91f226f66abf96e0d`) failed with exit 101 before VISE compilation because `cc-rs` could not find `c++`; this was an environment failure, not a source failure. Do not retry it unchanged. The existing PengVIn container has `/usr/bin/c++` GCC 16.2.1 and Rust/Cargo 1.100.1 and can see the temporary workspace. A container baseline build is running as process `process-083f9650b4eb-857a4786abfd334efae9c378` with target dir `/tmp/gunfu-vise-capture-target-container-20261231`; its result has not yet been read. Read-only capture-design review `/root/vise-capture-design` was also started; no result yet.
- **Baseline build passed; external installed-mod change paused runtime work — 2026-12-31T10:13Z:** the unmodified container baseline completed successfully in 6m11s (process `process-083f9650b4eb-857a4786abfd334efae9c378`, exit 0). Artifact `/tmp/gunfu-vise-capture-target-container-20261231/release/libvise.so`, SHA-256 `bd19bbd4888b4d4eabf04ccfa38bc16f4b44c73825e7b849625fe6cbf60c71d9`; `ldd` reported no missing libraries and exports are the expected VISE runtime-host set. Temporary source status remained clean.
- **Do not install over the current mod state without user clarification.** At local 11:05:10–11:05:15 (UTC 10:05), VISE was externally reinstalled, `epilogue-vi` appeared, and `.pengvin/state.toml` changed; `config.toml` later changed at 11:08:38. None of my build commands targeted installed paths. Installed VISE changed from the earlier observed SHA-256 `f94faaac60ea328fe56e6fe52bb309bb55bbfacea859823c7586d224a9c97548` / size 39,669,352 to `c0d58fe232ff2ff8d01470d29680db34fbcd7273cd5016cd0ff99453f279d1ef` / size 39,674,640. PID 65971 still maps a deleted `.vise.old/.pengvin-mod-libvise-3HK1vY`, proving on-disk replacement while the title remained live. Current state has `LeonidaMotels`, `SleepingAround`, `plaza-radio`, `vicegarage`, `vicegarage-boats`, `vicegarage-pics`, `gunfu-resolver-probe`, and `vise` true; `gunfu-pengvin`, `epilogue-vi`, and `agiis-euphoria` false. Thus the earlier isolated-state snapshot is obsolete. A read-only backup is preserved at `/var/home/artisan/.local/share/gunfu-pengvin/validation/external-mod-change-20261231T1105Z` (45 MiB, includes VISE, epilogue-vi, state/config, hashes, and maps excerpt). The user clarified: **“They got updated, continue your work normally”**. Treat the updates as intentional/accepted and preserve them as the new baseline; do not investigate or revert them. Continue temporary source/build work, but still verify the game is closed and back up the updated VISE state immediately before any actual library replacement.
- **Runner child implementation complete; parent/independent review required:** `/root/runner-implementation` finished and wrote `/tmp/gunfu-runner-child-report.md`. Uncommitted files are `src/gunfu.rs`, `src/lib.rs`, new `src/validation.rs` (1,471 lines), and new `src/validation/tests.rs` (863 lines). Child reports host Shift+T and LB+RB (`0xC00`) actions with `consume=true`, independent polled release latches, ten-row menu (validation index 8/Close 9), shared real `update_sequence`, ground/pause fixes, 16 scenarios, cancellation/restoration, and explicit production actor-loss **SKIP**. Child-run checks: rustfmt passed; Clippy `-D warnings` passed; Cargo **80 passed** (79 Gun Fu + 1 SDK), 13 tests added; deterministic full fake **16 PASS**, production-limit fake **15 PASS / 1 SKIP**. These are child-reported offline results, not parent-verified or runtime evidence. No runtime/visual/Steam Input/title-leak validation was performed. Dummy deletion has no acknowledgement; unlimited ammo/changed loadout restoration is rejected; off-script native restoration remains limited. Independent read-only review `/root/runner-code-review` was started at 2026-12-31T10:18Z; no result yet. No production **pose-mapping** code has been changed.
- **Live-update authorization — 2026-12-31T10:18Z:** the user said **“close game if needed but I feel like we can just live update mods, disable those you deem unecessary”**. This supersedes the earlier close-before-replace preference and permits supported PengVIn hot-swap plus disabling unrelated mods. Preserve files/settings and Steam Input; do not change Agii’s existing false setting. Live replacement is already evidenced by PID 65971 continuing with a deleted `.vise.old` mapping. Relevant source references: `apps/pengvin/src/mod_browser.rs:2990` (`.{id}.old` backup) and `crates/pengvin-runtime/src/mods/mod.rs:2351` (`.pengvin-mod-` copy prefix). Verify the exact live-load procedure before editing state/libraries. The clean checkpoint `/var/home/artisan/gunfu-pengvin/target/release/libgunfu.so` still matches SHA-256 `d61e56e134980dec2639cac6357e2d54b12f989ae9e9fd10ab6c532b38d5dfe6`, size 5,840,032; do not install the unreviewed runner diff for pose capture.
- **World-transform static evidence, not a safe-call approval:** corrected disassembly shows `PED::GET_PED_BONE_COORDS` hash `0xBF1794B1E83F8039`, wrapper RVA `0x04BCBF70`, calling implementation RVA **`0x04BEA2A0`**. That implementation resolves the 16-byte handle through `0x0526E340`, then calls `0x0FA1050` and `0x0A8D6A0` and writes a stack vector. `ENTITY::GET_WORLD_POSITION_OF_ENTITY_BONE` hash `0xCB97E35A7D305AF1`, wrapper RVA `0x03C0CCF0`, calls implementation **`0x05DAAD60`**. These are script-native paths; no evidence yet permits calling them concurrently from the FK worker. Raw files: `/tmp/gunfu-analysis/bone-coords-wrappers.txt`, `/tmp/gunfu-analysis/ped-bone-coords-implementation.txt`, and `/tmp/gunfu-analysis/world-bone-position-wrapper.txt`. An earlier mistyped objdump start address was discarded and overwritten; do not use its conclusions. Prefer script-tick world sampling explicitly labeled non-atomic unless review proves a safe atomic route.
- **VISE capture design review completed — no detour-only GO:** `/root/vise-capture-design` made no edits and returned a conditional design requiring script-tick arm/disarm, exact Gun Fu VM/owner/state/row correlation, write-branch tracing inside `anim_pose.cpp`, fixed-ring script-tick drain, and later explicitly non-atomic `bone_coords` position sampling. `contains_ped(state)` does not prove owner/lane; owner IDs are dynamic per VM (`plugin.cpp:2575,3359,7205`). Before/after inequality cannot prove a same-value write; trace actual branches at `anim_pose.cpp:492-527`. No atomic full world transform interface exists; `bone_coords` is script-thread-only Vec3. Luau event strings are capped at 4096 bytes, so full captures cannot use that transport. Keep `skip_shared_standin=true`; no blanket policy change is justified. The review’s full fixed-layout/ring/fault/test proposal is in the agent result; no implementation has been started. A smaller automatic-armed diagnostic was subsequently reviewed and **rejected** at `/root/vise-capture-design` turn 2 (2026-12-31T10:40Z). Script-name suffixes do not prove VM identity across reloads; `anim_pose_set_many` has no actor lane; input and merged/canonical published row hashes differ; repeated batches require `PoseSnapshot::Core::generation`; foreign traffic can starve a fixed ring; and file I/O under `AnimPoseBridge::mutex` in a `noexcept` publisher is unsafe. Disabled unrelated mods are an operational precondition, not proof VISE can verify internally. Conditional GO requires: exact source digest + VM-instance epoch captured at `Script::load`; typed lane/wire-generation caller context from `handle_pose`; a private size-tagged internal `AnimPoseApiExt` append (public `vise.h` may remain unchanged); owner/lane/epoch verification and one state resolution in `c_set_overrides_batch`; separate input/published hashes and manager generation; automatic script-tick publish/invalidate of a two-entry allowlist; explicit trace context through the existing detour/apply; actual branch/high-bit/sentinel/pre/post-original tracing; one bounded script-thread drain outside the bridge mutex; and later script-thread `bone_coords` labeled non-atomic Vec3 only. Suggested bounds: 2 lanes, 101 rows/lane, 2 slots/lane, 16,288-byte payload/slot, 8 captures/10 seconds/1 per second, <=8 later boneCoords calls/capture. Numeric-index→bone-hash mappings must also be retained for world sampling. If the private internal append or temporary caller context is forbidden, the answer remains NO-GO. No capture code has been written or run.
- The user said **“install cc-rs”**, then **“if needed”**. No installation was made: the log already shows Rust crate `cc v1.14.0` compiling; the host-only failure was missing `c++`. The existing PengVIn container supplies GCC `c++`, so the host remains unchanged.

### Work since the last compaction

- Read the original shared/stand-in disassembly and VISE apply path.
- Reconciled native wrapper RVA `0x03C09B00` with implementation RVA `0x03C30BA0`.
- Received independent review `/root/pose-contract-review`; its initial review concluded that numeric script-native indices and VISE FK record indices are not proven to share a space and that no code fix is yet justified. Its follow-up turn 2 has now also completed; the conditional resolver-only candidate, same-frame observations required, and lack of a supported Luau shared-channel route are recorded in section 4.
- Confirmed no live title process at the handoff scan.
- Created this durable handoff and the shared user-level instruction file `/var/home/artisan/.vibe/AGENTS.md`. Vibe’s own `get_agents_md_section` renderer loaded the file successfully; the test asserted both launcher names and the canonical Gun Fu handoff path. Result: **PASS**, 1916 rendered bytes.
- Verified the launcher relationship statically: `vibe-host` resolves to `/var/home/artisan/.local/share/uv/tools/mistral-vibe/bin/vibe`; `/var/home/artisan/mistral-vibe-container/vibe` mounts host `$HOME/.vibe` at container `/root/.vibe` and sets `VIBE_HOME` there. `bash -n` on the wrapper: **PASS**. Thus new sessions of both launchers have a shared persistent instruction path.
- **End-to-end inheritance in a fresh interactive session has not been tested.** The current session already started before the file existed and will follow the rule directly.
- Recorded the new **Shift+T** keyboard-runner requirement. No runner code exists yet.
- Received `/root/runner-integration-review`; recorded its Shift+T routing, LB+RB recommendation, ten-row menu proposal, real-state-machine requirements, and ground-state blocker above.
- Added the static `0x04BEA240`/`0x0006E840` resolver evidence and the 12-pointer vtable scan to this handoff. `0x0006E840` wraps `0x000746E0`; no index-space or visual fix is claimed.
- **No new production pose code or runner code has been made since compaction.**
- Created a separate temporary probe at `/tmp/gunfu-resolver-probe` (not in the production repository). It is a one-shot, script-thread, fault-guarded diagnostic for the same player handle and all 101 resource hashes. It records current/alternate native results, script/VISE ped and skeleton calls, guarded packed-layout reads, and computed record offsets. It does not emit poses, install hooks, write title memory, or alter production files.
- Probe safety behavior: fixed resolver prologues and image/readability checks are required before direct calls. Direct `0x000746E0` calls are attempted only when both its prologue and the original `0x00047DC0` helper prefix match; if PengVIn replaced the helper, the probe explicitly skips that direct call and uses guarded read-only layout evaluation instead. This is not the old diagnostic with its guard weakened.
- Probe build milestone (not runtime evidence): `cargo build --manifest-path /tmp/gunfu-resolver-probe/Cargo.toml --release --offline` passed; Clippy with `-D warnings` passed. After `rustfmt`, artifact `/tmp/gunfu-resolver-probe/target/release/libgunfu_resolver_probe.so` is **2,206,400 bytes**, mode **755**, SHA-256 **`f1f5ecbf0d6fad00c225347c4036698167997216768d49c78f6ce5304e0d9e4f`**, with only `pengvin_mod_entry` defined dynamically at `0x1da60`. It has **not been installed or run**, so no resolver comparison result exists yet.
- A strict `/proc` scan excluding the scanner and its parents returned `live_title_candidates 0` at this milestone. Recheck immediately before installation and before any input injection.
- Started read-only child `/root/vise-probe-interface-review` to inspect whether existing VISE/host interfaces can expose actual records/channels/world transforms without another native pose detour. Its result is not yet received; do not treat it as evidence.
- User interruption `ERROR RELAUNCH` was clarified through the question tool as **GTA / PengVIn**, followed by: **“I didn't want to interrupt previous command”**. The running command was identified as `distrobox enter -n pengvin -- /home/artisan/.local/share/PengVIn/current/pengvin gui` (PID 53673/53675 at the observation). Do not kill it or start a duplicate launcher; queue the GTA/PengVIn diagnostic relaunch behind it. No Vibe restart is requested.
- The clarification did not install or run the probe and did not change production code. A fresh strict scan still returned `live_title_candidates 0`; repeat the scan after the GUI command finishes and immediately before any installation/launch.
- **Newer user instruction (supersedes waiting for that GUI):** “I exited the launcher, and we need to launch through steam to get Steam Controller working anyway”. The launcher is now closed. Use Steam for the diagnostic launch so Steam Input remains active; do not use a Steam URI or change the user's Steam layout. The parsed non-Steam shortcut is **Grand Theft Auto VI**, app ID **3166370705**, executable `/home/artisan/.local/share/PengVIn/current/pengvin`, launch options `run --config "/home/artisan/.config/PengVIn/config.toml"`, from `/var/home/artisan/.local/share/Steam/userdata/52561758/config/shortcuts.vdf`. Steam's own `steam -applaunch 3166370705` is the planned menu-equivalent launch path. Actual Steam Input/controller behavior remains unverified until runtime.
- At the latest pre-install scan, `live_title_candidates 0`; the old GUI process is gone. The next milestone is a backed-up, isolated probe installation with the old `gunfu-pengvin` diagnostic disabled, followed by the Steam launch. No production pose or runner edits have been made.
- **Probe installation milestone (not runtime proof):** strict pre-install scan returned `live_title_candidates 0`. Backup created at `/var/home/artisan/.local/share/gunfu-pengvin/validation/resolver-probe-20261231T095211Z`, with separate `package/`, `config/`, `settings/`, `probe/`, and `state.toml`. Installed `/var/home/artisan/.local/share/PengVIn/mods/gunfu-resolver-probe/{mod.toml,libgunfu_resolver_probe.so}`; installed library SHA-256 matches the build: `f1f5ecbf0d6fad00c225347c4036698167997216768d49c78f6ce5304e0d9e4f`, size 2,206,400, mode 755. `.pengvin/state.toml` now has `gunfu-pengvin = false`, `gunfu-resolver-probe = true`, and `vise = true`; the old diagnostic is therefore not intended to run beside the probe. Restore the backed-up state before final production installation.
- **GitHub notification reconciled:** the alert says the public repository has `mod.toml` but no `Cargo.toml`. Local `de1a464` already tracks both `Cargo.toml` and `Cargo.lock` (and `vendor/pengvin-mod/Cargo.toml`); `origin/main` remains `b1c842d`, which predates the Rust commit, and `git ls-remote` confirms nothing has been pushed. The requested two-commit push will supply the missing build manifests; do not create a redundant manifest-only commit.
- **VISE interface review completed:** `/root/vise-probe-interface-review` found no existing public Luau/host interface that coherently exposes dynamic FK state, `ChannelRecord` array, same-invocation per-row disposition, and full world transform. `vise.memory.read`, bone-count/index and world-position natives provide only partial, non-atomic observations. Do not enable DevBridge/arbitrary eval or infer pointers. A complete capture would require separately authorized instrumentation of the existing VISE detour, not a second `0x04DA5740` hook. The current probe is therefore partial resolver evidence only.

## 7. Raw evidence and reference locations

- Original ZIP:
  `/tmp/GunFu-1.0.4-Standalone.zip`
  - Size `829034`.
  - SHA-256 `035565186bdd8a340d8568d50f76263b3c4e354532ebc98b8db0dd62952fbd9f`.
- Original ASI and game executable: paths above.
- Static analysis directory: `/tmp/gunfu-analysis`.
- Diagnostic evidence:
  `/var/home/artisan/.local/share/gunfu-pengvin/validation/pose-diagnostic`.
- Current logs:
  - `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/logs/gunfu-pengvin.log`
  - `/var/home/artisan/.local/share/PengVIn/mods/.pengvin/logs/vise.log`
- Public behavioral references, inspection only:
  - `/tmp/gunfu-public-vi-emotes` — HEAD `2e2627a74c9f79c37e92aacb7b745793f38c886d`.
  - `/tmp/gunfu-public-gta6-explorer` — HEAD `bbe8d5b0e1ada51b22ede2f40f6fee2048052f70`.
- VI-Emotes source documents cloth job `0x048B0590`, expression job `0x0435EC20`, eval pose `0x04DA5740`, and fast/LOD pose `0x048AB040`. This is timing/shared-channel evidence only; do not copy its prohibited native detours.
- Official Luau tools:
  `/var/home/artisan/.local/share/gunfu-pengvin/tools/luau-0.751`.
  Official tools are `0.751`; VISE runtime separately reported `0.748`.
- Older scratchpad warnings `gunfu-rust-port-status.md` and `pose-diagnostic-plan.md` contain obsolete direct-`ped + 0xa8` and/or unproven index-space assumptions. Do not follow them blindly.

## 8. Exact next steps

1. **Maintain this handoff** after each milestone and before compaction.
2. Preserve the completed resolver-probe evidence. Same-ped/same-state and 101/101 native/read-only agreement are now established for one player sample; do not repeat the identical probe blindly.
3. Finish the remaining pose-contract trace: `emitted row → actual dynamic FK ChannelRecord/channel → shared/high-bit/sentinel disposition → resulting world transform`, including target/dummy and distinct adjacent hashes/indices. Existing public interfaces are insufficient. The user authorized a temporary, backed-up diagnostic of the existing VISE detour at 2026-12-31T10:02Z. Implement only the reviewed bounded existing-VISE capture with owner/state correlation, actual write-branch tracing, fault containment, and script-thread draining; never add a second `0x04DA5740` hook or weaken guards. Use later script-tick `bone_coords` only as explicitly non-atomic evidence, and restore VISE afterward.
4. **Runner is NO-GO until B1-B5/M1-M3 are addressed.** Retain the restart fix; guard every lethal stage; validate expected context before mutation; preserve recovery state through verified cleanup; test real outer cancellation routes; make shot outcomes independently observed or explicitly UNVERIFIED; unify/document chord semantics; contain panics; restore transforms; and add delayed dummy/freshness tests. Re-run parent rustfmt/Clippy/Rust tests plus Python and Luau suites. Then validate real Shift+T/plain T, controller, menu, cleanup, pause, actor-loss, and disable behavior in game. Do not install the current runner.
5. Choose and implement the smallest justified Rust/VISE-Luau-compatible pose fix only after the remaining runtime evidence. Do not globally swap indices/quaternions or claim cloth/hair/root-motion fidelity without visual proof. Keep diagnostic-only work out of production.
6. Run final checks from the repository root:
   ```bash
   rustfmt --edition 2024 --check src/*.rs
   cargo clippy --workspace --all-targets --offline -- -D warnings
   cargo test --workspace --all-targets --offline
   cargo build --workspace --release --offline

   GUNFU_SOURCE_ASI='' PYTHONDONTWRITEBYTECODE=1 \
     python3 -B -m unittest discover -s /var/home/artisan/gunfu-pengvin/tests -v
   PYTHONDONTWRITEBYTECODE=1 python3 -B \
     /var/home/artisan/gunfu-pengvin/tests/run_luau_tests.py
   ```
7. Reinspect final `.so` exports/dependencies/hash and repeat build-host and PengVIn-container `dlopen` checks without calling the entry point.
8. Update `README.md`, `docs/VALIDATION.md`, and this handoff with final runner/pose evidence, artifact hash, and exact proven/unverified limits.
9. Back up the current updated installation with separate `config/` and `settings/` directories, verify PengVIn’s exact supported hot-swap procedure, disable only unrelated mods as authorized, and install only the reviewed clean capture candidate—not the old diagnostic or unreviewed runner diff. Verify repository/install/VISE-staged hashes and restore all files/settings afterward.
10. Validate the sequential runner and all manual fallback controls, overlay, dummies, cleanup, time scale, every execution/hold path, and actual Steam Input. Capture a fresh native-Spectacle recording and obtain explicit user visual approval before claiming success.
11. Review each checkpoint diff/status and create a local commit at every meaningful checkpoint with the required trailer. After final validation, push the **full checkpoint history**, including `de1a464`, and open the public GitHub repository. Keep implementation version **0.1.0** until fresh runtime/visual approval; only then prepare **1.0.0**.
12. After pose approval and before new feature implementation, inventory and confirm the exact obsolete C++ backups/artifacts and dead C++-era code requested for deletion. Create a separate deletion checkpoint; preserve active Rust cleanup/safety paths unless the user explicitly names them.
13. After that deletion checkpoint, evaluate the clarified controller crouch-roll mapping (**B crouches; crouched A rolls instead of jump**) and clarify the remaining keyboard/RB-Cover semantics, next-cover direction/selection, and maximum distance before implementation. Do not add it before the pose work or guess conflicting controls.

## 9. Useful existing commands

```bash
# Shared vibe/vibe-host compaction-rule render check (passed)
VIBE_HOME=/var/home/artisan/.vibe \
  /var/home/artisan/.local/share/uv/tools/mistral-vibe/bin/python - <<'PY'
from pathlib import Path
from vibe.core.system_prompt import get_agents_md_section
p = Path('/var/home/artisan/.vibe/AGENTS.md')
rendered = get_agents_md_section(p.read_text(), [])
assert rendered is not None
assert '/var/home/artisan/.vibe/AGENTS.md' in rendered
assert 'both `vibe` and `vibe-host`' in rendered
assert '/var/home/artisan/gunfu-pengvin/HANDOFF.md' in rendered
print('user AGENTS.md render: PASS')
PY

# Launcher wiring checks (passed)
bash -n /var/home/artisan/mistral-vibe-container/vibe
readlink -f /var/home/artisan/.local/bin/vibe-host
grep -F 'add_mount "$HOME/.vibe" "$CONTAINER_HOME/.vibe" "z"' \
  /var/home/artisan/mistral-vibe-container/vibe

# Repository state
git -C /var/home/artisan/gunfu-pengvin status --short --branch
git -C /var/home/artisan/gunfu-pengvin log -3 --oneline --decorate

# Exact live-title scan used for this handoff
python3 - <<'PY'
from pathlib import Path
found = []
for p in Path('/proc').iterdir():
    if not p.name.isdigit():
        continue
    try:
        cmd = (p / 'cmdline').read_bytes().replace(b'\0', b' ').decode(errors='replace')
        maps = (p / 'maps').read_text(errors='ignore')
    except (OSError, PermissionError):
        continue
    if 'pengvin title' in cmd and '/memfd:title' in maps:
        found.append((p.name, cmd))
print('live_title_candidates', len(found))
for pid, cmd in found:
    print('PID', pid, cmd)
PY
```

For final installation, use a stricter scan that excludes the scanning command and its parents, and repeat it immediately before replacing files.
