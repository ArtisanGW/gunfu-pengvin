# Gun Fu — standalone PengVIn implementation

Author: **ArtisanGW**. This standalone Linux x86-64 Rust/PengVIn implementation is **based on [Gun Fu](https://github.com/gunfumastered/gun-fu) by gunfumastered / Continental Mods**. It provides a native PengVIn `.so`, recovered resources, and two VISE Luau workers; it does not load or require the original Windows ASI.

> **Status:** the Rust rewrite builds and passes its offline tests. It initially preserves the previous sampled-pose behavior, whose visual defects are already known; a separate pose-fix phase and fresh in-game visual approval are still required. VISE script discovery, dummy behavior, cleanup, and active Steam Input also require runtime verification. The manifest defaults to **disabled**. See [docs/VALIDATION.md](docs/VALIDATION.md).

The current implementation version is **0.1.0**. Versioning follows Semantic Versioning: patch releases for fixes, minor releases for new backward-compatible features, and major releases for breaking changes. **1.0.0** is reserved for the first release with fresh runtime and visual approval; upstream Gun Fu **1.0.4** is only the behavioral/resource baseline. The original `GunFu.asi` is not included or required.

## Requirements

- Rust **1.100** or newer with Cargo. The PengVIn SDK is vendored, so builds do not need network access, Clang, Homebrew, or a moving PengVIn source checkout.
- PengVIn with mod ABI **1.2** or a compatible later 1.x host.
- GTA VI Xbox Series build **1.0.2.1**, title timestamp **1794606036** (`0x6af783d4`). Other builds are refused.
- **VISE** installed and enabled. `mod.toml` declares `requires = ["vise"]`.
- No original Gun Fu installation is required; the recovered resources are included. Do not install the original Standalone and Kerosene editions together.
- Steam Input for controller play. The implementation polls PengVIn's virtual pad state; it does not use raw HID.

## Build and install in the PengVIn launcher

Back up your saves and the existing package before installing or replacing mod files. Close the game first unless you have verified PengVIn’s exact supported hot-swap procedure for the live installation.

Build the Rust `cdylib` offline from the repository root:

```bash
cargo build --workspace --release --offline
```

The resulting module is `target/release/libgunfu.so`. `make all` is an equivalent convenience wrapper.

Create this package layout (the directory name is the mod ID):

```text
~/.local/share/PengVIn/mods/gunfu-pengvin/
├── mod.toml
├── libgunfu.so                 # copied from target/release/libgunfu.so
├── README.md
├── PROVENANCE.md
├── THIRD-PARTY-NOTICES.txt
├── LICENSE-llvm.txt
├── UPSTREAM-README.txt
├── resources/
│   ├── GUNFU_CLIPS.gfu5
│   └── GUNFU_HOLDS.gfh1
└── scripts/
    ├── gunfu_pose.luau
    └── gunfu_dummy.luau
```

For example, from the repository root:

```bash
mod_dir="$HOME/.local/share/PengVIn/mods/gunfu-pengvin"
install -d "$mod_dir"
cp target/release/libgunfu.so mod.toml README.md PROVENANCE.md \
  THIRD-PARTY-NOTICES.txt LICENSE-llvm.txt UPSTREAM-README.txt "$mod_dir/"
cp -a resources scripts "$mod_dir/"
```

Open **PengVIn → Mods → Gun Fu** and use its enable/disable switch. VISE must also be enabled. The initial `enabled = false` manifest and the launcher’s `.pengvin/state.toml` override keep a newly installed mod off until you opt in.

**Close the game before removing the package or its scripts.** A tracked ped-creation request can finish asynchronously after a script removal; the worker has late-arrival cleanup logic, but safe file removal during a live game is not fully proven. Live replacement is allowed only through PengVIn’s verified supported hot-swap path with a backup.

## Test scenario: no ambient dummy needed

The native menu contains:

1. Enabled
2. Controller (polls all four pad slots)
3. Slow-motion shot window
4. HUD overlay
5. Preferred clip
6. **Spawn test dummy: facing you**
7. **Spawn test dummy: facing away**
8. **Delete test dummy**
9. Close

Set **HUD overlay** to `no` to hide the status HUD without disabling Gun Fu. The menu still opens with **F7 / LB + View**, so the same row can restore it. The setting is also available as **PengVIn → Mods → Gun Fu → HUD overlay** and persists with the other mod configuration.

The worker creates a tagged, stationary practice ped 1.8 metres in front of you, with ground probing and 2,000 health. It is damageable, not invincible. Native target scoring strongly prefers this tagged ped without requiring a reverse event.

### Front-facing executions

1. Enable Gun Fu and VISE, enter the title, and equip a pistol with enough ammunition.
2. Open the menu with **F7** or **LB + View**.
3. Choose **Spawn test dummy: facing you**.
4. Set **Preferred clip** to one of:
   - `Head Off` — one shot
   - `Over The Hip` — one shot
   - `Leg And Head` — two shot phases
   - `Behind You` — one shot
5. Close the menu and press **G** or **LB + R3**.
6. When the HUD enters its `FIRE` window, press left mouse or **RT**. For `Leg And Head`, fire in each of its two shot windows. Each shot consumes your own ammunition.
7. Repeat with the other front-facing clips. `Automatic` rotates through suitable clips and avoids immediately repeating the last one when alternatives exist.

An execution releases itself after roughly eight seconds without the required shot. **G / LB + R3** releases it sooner.

### Rear-facing execution

1. Choose **Spawn test dummy: facing away**.
2. Set **Preferred clip** to `On Your Knees`.
3. Close the menu, start with **G / LB + R3**, and fire in the shot window.

The two spawn headings exist specifically to exercise both orientation classes; `On Your Knees` is the rear-facing clip.

### Throw, hold, and finishing moves

1. Spawn either dummy and press **T / LB + L3** to throw and hold it.
2. While holding, use **G** or **A** for the standing finish.
3. Use **T** or **D-pad down** to transition to the ground; use it again to stand back up.
4. On the ground, use **G** or **A** for the ground finish.
5. Use **Space / B** to release without a finishing move.

Choose **Delete test dummy** when finished. A newer spawn supersedes older requests. Pending requests time out after 10 seconds but remain pinned so a late ped can be deleted; failed deletion is retried every 250 ms. Hot state preserves ownership across watched-script reloads.

## Controls

| Action | Keyboard/mouse | Steam Input virtual Xbox layout |
|---|---|---|
| Open/close menu | F7 | LB + View |
| Start execution / release execution | G | LB + R3 |
| Throw and hold | T | LB + L3 |
| Fire in a shot window | Left mouse edge | RT crossing 0.5 |
| Pause/resume a sequence | Escape | Menu |
| Release held target | Space | B |
| Menu accept; holding finish | Enter | A |
| Menu back | Backspace | B |
| Menu navigation | Arrow keys | D-pad |

While holding, **G / A** selects the standing or ground finish and **T / D-pad down** toggles ground/stand. Controller **G** actions use the documented **LB + R3** chord; **A** is the simpler finish button. Controller **T** actions use **LB + L3**.

Menu opening **and closing** ticks are consumed so Accept/Back does not also fire, release, or pause in the game.

## Steam Controller, back paddles, and grips

Keep your full **Steam Input** implementation enabled. The port reads the virtual controller exposed through PengVIn’s `pad_state` for slots 0–3, using Xbox-layout buttons and triggers. It does not change `hid_steam`, `lizard_mode`, or your Steam configuration.

Back paddles and touch-sensitive grips work **only where your Steam Input layout maps them to the virtual buttons/actions above**. PengVIn’s standard pad state does not expose raw capacitive-grip bits. A chord such as LB + R3 needs both virtual inputs or an appropriate Steam Input multi-action mapping. The port does not silently remap your layout.

## Fidelity and cleanup limits

- Playback uses the recovered 101-bone local rotation samples, quaternion nlerp, 30 fps tracks, smoothstep shot blends, and native root motion. This is **not proof of exact upstream procedural control-rig/IK, placement physics, or root-motion fidelity**.
- Script time scale is saved relative to the current baseline and restored cooperatively. If another writer changes it, Gun Fu relinquishes control rather than overwriting the newer value. This still needs in-game verification.
- Normal PengVIn shutdown runs after the title thread exits. If a shutdown callback is off the script thread, the Rust port skips native time-scale/actor/ammo restoration with an explicit warning rather than making invalid native calls; it still emits pose-clear/dummy-delete events and resets its own state. Normal in-tick cleanup is unchanged.
- General actor-state restoration is incomplete. Cleanup currently forces player freeze/invincibility off; target ragdoll on; target event blocking/keep-task off; and does not release mission ownership. Existing states for which no verified getter is used can therefore be lost, and another actor mod can conflict. Target health restoration is approximate rather than an exact snapshot.
- Use a backup and the practice dummy while evaluating the port. Do not assume it is safe to combine with other mods that manipulate the same peds or global state.

## Tests

```bash
# Rust unit/mock tests, Python resource/pose-model tests, and official Luau checks.
make test

# The same suites directly, without the Makefile wrapper.
cargo test --workspace --all-targets --offline
GUNFU_SOURCE_ASI='' PYTHONDONTWRITEBYTECODE=1 \
  python3 -B -m unittest discover -s tests -v
python3 -B tests/run_luau_tests.py \
  --cli-dir "$HOME/.local/share/gunfu-pengvin/tools/luau-0.751"

# Optional: verify the original ASI hash and repeat read-only extraction.
# The ASI is parsed as data only; it is never loaded or executed.
make test GUNFU_SOURCE_ASI=/path/to/original/GunFu.asi

# Release build and ELF export/dependency inspection.
make inspect
```

Without `GUNFU_SOURCE_ASI`, the three original-ASI extraction tests are skipped. The official Luau runner looks in `~/.local/share/gunfu-pengvin/tools/luau-0.751`; set `LUAU_CLI_DIR` or `GUNFU_LUAU_CLI` to another directory containing `luau`, `luau-compile`, and `luau-analyze`.

The Luau analyzer declares the unavailable VISE host as `any`; that is not full VISE API type validation. The Python pose tests are model/source-contract tests, not a substitute for in-game VISE playback. The official-VM dummy scenarios use a mocked host and real production worker source.

## Provenance and notices

See [PROVENANCE.md](PROVENANCE.md), [docs/RESOURCE-FORMAT.md](docs/RESOURCE-FORMAT.md), [UPSTREAM-README.txt](UPSTREAM-README.txt), and [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). The upstream mod repository had no mod `LICENSE`; this repository does not invent one or grant rights to the upstream code/resources. The current Rust module does not statically link LLVM; legacy prototype notices remain in [LICENSE-llvm.txt](LICENSE-llvm.txt), and the vendored PengVIn SDK's MIT notice is preserved in `vendor/pengvin-mod/LICENSE`.

Unofficial fan mod. Not affiliated with or endorsed by Rockstar Games, Take-Two Interactive, Continental Mods, PengVIn, VISE, Valve, or their respective owners.
