#![allow(unsafe_op_in_unsafe_fn)]

//! Behavior-preserving Rust port of the Gun Fu C++ runtime and PengVIn entry.
//!
//! All methods marked `unsafe` that reach `Natives` are confined to PengVIn's
//! script-thread tick. Shutdown checks the thread before using the same path;
//! its documented off-thread fallback never invokes a script native. The
//! original Windows ASI is never loaded or executed.

use crate::codec::{
    CodecError, DummySpawnPacket, PosePacket, PoseRow, encode_clear_packet,
    encode_dummy_spawn_packet, encode_pose_packet,
};
use crate::hud::{make_hud_layout, should_draw_hud};
use crate::motion::{
    ActorPlacement, MOTION_PI, MotionError, MotionHeading, advance_root_heading, evaluate_motion,
    forward, make_sequence_placement, root_heading, wrap_pi,
};
use crate::native::{Handle, Natives, joaat};
use crate::resources::{
    Clip, Gfh1, Gfu5, Hold, PoseSample, ResourceError, ScalarTrack, Shot, ThrowGrid, Vec3,
    blend_samples, parse_gfh1, parse_gfu5, sample_track, sample_track_frame, sample_track_loop,
};
use crate::time_scale::{TimeScaleOwner, TimeScaleResult};
use crate::transport::{json_quote, make_vise_event_envelope};
use pengvin_mod::config::ConfigId;
use pengvin_mod::events::{EVENT_DEFERRED, EVENT_EXCLUDE_SELF};
use pengvin_mod::input::{
    BLOCK_ALL_PAD, BLOCK_KEYBOARD, BLOCK_MOUSE, BLOCK_PAD_NAV, MOUSE_LEFT, PAD_A, PAD_B,
    PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT, PAD_DPAD_UP, PAD_LEFT_SHOULDER, PAD_LEFT_THUMB,
    PAD_MENU, PAD_RIGHT_THUMB, PAD_VIEW, VK_BACK, VK_DOWN, VK_ESCAPE, VK_G, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_SPACE, VK_T, VK_UP,
};
use pengvin_mod::{Host, LogLevel, NativeMod, Utf8};
use std::any::Any;
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const FPS: f32 = 30.0;
const SEQUENCE_FADE_SECONDS: f32 = 0.24;
const SHOT_BLEND_SECONDS: f32 = 0.2;
const SHOT_WAIT_SECONDS: f32 = 8.0;
const EXPECTED_TITLE_TIMESTAMP: u32 = 1_794_606_036;
const TEST_DECOR_VALUE: i32 = 0x4755_4e31;
const INVALID_CONFIG: ConfigId = ConfigId::MAX;
const MAX_RESOURCE_SIZE: u64 = 64 * 1024 * 1024;

static INSTANCE_ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
struct PortError(String);

impl fmt::Display for PortError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for PortError {}

impl From<ResourceError> for PortError {
    fn from(error: ResourceError) -> Self {
        Self(error.to_string())
    }
}

impl From<MotionError> for PortError {
    fn from(error: MotionError) -> Self {
        Self(error.to_string())
    }
}

impl From<CodecError> for PortError {
    fn from(error: CodecError) -> Self {
        Self(error.to_string())
    }
}

type PortResult<T> = Result<T, PortError>;

fn port_error(message: impl Into<String>) -> PortError {
    PortError(message.into())
}

// These comparison forms preserve std::min/std::max/std::clamp NaN and
// signed-zero behavior instead of substituting f32::min/max/clamp semantics.
fn min_f32(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

fn max_f32(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

fn clamp_f32(value: f32, low: f32, high: f32) -> f32 {
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

fn clamp01(value: f32) -> f32 {
    clamp_f32(value, 0.0, 1.0)
}

fn smoothstep(value: f32) -> f32 {
    let t = clamp01(value);
    (3.0 - 2.0 * t) * t * t
}

fn distance_xy(a: Vec3, b: Vec3) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn finite_vec(value: Vec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

// std::to_string(float) is printf-style fixed notation with six digits after
// the decimal point, not Rust's shortest Display representation.
fn float_text(value: f32) -> String {
    if value.is_nan() {
        if value.is_sign_negative() {
            "-nan".to_owned()
        } else {
            "nan".to_owned()
        }
    } else {
        format!("{value:.6}")
    }
}

fn optional_float_text(value: Option<f32>) -> String {
    value.map_or_else(|| "unavailable".to_owned(), float_text)
}

fn vec_text(value: Vec3) -> String {
    format!(
        "({},{},{})",
        float_text(value.x),
        float_text(value.y),
        float_text(value.z)
    )
}

fn hex32(value: u32) -> String {
    format!("0x{value:08x}")
}

fn test_decor_name() -> u32 {
    joaat(b"gunfu_test_dummy")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Idle,
    Execution,
    Throw,
    Hold,
    Down,
    ExecuteS,
    ExecuteG,
    Up,
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Idle => "idle",
        Mode::Execution => "execution",
        Mode::Throw => "throw",
        Mode::Hold => "hold",
        Mode::Down => "ground",
        Mode::ExecuteS => "standing finish",
        Mode::ExecuteG => "ground finish",
        Mode::Up => "stand up",
    }
}

fn time_scale_result_name(result: TimeScaleResult) -> &'static str {
    match result {
        TimeScaleResult::Inactive => "inactive",
        TimeScaleResult::Unchanged => "unchanged",
        TimeScaleResult::Written => "written",
        TimeScaleResult::ExternalChange => "external-change",
        TimeScaleResult::Invalid => "invalid",
        TimeScaleResult::WriteFailed => "write-failed",
    }
}

#[derive(Default)]
struct InputState {
    menu: bool,
    pause: bool,
    execute: bool,
    throw_pressed: bool,
    fire: bool,
    release: bool,
    accept: bool,
    back: bool,
    up: bool,
    down: bool,
    left: bool,
    right: bool,
}

#[derive(Default)]
struct ActorMotion {
    handle: Handle,
    bones: Vec<i32>,
    placement: ActorPlacement,
    heading: MotionHeading,
    absolute_heading: f32,
    initial_root_yaw: f32,
    current_root_yaw: f32,
    have_root_yaw: bool,
    computed_position: Vec3,
    computed_heading: f32,
    mapped_bones: usize,
    pose_log_generation: u32,
    pose_log_emitted: bool,
}

struct Resources {
    gfu: Gfu5,
    gfh: Gfh1,
}

#[derive(Default)]
struct Runtime {
    resources_ready: bool,
    status: String,
    previous_keys: Vec<bool>,
    previous_buttons: u32,
    previous_right_trigger: f32,
    previous_mouse: u8,
    menu_open: bool,
    menu_index: i32,
    mode: Mode,
    sequence_active: bool,
    paused: bool,
    time_scale_owner: TimeScaleOwner,
    player: Handle,
    target: Handle,
    dummy_request_serial: u32,
    dummy_model_index: u32,
    active_clip: i32,
    last_clip: i32,
    clip_rotation: u32,
    weapon: u32,
    ammo_type: i32,
    saved_health: i32,
    saved_max_health: i32,
    saved_player_can_damage: bool,
    saved_target_can_damage: bool,
    damage_dealt: i32,
    last_target_health: i32,
    shots_fired: i32,
    sequence_time: f32,
    motion_diagnostic_frame: u32,
    motion_diagnostic_pending: bool,
    base_time: f32,
    state_time: f32,
    wait_time: f32,
    shot_clock: f32,
    phase_blend: f32,
    blend_time: f32,
    blend_shot_clock: f32,
    next_shot: u32,
    blend_shot_index: i32,
    waiting: bool,
    blend_active: bool,
    fire_requested: bool,
    ground: bool,
    player_motion: ActorMotion,
    target_motion: ActorMotion,
    last_player_sample: PoseSample,
    last_target_sample: PoseSample,
    rendered_player_sample: PoseSample,
    rendered_target_sample: PoseSample,
    transition_from_player: PoseSample,
    transition_from_target: PoseSample,
    have_last_samples: bool,
    next_frozen_pose: Option<Instant>,
    transition_active: bool,
    transition_time: f32,
    aim_base_heading: f32,
    grid_a: f32,
    grid_b: f32,
    grid_axes_initialized: bool,
    lethal_pending: bool,
    lethal_stage: i32,
    lethal_timer: f32,
    ammo_debt_active: bool,
    ammo_debt_frames: i32,
    ammo_before_shot: i32,
}

impl Runtime {
    fn new() -> Self {
        Self {
            status: "Loading resources...".to_owned(),
            previous_keys: vec![false; 256],
            active_clip: -1,
            last_clip: -1,
            saved_player_can_damage: true,
            saved_target_can_damage: true,
            blend_shot_index: -1,
            ..Self::default()
        }
    }
}

struct Shared {
    host: Host,
    natives: Natives,
    mod_dir: String,
    resources: OnceLock<Resources>,
    config_enabled: AtomicU32,
    config_controller: AtomicU32,
    config_slow_motion: AtomicU32,
    config_overlay: AtomicU32,
    config_menu_key: AtomicU32,
    config_clip: AtomicU32,
    config_spawn_dummy: AtomicU32,
    config_spawn_dummy_back: AtomicU32,
    config_delete_dummy: AtomicU32,
    ready_subscription: AtomicU64,
    generation: AtomicU32,
    transport_errors: AtomicU32,
    mouse_buttons: AtomicU8,
    mouse_fire_edge: AtomicBool,
    spawn_requested: AtomicBool,
    spawn_back_requested: AtomicBool,
    delete_requested: AtomicBool,
}

impl Shared {
    fn new(host: Host) -> Self {
        let invalid = || AtomicU32::new(INVALID_CONFIG);
        Self {
            natives: Natives::new(host),
            host,
            mod_dir: host.mod_dir().to_owned(),
            resources: OnceLock::new(),
            config_enabled: invalid(),
            config_controller: invalid(),
            config_slow_motion: invalid(),
            config_overlay: invalid(),
            config_menu_key: invalid(),
            config_clip: invalid(),
            config_spawn_dummy: invalid(),
            config_spawn_dummy_back: invalid(),
            config_delete_dummy: invalid(),
            ready_subscription: AtomicU64::new(0),
            generation: AtomicU32::new(0),
            transport_errors: AtomicU32::new(0),
            mouse_buttons: AtomicU8::new(0),
            mouse_fire_edge: AtomicBool::new(false),
            spawn_requested: AtomicBool::new(false),
            spawn_back_requested: AtomicBool::new(false),
            delete_requested: AtomicBool::new(false),
        }
    }

    fn resources(&self) -> &Resources {
        self.resources
            .get()
            .expect("Gun Fu resources must be loaded before runtime callbacks")
    }

    fn log(&self, level: LogLevel, text: &str) {
        if (self.host.raw().log as usize) != 0 {
            self.host.log(level, text);
        }
    }

    fn config_bool(&self, id: &AtomicU32, fallback: bool) -> bool {
        let id = id.load(Ordering::Acquire);
        if id == INVALID_CONFIG || (self.host.raw().config.get_bool as usize) == 0 {
            fallback
        } else {
            self.host.config().get_bool(id)
        }
    }

    fn config_int(&self, id: &AtomicU32, fallback: i64) -> i64 {
        let id = id.load(Ordering::Acquire);
        if id == INVALID_CONFIG || (self.host.raw().config.get_int as usize) == 0 {
            fallback
        } else {
            self.host.config().get_int(id)
        }
    }

    fn config_choice(&self, id: &AtomicU32) -> u32 {
        let id = id.load(Ordering::Acquire);
        if id == INVALID_CONFIG || (self.host.raw().config.get_choice as usize) == 0 {
            0
        } else {
            self.host.config().get_choice(id)
        }
    }

    fn set_bool(&self, id: &AtomicU32, value: bool) {
        let id = id.load(Ordering::Acquire);
        if id != INVALID_CONFIG && (self.host.raw().config.set_bool as usize) != 0 {
            let _ = self.host.config().set_bool(id, value);
        }
    }

    fn set_choice(&self, id: &AtomicU32, value: u32) {
        let id = id.load(Ordering::Acquire);
        if id != INVALID_CONFIG && (self.host.raw().config.set_choice as usize) != 0 {
            let _ = self.host.config().set_choice(id, value);
        }
    }

    fn emit_topic(&self, name: &str, payload: &str, flags: u32) -> bool {
        if (self.host.raw().events.emit as usize) == 0 {
            return false;
        }
        self.host.events().emit(name, payload, flags)
    }

    fn emit_vise_event(&self, name: &str, payload: &str) -> bool {
        let envelope = make_vise_event_envelope(name, payload);
        let ok = self.emit_topic("vise:emit_event", &envelope, EVENT_EXCLUDE_SELF);
        if !ok {
            let errors = self
                .transport_errors
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1);
            if errors == 1 || errors.is_multiple_of(60) {
                self.log(
                    LogLevel::Warn,
                    &format!("VISE event transport refused {name}"),
                );
            }
        }
        ok
    }

    fn emit_registration(&self) {
        let payload = format!(
            "{{\"name\":\"gunfu\",\"dir\":{}}}",
            json_quote(&format!("{}/scripts", self.mod_dir))
        );
        let _ = self.emit_topic(
            "vise:register_scripts",
            &payload,
            EVENT_DEFERRED | EVENT_EXCLUDE_SELF,
        );
    }

    fn emit_clear(&self, generation: u32) {
        let _ = self.emit_vise_event("gunfu.pose.clear", &encode_clear_packet(generation));
    }

    fn on_vise_ready(&self) {
        self.emit_registration();
        let generation = self.generation.load(Ordering::Acquire);
        self.emit_clear(generation);
        let _ = self.generation.fetch_add(1, Ordering::AcqRel);
    }

    fn on_config_button(&self, id: ConfigId) {
        if id == self.config_spawn_dummy.load(Ordering::Acquire) {
            self.spawn_requested.store(true, Ordering::Release);
        } else if id == self.config_spawn_dummy_back.load(Ordering::Acquire) {
            self.spawn_back_requested.store(true, Ordering::Release);
        } else if id == self.config_delete_dummy.load(Ordering::Acquire) {
            self.delete_requested.store(true, Ordering::Release);
        }
    }

    fn mouse(&self, buttons: u8) {
        let previous = self.mouse_buttons.load(Ordering::Acquire);
        self.mouse_buttons.store(buttons, Ordering::Release);
        if (buttons & MOUSE_LEFT as u8) != 0 && (previous & MOUSE_LEFT as u8) == 0 {
            self.mouse_fire_edge.store(true, Ordering::Release);
        }
    }

    fn on_script_thread(&self) -> bool {
        (self.host.raw().natives.on_script_thread as usize) != 0
            && self.host.natives().on_script_thread()
    }
}

fn lock_unpoison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn panic_text(payload: Box<dyn Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown Rust panic".to_owned()
    }
}

fn read_resource(path: &str) -> PortResult<Arc<[u8]>> {
    let mut input = File::open(path).map_err(|_| port_error(format!("cannot open {path}")))?;
    let end = input
        .seek(SeekFrom::End(0))
        .map_err(|_| port_error(format!("invalid resource size for {path}")))?;
    if end == 0 || end > MAX_RESOURCE_SIZE {
        return Err(port_error(format!("invalid resource size for {path}")));
    }
    let mut bytes = vec![0_u8; end as usize];
    input
        .seek(SeekFrom::Start(0))
        .and_then(|_| input.read_exact(&mut bytes))
        .map_err(|_| port_error(format!("cannot read {path}")))?;
    Ok(Arc::from(bytes))
}

fn load_resources(mod_dir: &str) -> PortResult<Resources> {
    let clip_bytes = read_resource(&format!("{mod_dir}/resources/GUNFU_CLIPS.gfu5"))?;
    let hold_bytes = read_resource(&format!("{mod_dir}/resources/GUNFU_HOLDS.gfh1"))?;
    let clips = parse_gfu5(clip_bytes)?;
    let holds = parse_gfh1(hold_bytes, &clips.bone_ids)?;
    if clips.clips.len() != 5 || holds.holds.len() != 5 || holds.grids.len() != 2 {
        return Err(port_error("unexpected Gun Fu resource counts"));
    }
    Ok(Resources {
        gfu: clips,
        gfh: holds,
    })
}

fn emit_pose(
    shared: &Shared,
    actor: &mut ActorMotion,
    sample: &PoseSample,
    topic: &str,
) -> PortResult<()> {
    let generation = shared.generation.load(Ordering::Acquire);
    let mut packet = PosePacket {
        generation,
        handle_lo: actor.handle.lo,
        handle_hi: actor.handle.hi,
        rows: Vec::new(),
    };
    let count = actor.bones.len().min(sample.rotations.len());
    packet.rows.reserve(count);
    for index in 0..count {
        let bone = actor.bones[index];
        if (0..=65_535).contains(&bone) {
            packet.rows.push(PoseRow {
                bone: bone as u16,
                rotation: sample.rotations[index],
            });
        }
    }
    let encoded = encode_pose_packet(&packet)?;
    let emitted = shared.emit_vise_event(topic, &encoded);
    if !actor.pose_log_emitted || actor.pose_log_generation != generation {
        actor.pose_log_emitted = true;
        actor.pose_log_generation = generation;
        shared.log(
            if emitted { LogLevel::Info } else { LogLevel::Warn },
            &format!(
                "Gun Fu pose {topic} generation={generation} mapped={}/{} emitted_rows={} transport={}",
                actor.mapped_bones,
                actor.bones.len(),
                packet.rows.len(),
                if emitted { "ok" } else { "refused" }
            ),
        );
    }
    Ok(())
}

unsafe fn apply_motion(
    shared: &Shared,
    actor: &mut ActorMotion,
    sample: &PoseSample,
    heading_hint: f32,
    use_heading_hint: bool,
    topic: &str,
    weight: f32,
) -> PortResult<PoseSample> {
    let Some(first_rotation) = sample.rotations.first() else {
        return Err(port_error("empty pose sample"));
    };
    let yaw = root_heading(first_rotation);
    if !actor.have_root_yaw {
        actor.initial_root_yaw = yaw;
        actor.have_root_yaw = true;
    }
    actor.current_root_yaw = yaw;
    // Advance the accumulator even for scalar-hint tracks so a later grid/hold
    // mode does not restart from an unrelated heading.
    let root_absolute = advance_root_heading(&mut actor.heading, yaw);
    actor.absolute_heading = if use_heading_hint {
        heading_hint
    } else {
        root_absolute
    };
    let evaluation = evaluate_motion(&actor.placement, sample, actor.absolute_heading, weight)?;
    actor.computed_position = evaluation.position;
    actor.computed_heading = evaluation.heading;
    shared
        .natives
        .set_coords_heading(actor.handle, evaluation.position, evaluation.heading);

    let mut transformed = sample.clone();
    transformed.rotations[0] = evaluation.root_rotation;
    emit_pose(shared, actor, &transformed, topic)?;
    Ok(transformed)
}

unsafe fn resolve_bones(
    shared: &Shared,
    actor: &mut ActorMotion,
    hashes: &[u32],
    name: &str,
) -> bool {
    actor.bones.clear();
    actor.bones.resize(hashes.len(), -1);
    actor.mapped_bones = 0;
    let mut missing = 0_usize;
    let mut missing_text = String::new();
    for (index, hash) in hashes.iter().copied().enumerate() {
        let bone = shared.natives.bone_index(actor.handle, hash);
        if (0..=65_535).contains(&bone) {
            actor.bones[index] = bone;
            actor.mapped_bones += 1;
        } else {
            missing += 1;
            if missing <= 12 {
                missing_text.push_str(&format!(" missing[{index}]={}(native {bone})", hex32(hash)));
            }
        }
    }
    if missing > 12 {
        missing_text.push_str(&format!(" plus {} more", missing - 12));
    }
    let ready = !actor.bones.is_empty() && actor.bones[0] >= 0 && actor.mapped_bones >= 8;
    shared.log(
        if ready {
            LogLevel::Info
        } else {
            LogLevel::Warn
        },
        &format!(
            "Gun Fu bones {name} mapped={}/{} root_index={} missing={missing}{missing_text}",
            actor.mapped_bones,
            hashes.len(),
            if actor.bones.is_empty() {
                -1
            } else {
                actor.bones[0]
            }
        ),
    );
    ready
}

impl Runtime {
    fn refresh_frozen_poses(&mut self, shared: &Shared) -> PortResult<()> {
        if !self.sequence_active || !self.have_last_samples {
            return Ok(());
        }
        let now = Instant::now();
        if self.next_frozen_pose.is_some_and(|next| now < next) {
            return Ok(());
        }
        self.next_frozen_pose = Some(now + Duration::from_millis(100));
        // Keep transformed overrides alive without advancing root motion,
        // transition clocks, shots, or gameplay state while time is frozen.
        emit_pose(
            shared,
            &mut self.player_motion,
            &self.rendered_player_sample,
            "gunfu.pose.player",
        )?;
        emit_pose(
            shared,
            &mut self.target_motion,
            &self.rendered_target_sample,
            "gunfu.pose.target",
        )?;
        Ok(())
    }

    fn read_input(&mut self, shared: &Shared) -> InputState {
        let mut result = InputState::default();
        let mut down = [false; 256];
        let mut edge = [false; 256];
        let mut sampled = [false; 256];
        let keys = [
            VK_G, VK_T, VK_SPACE, VK_ESCAPE, VK_RETURN, VK_BACK, VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN,
        ];
        for key in keys {
            let index = key as usize;
            down[index] = (shared.host.raw().input.is_key_down as usize) != 0
                && shared.host.input().is_key_down(key);
            edge[index] = down[index] && !self.previous_keys[index];
            self.previous_keys[index] = down[index];
            sampled[index] = true;
        }
        let configured_menu_key = shared.config_int(&shared.config_menu_key, 0x76) as i32;
        let menu_vk = configured_menu_key.clamp(0, 255) as u8;
        let menu_index = menu_vk as usize;
        if !sampled[menu_index] {
            down[menu_index] = (shared.host.raw().input.is_key_down as usize) != 0
                && shared.host.input().is_key_down(menu_vk);
            edge[menu_index] = down[menu_index] && !self.previous_keys[menu_index];
            self.previous_keys[menu_index] = down[menu_index];
        }

        let mut buttons = 0_u32;
        let mut right_trigger = 0.0_f32;
        if shared.config_bool(&shared.config_controller, true)
            && (shared.host.raw().input.pad_state as usize) != 0
        {
            for slot in 0..4 {
                if let Some(pad) = shared.host.input().pad_state(slot) {
                    buttons |= pad.buttons;
                    right_trigger = max_f32(right_trigger, pad.right_trigger);
                }
            }
        }
        let pad_edge = |bit: u32| (buttons & bit) != 0 && (self.previous_buttons & bit) == 0;
        let chord = |bits: u32| (buttons & bits) == bits && (self.previous_buttons & bits) != bits;
        let lb = PAD_LEFT_SHOULDER;
        result.menu = edge[menu_index] || chord(lb | PAD_VIEW);
        result.pause = edge[VK_ESCAPE as usize] || pad_edge(PAD_MENU);
        result.execute = edge[VK_G as usize] || chord(lb | PAD_RIGHT_THUMB);
        result.throw_pressed = edge[VK_T as usize] || chord(lb | PAD_LEFT_THUMB);
        result.release = edge[VK_SPACE as usize] || pad_edge(PAD_B);
        result.accept = edge[VK_RETURN as usize] || pad_edge(PAD_A);
        result.back = edge[VK_BACK as usize] || pad_edge(PAD_B);
        result.up = edge[VK_UP as usize] || pad_edge(PAD_DPAD_UP);
        result.down = edge[VK_DOWN as usize] || pad_edge(PAD_DPAD_DOWN);
        result.left = edge[VK_LEFT as usize] || pad_edge(PAD_DPAD_LEFT);
        result.right = edge[VK_RIGHT as usize] || pad_edge(PAD_DPAD_RIGHT);

        let mouse = shared.mouse_buttons.load(Ordering::Acquire);
        let mouse_edge = shared.mouse_fire_edge.swap(false, Ordering::AcqRel)
            || ((mouse & MOUSE_LEFT as u8) != 0 && (self.previous_mouse & MOUSE_LEFT as u8) == 0);
        result.fire = mouse_edge || (right_trigger >= 0.5 && self.previous_right_trigger < 0.5);
        self.previous_mouse = mouse;
        self.previous_buttons = buttons;
        self.previous_right_trigger = right_trigger;
        result
    }

    unsafe fn handle_menu(&mut self, shared: &Shared, input: &InputState) {
        if input.menu {
            self.menu_open = !self.menu_open;
            self.menu_index = 0;
            if self.sequence_active {
                self.update_time_scale(shared);
            }
            return;
        }
        if !self.menu_open {
            return;
        }
        if input.back || input.pause {
            self.menu_open = false;
            if self.sequence_active {
                self.update_time_scale(shared);
            }
            return;
        }
        const ITEMS: i32 = 9;
        if input.up {
            self.menu_index = (self.menu_index + ITEMS - 1) % ITEMS;
        }
        if input.down {
            self.menu_index = (self.menu_index + 1) % ITEMS;
        }
        let direction = i32::from(input.right) - i32::from(input.left);
        if direction != 0 {
            self.adjust_menu(shared, direction);
        }
        if input.accept {
            self.activate_menu(shared);
        }
    }

    unsafe fn adjust_menu(&mut self, shared: &Shared, direction: i32) {
        match self.menu_index {
            0 => {
                shared.set_bool(&shared.config_enabled, direction > 0);
                if direction < 0 && self.sequence_active {
                    self.cleanup(shared, "disabled");
                }
            }
            1 => shared.set_bool(&shared.config_controller, direction > 0),
            2 => shared.set_bool(&shared.config_slow_motion, direction > 0),
            3 => shared.set_bool(&shared.config_overlay, direction > 0),
            4 => {
                let current = shared.config_choice(&shared.config_clip).min(5) as i32;
                shared.set_choice(&shared.config_clip, ((current + direction + 6) % 6) as u32);
            }
            _ => {}
        }
    }

    fn activate_menu(&mut self, shared: &Shared) {
        match self.menu_index {
            0 => {
                let value = !shared.config_bool(&shared.config_enabled, true);
                shared.set_bool(&shared.config_enabled, value);
            }
            1 => {
                let value = !shared.config_bool(&shared.config_controller, true);
                shared.set_bool(&shared.config_controller, value);
            }
            2 => {
                let value = !shared.config_bool(&shared.config_slow_motion, true);
                shared.set_bool(&shared.config_slow_motion, value);
            }
            3 => {
                let value = !shared.config_bool(&shared.config_overlay, true);
                shared.set_bool(&shared.config_overlay, value);
            }
            4 => {
                let choice = (shared.config_choice(&shared.config_clip).min(5) + 1) % 6;
                shared.set_choice(&shared.config_clip, choice);
            }
            5 => {
                shared.spawn_requested.store(true, Ordering::Release);
                self.menu_open = false;
            }
            6 => {
                shared.spawn_back_requested.store(true, Ordering::Release);
                self.menu_open = false;
            }
            7 => {
                shared.delete_requested.store(true, Ordering::Release);
                self.menu_open = false;
            }
            8 => self.menu_open = false,
            _ => {}
        }
    }

    fn block_menu_input(&self, shared: &Shared) {
        if (shared.host.raw().input.block_title as usize) != 0 {
            shared
                .host
                .input()
                .block_title(BLOCK_KEYBOARD | BLOCK_ALL_PAD | BLOCK_MOUSE);
        }
    }

    unsafe fn block_sequence_input(&self, shared: &Shared) {
        let mut mask = BLOCK_KEYBOARD | BLOCK_PAD_NAV;
        if self.mode != Mode::Hold {
            mask |= BLOCK_MOUSE;
        }
        if (shared.host.raw().input.block_title as usize) != 0 {
            shared.host.input().block_title(mask);
        }
        for control in [
            "INPUT_JUMP",
            "INPUT_RELOAD",
            "INPUT_COVER",
            "INPUT_ENTER",
            "INPUT_DUCK",
            "INPUT_DIVE",
            "INPUT_SPRINT",
            "INPUT_PAUSE",
        ] {
            shared.natives.disable_control(joaat(control.as_bytes()));
        }
        if self.mode != Mode::Hold {
            shared.natives.disable_control(joaat(b"INPUT_ATTACK"));
            shared.natives.disable_firing();
        }
    }

    unsafe fn time_scale_diagnostic(
        &self,
        shared: &Shared,
        event: &str,
        desired: Option<f32>,
        result: TimeScaleResult,
        baseline: Option<f32>,
        last: Option<f32>,
    ) -> String {
        format!(
            "Gun Fu time scale {event} result={} baseline={} last={} current={} desired={} mode={}",
            time_scale_result_name(result),
            optional_float_text(baseline),
            optional_float_text(last),
            optional_float_text(shared.natives.time_scale()),
            optional_float_text(desired),
            mode_name(self.mode)
        )
    }

    unsafe fn begin_time_scale(&mut self, shared: &Shared) {
        let begun = self.time_scale_owner.begin(|| shared.natives.time_scale());
        let baseline = self.time_scale_owner.baseline();
        let diagnostic = self.time_scale_diagnostic(
            shared,
            "begin",
            baseline,
            if begun {
                TimeScaleResult::Unchanged
            } else {
                TimeScaleResult::Invalid
            },
            baseline,
            self.time_scale_owner.last(),
        );
        if !begun {
            shared.log(
                LogLevel::Warn,
                &format!(
                    "Gun Fu could not read the script time scale; world slow-motion/pause is disabled; {diagnostic}"
                ),
            );
        } else {
            shared.log(LogLevel::Info, &diagnostic);
        }
    }

    unsafe fn update_time_scale(&mut self, shared: &Shared) {
        if !self.sequence_active {
            return;
        }
        let mut factor = 1.0_f32;
        if self.paused || self.menu_open {
            factor = 0.0;
        } else if self.mode == Mode::Execution
            && self.waiting
            && shared.config_bool(&shared.config_slow_motion, true)
        {
            factor = 0.35;
        }
        let baseline = self.time_scale_owner.baseline();
        let desired = baseline.map(|value| value * factor);
        let result = self.time_scale_owner.update(
            factor,
            || shared.natives.time_scale(),
            |scale| shared.natives.set_time_scale(scale),
        );
        let mut diagnostic = String::new();
        if result != TimeScaleResult::Inactive && result != TimeScaleResult::Unchanged {
            diagnostic = self.time_scale_diagnostic(
                shared,
                "update",
                desired,
                result,
                baseline,
                self.time_scale_owner.last(),
            );
        }
        match result {
            TimeScaleResult::ExternalChange => shared.log(
                LogLevel::Warn,
                &format!(
                    "Gun Fu detected another time-scale writer; leaving the newer value untouched; {diagnostic}"
                ),
            ),
            TimeScaleResult::Invalid | TimeScaleResult::WriteFailed => shared.log(
                LogLevel::Warn,
                &format!(
                    "Gun Fu could not verify a time-scale write; leaving the current value untouched; {diagnostic}"
                ),
            ),
            TimeScaleResult::Written => shared.log(LogLevel::Info, &diagnostic),
            _ => {}
        }
    }

    unsafe fn restore_time_scale(&mut self, shared: &Shared) {
        let baseline = self.time_scale_owner.baseline();
        let last = self.time_scale_owner.last();
        let result = self.time_scale_owner.restore(
            || shared.natives.time_scale(),
            |scale| shared.natives.set_time_scale(scale),
        );
        let diagnostic =
            self.time_scale_diagnostic(shared, "restore", baseline, result, baseline, last);
        match result {
            TimeScaleResult::ExternalChange => shared.log(
                LogLevel::Warn,
                &format!(
                    "Gun Fu cleanup preserved a newer time-scale value from another writer; {diagnostic}"
                ),
            ),
            TimeScaleResult::Invalid | TimeScaleResult::WriteFailed => shared.log(
                LogLevel::Warn,
                &format!("Gun Fu could not verify time-scale restoration; {diagnostic}"),
            ),
            TimeScaleResult::Inactive => {}
            _ => shared.log(LogLevel::Info, &diagnostic),
        }
    }
}

impl Runtime {
    unsafe fn valid_player(&self, shared: &Shared, ped: Handle) -> bool {
        ped.valid()
            && shared.natives.exists(ped)
            && !shared.natives.dead(ped)
            && !shared.natives.in_vehicle(ped)
            && !shared.natives.ragdoll(ped)
            && !shared.natives.swimming(ped)
            && !shared.natives.falling(ped)
    }

    unsafe fn valid_target(&self, shared: &Shared, ped: Handle, player: Handle) -> bool {
        ped.valid()
            && ped != player
            && shared.natives.exists(ped)
            && !shared.natives.dead(ped)
            && shared.natives.human(ped)
            && !shared.natives.player(ped)
            && !shared.natives.in_vehicle(ped)
            && !shared.natives.ragdoll(ped)
            && !shared.natives.swimming(ped)
            && !shared.natives.falling(ped)
            && !shared.natives.story_character(ped)
    }

    unsafe fn orientation(&self, shared: &Shared, player: Handle, target: Handle) -> i32 {
        let p = shared.natives.coords(player);
        let t = shared.natives.coords(target);
        let length = distance_xy(p, t);
        if length <= 0.0001 {
            return 0;
        }
        let direction = Vec3 {
            x: (t.x - p.x) / length,
            y: (t.y - p.y) / length,
            z: 0.0,
        };
        let target_forward = forward(shared.natives.heading(target));
        let dot = direction.x * target_forward.x + direction.y * target_forward.y;
        if dot > 0.35 { 1 } else { 0 }
    }

    unsafe fn is_test_dummy(&self, shared: &Shared, ped: Handle) -> bool {
        let mut value = 0_i32;
        shared.natives.decor_int(ped, test_decor_name(), &mut value) && value == TEST_DECOR_VALUE
    }

    unsafe fn find_target(&mut self, shared: &Shared, player: Handle, out: &mut Handle) -> bool {
        let origin = shared.natives.coords(player);
        let player_forward = forward(shared.natives.heading(player));
        let camera_forward = forward(shared.natives.camera_rotation().z);
        let mut best_score = f32::INFINITY;
        let mut found = false;
        for candidate in shared.natives.nearby_peds(player) {
            if !self.valid_target(shared, candidate, player) {
                continue;
            }
            let position = shared.natives.coords(candidate);
            let distance = distance_xy(origin, position);
            if distance < 0.35
                || distance > 2.4
                || (position.z - origin.z).abs() > 2.0
                || distance <= 0.0001
            {
                continue;
            }
            let direction = Vec3 {
                x: (position.x - origin.x) / distance,
                y: (position.y - origin.y) / distance,
                z: 0.0,
            };
            let player_dot = direction.x * player_forward.x + direction.y * player_forward.y;
            let camera_dot = direction.x * camera_forward.x + direction.y * camera_forward.y;
            let facing = max_f32(player_dot, camera_dot);
            if facing < 0.35 {
                continue;
            }
            // Prefer only our own tagged practice ped, without adding a
            // reverse event or a second handle owner.
            let score = distance + (1.0 - facing)
                - if self.is_test_dummy(shared, candidate) {
                    100.0
                } else {
                    0.0
                };
            if score < best_score {
                best_score = score;
                *out = candidate;
                found = true;
            }
        }
        if !found {
            self.status = "Gun Fu: nobody close enough in front of you.".to_owned();
        }
        found
    }

    unsafe fn ammo(&self, shared: &Shared) -> Option<i32> {
        shared.natives.ammo(self.player, self.ammo_type)
    }

    unsafe fn has_ammo(&self, shared: &Shared) -> bool {
        self.ammo(shared).is_some_and(|available| available != 0)
    }

    fn select_clip(&mut self, shared: &Shared, orientation_class: i32, available_ammo: i32) -> i32 {
        let resources = shared.resources();
        let preferred = shared.config_choice(&shared.config_clip);
        let fits = |index: usize| {
            let clip = &resources.gfu.clips[index];
            clip.orientation == orientation_class as u32
                && (available_ammo < 0 || available_ammo >= clip.shot_count as i32)
        };
        if preferred >= 1
            && preferred <= resources.gfu.clips.len() as u32
            && fits((preferred - 1) as usize)
        {
            return (preferred - 1) as i32;
        }
        let mut candidates = Vec::new();
        for index in 0..resources.gfu.clips.len() {
            if fits(index) {
                candidates.push(index as u32);
            }
        }
        if candidates.is_empty() {
            return -1;
        }
        if candidates.len() > 1 && self.last_clip >= 0 {
            candidates.retain(|candidate| *candidate != self.last_clip as u32);
        }
        let rotation = self.clip_rotation;
        self.clip_rotation = self.clip_rotation.wrapping_add(1);
        candidates[(rotation as usize) % candidates.len()] as i32
    }

    unsafe fn try_start(&mut self, shared: &Shared, throw_mode: bool, player_ready: bool) {
        if !self.resources_ready || self.sequence_active || !player_ready {
            return;
        }
        self.player = shared.natives.player_ped();
        if !self.valid_player(shared, self.player) {
            self.status = "Get out of the vehicle and stand up first.".to_owned();
            return;
        }
        self.weapon = shared.natives.current_weapon(self.player);
        let group = shared.natives.weapon_group(self.weapon);
        if self.weapon == 0
            || ((group as u32) != joaat(b"GROUP_PISTOL")
                && (group as u32) != joaat(b"GROUP_REVOLVER"))
        {
            self.status = "Take a pistol in your hand first.".to_owned();
            return;
        }
        self.ammo_type = shared.natives.ammo_type(self.player, self.weapon);
        let available_ammo = self.ammo(shared);
        if self.ammo_type == 0 || available_ammo.is_none() {
            self.status = "Ammo could not be read.".to_owned();
            return;
        }
        let available_ammo = available_ammo.unwrap();
        if available_ammo == 0 {
            self.status = "No ammo left.".to_owned();
            return;
        }
        let mut target = Handle::default();
        if !self.find_target(shared, self.player, &mut target) {
            return;
        }
        let orientation_class = self.orientation(shared, self.player, target);
        let clip_index = if throw_mode {
            -1
        } else {
            self.select_clip(shared, orientation_class, available_ammo)
        };
        if !throw_mode && clip_index < 0 {
            self.status = "None of the executions fits here or your remaining ammo.".to_owned();
            return;
        }
        self.target = target;
        self.active_clip = clip_index;
        let resources = shared.resources();
        let placement = if throw_mode {
            resources.gfh.placement
        } else {
            resources.gfu.clips[clip_index as usize].placement
        };
        let player_position = shared.natives.coords(self.player);
        let player_heading = shared.natives.heading(self.player);
        let target_position = shared.natives.coords(self.target);
        let target_heading = shared.natives.heading(self.target);
        let mut sequence = make_sequence_placement(
            player_position,
            player_heading,
            target_position,
            target_heading,
            placement,
            throw_mode,
            orientation_class,
        );

        // Keep the original entity origin one metre above the latched ground.
        // A failed probe deliberately leaves `ground` unchanged.
        let mut ground = player_position.z;
        let probe_z = max_f32(player_position.z, target_position.z) + 2.0;
        let probe = Vec3 {
            x: sequence.target.desired_position.x,
            y: sequence.target.desired_position.y,
            z: probe_z,
        };
        let _ = shared.natives.ground_z(probe, &mut ground);
        sequence.player.desired_position.z = ground + 1.0;
        sequence.target.desired_position.z = ground + 1.0;

        // Validate the final shared placement, then restore the captured
        // initial transforms. Later mode changes never recapture these pairs.
        shared.natives.set_coords_heading(
            self.player,
            sequence.player.desired_position,
            sequence.player.desired_heading,
        );
        shared.natives.set_coords_heading(
            self.target,
            sequence.target.desired_position,
            sequence.target.desired_heading,
        );
        let room = shared.natives.clear_los(self.player, self.target);
        shared
            .natives
            .set_coords_heading(self.player, player_position, player_heading);
        shared
            .natives
            .set_coords_heading(self.target, target_position, target_heading);
        if !room {
            self.status = "There's no room, or something is in the way.".to_owned();
            self.player = Handle::default();
            self.target = Handle::default();
            return;
        }

        self.saved_health = shared.natives.health(self.target).max(1);
        self.saved_max_health = self
            .saved_health
            .max(shared.natives.max_health(self.target));
        self.saved_player_can_damage = shared.natives.can_be_damaged(self.player);
        self.saved_target_can_damage = shared.natives.can_be_damaged(self.target);
        self.damage_dealt = 0;
        self.last_target_health = 2000;
        self.ammo_debt_active = false;
        self.lethal_pending = false;
        self.lethal_stage = 0;
        self.shots_fired = 0;
        shared.natives.mission_entity(self.target);
        shared.natives.block_events(self.target, true);
        shared.natives.keep_task(self.target, true);
        shared.natives.clear_tasks(self.target);
        shared.natives.stand_still(self.target, 60_000);
        shared.natives.can_ragdoll(self.target, false);
        shared.natives.set_max_health(self.target, 2000);
        shared.natives.set_health(self.target, 2000);
        shared.natives.freeze(self.target, true);
        shared.natives.freeze(self.player, true);
        shared.natives.invincible(self.player, true);
        if !shared.natives.weapon_ready(self.player) {
            shared.natives.refill_current_weapon(self.player);
        }
        self.mode = if throw_mode {
            Mode::Throw
        } else {
            Mode::Execution
        };
        self.begin_time_scale(shared);
        self.sequence_active = true;
        self.paused = false;
        self.ground = false;
        self.waiting = false;
        self.blend_active = false;
        self.fire_requested = false;
        self.sequence_time = 0.0;
        self.motion_diagnostic_pending = true;
        self.motion_diagnostic_frame = 0;
        self.base_time = 0.0;
        self.state_time = 0.0;
        self.wait_time = 0.0;
        self.shot_clock = 0.0;
        self.phase_blend = 0.0;
        self.next_shot = 0;
        self.blend_shot_index = -1;
        self.have_last_samples = false;
        self.transition_active = false;
        self.grid_axes_initialized = false;
        self.next_frozen_pose = None;
        let generation = shared.generation.load(Ordering::Acquire);
        shared.emit_clear(generation);
        let _ = shared.generation.fetch_add(1, Ordering::AcqRel);
        self.player_motion = ActorMotion::default();
        self.target_motion = ActorMotion::default();
        self.player_motion.handle = self.player;
        self.target_motion.handle = self.target;
        self.player_motion.placement = sequence.player;
        self.target_motion.placement = sequence.target;
        let bone_ids = &shared.resources().gfu.bone_ids;
        let player_bones_ready = resolve_bones(shared, &mut self.player_motion, bone_ids, "player");
        let target_bones_ready = resolve_bones(shared, &mut self.target_motion, bone_ids, "target");
        if !player_bones_ready || !target_bones_ready {
            self.cleanup(shared, "the game's skeleton could not be read");
            return;
        }
        if !throw_mode {
            self.last_clip = clip_index;
        }
        self.status = if throw_mode {
            "Throw started. Space/B releases.".to_owned()
        } else {
            format!(
                "Execution: {}",
                shared.resources().gfu.clips[clip_index as usize].display_name
            )
        };
        shared.log(LogLevel::Info, &self.status);
    }

    unsafe fn tick(
        &mut self,
        shared: &Shared,
        _frame: u32,
        dt: f64,
        player_ready: bool,
    ) -> PortResult<()> {
        let delta = if dt.is_finite() {
            clamp_f32(dt as f32, 0.0, 0.1)
        } else {
            0.0
        };
        let input = self.read_input(shared);
        self.fire_requested = false;
        let spawn_back = shared.spawn_back_requested.swap(false, Ordering::AcqRel);
        let spawn_front = shared.spawn_requested.swap(false, Ordering::AcqRel);
        if spawn_back || spawn_front {
            self.request_test_dummy(shared, player_ready, spawn_back)?;
        }
        if shared.delete_requested.swap(false, Ordering::AcqRel) {
            self.delete_test_dummy(shared);
        }
        if !shared.config_bool(&shared.config_enabled, true) {
            if self.sequence_active {
                self.cleanup(shared, "disabled");
            }
            self.menu_open = false;
            return Ok(());
        }

        // A menu must never postpone actor-loss cleanup and leave time frozen.
        if self.sequence_active {
            let menu_player = shared.natives.player_ped();
            if !player_ready
                || !menu_player.valid()
                || menu_player != self.player
                || !shared.natives.exists(self.player)
                || !shared.natives.exists(self.target)
            {
                self.cleanup(
                    shared,
                    if player_ready {
                        "cut short: an actor is gone"
                    } else {
                        "cut short: you're gone"
                    },
                );
                self.draw_hud(shared);
                return Ok(());
            }
        }

        let menu_was_open = self.menu_open;
        self.handle_menu(shared, &input);
        if self.menu_open || menu_was_open {
            if self.sequence_active {
                self.update_time_scale(shared);
                if self.menu_open || self.paused {
                    self.refresh_frozen_poses(shared)?;
                }
            }
            // Consume the closing tick too, so B/Escape/A cannot also act.
            self.block_menu_input(shared);
            self.draw_hud(shared);
            return Ok(());
        }
        if !player_ready {
            if self.sequence_active {
                self.cleanup(shared, "cut short: you're gone");
            }
            self.draw_hud(shared);
            return Ok(());
        }
        let current_player = shared.natives.player_ped();
        if self.sequence_active {
            if !current_player.valid()
                || current_player != self.player
                || !shared.natives.exists(self.player)
                || !shared.natives.exists(self.target)
            {
                self.cleanup(shared, "cut short: an actor is gone");
                self.draw_hud(shared);
                return Ok(());
            }
            if input.pause {
                self.paused = !self.paused;
                self.status = if self.paused {
                    "Paused. Esc/Menu resumes.".to_owned()
                } else {
                    "Resumed.".to_owned()
                };
            }
            self.handle_sequence_input(shared, &input);
            if !self.sequence_active {
                self.draw_hud(shared);
                return Ok(());
            }
            if self.paused {
                self.update_time_scale(shared);
                self.refresh_frozen_poses(shared)?;
                self.block_menu_input(shared);
                self.draw_hud(shared);
                return Ok(());
            }
            self.update_time_scale(shared);
            self.block_sequence_input(shared);
            shared.natives.no_collision(self.player, self.target, true);
            shared.natives.no_collision(self.target, self.player, true);
            self.observe_target_damage(shared);
            self.update_lethal_fallback(shared, delta);
            let _ = self.account_ammo(shared, false);
            if !self.sequence_active {
                self.draw_hud(shared);
                return Ok(());
            }
            match self.mode {
                Mode::Execution => self.update_execution(shared, delta)?,
                Mode::Throw | Mode::Down | Mode::ExecuteS | Mode::ExecuteG | Mode::Up => {
                    self.update_hold_transition(shared, delta)?
                }
                Mode::Hold => self.update_holding(shared, delta)?,
                Mode::Idle => {}
            }
        } else {
            self.player = current_player;
            if input.execute {
                self.try_start(shared, false, player_ready);
            } else if input.throw_pressed {
                self.try_start(shared, true, player_ready);
            }
        }
        self.draw_hud(shared);
        Ok(())
    }
}

fn append_actor_diagnostic(
    text: &mut String,
    name: &str,
    actor: &ActorMotion,
    sample: &PoseSample,
    actual_position: Vec3,
    actual_heading: f32,
) {
    text.push_str(&format!(
        " {name}{{yaw={}->{},absolute={},root={},placement={}->{},placement_headings={}->{},computed={}@{},actual={}@{}}}",
        float_text(actor.initial_root_yaw),
        float_text(actor.current_root_yaw),
        float_text(actor.absolute_heading),
        vec_text(sample.root),
        vec_text(actor.placement.initial_position),
        vec_text(actor.placement.desired_position),
        float_text(actor.placement.initial_heading),
        float_text(actor.placement.desired_heading),
        vec_text(actor.computed_position),
        float_text(actor.computed_heading),
        vec_text(actual_position),
        float_text(actual_heading)
    ));
}

impl Runtime {
    unsafe fn log_motion_diagnostics(&mut self, shared: &Shared, motion_weight: f32) {
        let diagnostic_frame = self.motion_diagnostic_frame;
        self.motion_diagnostic_frame = self.motion_diagnostic_frame.wrapping_add(1);
        if !self.motion_diagnostic_pending && !diagnostic_frame.is_multiple_of(30) {
            return;
        }
        self.motion_diagnostic_pending = false;
        let actual_player = shared.natives.coords(self.player);
        let actual_target = shared.natives.coords(self.target);
        let actual_player_heading = shared.natives.heading(self.player);
        let actual_target_heading = shared.natives.heading(self.target);
        let resources = shared.resources();
        let clip = if self.active_clip >= 0 {
            resources.gfu.clips[self.active_clip as usize]
                .display_name
                .as_str()
        } else {
            mode_name(self.mode)
        };
        let track_time = if self.mode == Mode::Execution {
            self.base_time
        } else {
            self.state_time
        };
        let mut text = format!(
            "Gun Fu motion clip={clip} mode={} frame={} shot_frame={} waiting={} weight={}",
            mode_name(self.mode),
            float_text(track_time * FPS),
            float_text(self.shot_clock * FPS),
            if self.waiting { "true" } else { "false" },
            float_text(motion_weight)
        );
        append_actor_diagnostic(
            &mut text,
            "player",
            &self.player_motion,
            &self.last_player_sample,
            actual_player,
            actual_player_heading,
        );
        append_actor_diagnostic(
            &mut text,
            "target",
            &self.target_motion,
            &self.last_target_sample,
            actual_target,
            actual_target_heading,
        );
        text.push_str(&format!(
            " distance_xy={}",
            float_text(distance_xy(actual_player, actual_target))
        ));
        shared.log(LogLevel::Info, &text);
    }

    // This is a direct state-machine port; keep its explicit frame inputs.
    #[allow(clippy::too_many_arguments)]
    unsafe fn apply_frame(
        &mut self,
        shared: &Shared,
        mut player_sample: PoseSample,
        mut target_sample: PoseSample,
        player_hint: f32,
        target_hint: f32,
        use_hints: bool,
        delta: f32,
    ) -> PortResult<()> {
        self.sequence_time += delta;
        let motion_weight = smoothstep(self.sequence_time / SEQUENCE_FADE_SECONDS);
        if self.transition_active {
            self.transition_time += delta;
            let weight = smoothstep(self.transition_time / SHOT_BLEND_SECONDS);
            player_sample = blend_samples(&self.transition_from_player, &player_sample, weight)?;
            target_sample = blend_samples(&self.transition_from_target, &target_sample, weight)?;
            if self.transition_time >= SHOT_BLEND_SECONDS {
                self.transition_active = false;
            }
        }
        let rendered_player = apply_motion(
            shared,
            &mut self.player_motion,
            &player_sample,
            player_hint,
            use_hints,
            "gunfu.pose.player",
            motion_weight,
        )?;
        let rendered_target = apply_motion(
            shared,
            &mut self.target_motion,
            &target_sample,
            target_hint,
            use_hints,
            "gunfu.pose.target",
            motion_weight,
        )?;
        self.last_player_sample = player_sample;
        self.last_target_sample = target_sample;
        self.rendered_player_sample = rendered_player;
        self.rendered_target_sample = rendered_target;
        self.have_last_samples = true;
        self.log_motion_diagnostics(shared, motion_weight);
        Ok(())
    }

    unsafe fn set_mode(&mut self, shared: &Shared, next: Mode) {
        if self.have_last_samples {
            self.transition_from_player = self.last_player_sample.clone();
            self.transition_from_target = self.last_target_sample.clone();
            self.transition_active = true;
            self.transition_time = 0.0;
        }
        self.mode = next;
        self.motion_diagnostic_pending = true;
        self.state_time = 0.0;
        self.wait_time = 0.0;
        self.shot_clock = 0.0;
        self.phase_blend = 0.0;
        self.next_shot = 0;
        self.waiting = false;
        self.blend_active = false;
        self.blend_shot_index = -1;
        if next == Mode::Hold {
            self.aim_base_heading = shared.natives.heading(self.player);
            self.grid_axes_initialized = false;
        }
        self.status = mode_name(next).to_owned();
    }

    fn transition_hold<'a>(&self, shared: &'a Shared) -> &'a Hold {
        let holds = &shared.resources().gfh.holds;
        match self.mode {
            Mode::Throw => &holds[0],
            Mode::ExecuteS => &holds[1],
            Mode::Down => &holds[2],
            Mode::ExecuteG => &holds[3],
            Mode::Up => &holds[4],
            _ => &holds[0],
        }
    }

    fn sample_scalars(track: &ScalarTrack, time: f32) -> PortResult<(f32, f32)> {
        if track.frames == 0 {
            return Ok((0.0, 0.0));
        }
        let frame = clamp_f32(time * FPS, 0.0, track.frames.wrapping_sub(1) as f32);
        let lower = frame as u32;
        let upper = lower.wrapping_add(1).min(track.frames.wrapping_sub(1));
        let weight = frame - lower as f32;
        let a = track.get(lower)?;
        let b = track.get(upper)?;
        Ok((a.0 + (b.0 - a.0) * weight, a.1 + (b.1 - a.1) * weight))
    }

    unsafe fn handle_sequence_input(&mut self, shared: &Shared, input: &InputState) {
        if self.mode == Mode::Execution {
            if input.execute {
                self.cleanup(shared, "let go");
            } else if input.fire {
                self.fire_requested = true;
            }
            return;
        }
        if matches!(self.mode, Mode::ExecuteS | Mode::ExecuteG | Mode::Up) {
            return;
        }
        if input.release {
            self.cleanup(shared, "let go");
            return;
        }
        if self.mode == Mode::Throw {
            return;
        }
        match self.mode {
            Mode::Hold => {
                if input.execute || input.accept {
                    self.begin_hold_execution(shared, false);
                } else if input.throw_pressed || input.down {
                    self.set_mode(shared, Mode::Down);
                }
            }
            Mode::Down => {
                if input.execute || input.accept {
                    self.begin_hold_execution(shared, true);
                } else if input.throw_pressed || input.down {
                    self.set_mode(shared, Mode::Up);
                }
            }
            _ => {}
        }
    }

    unsafe fn begin_hold_execution(&mut self, shared: &Shared, ground: bool) {
        if !self.has_ammo(shared) {
            self.cleanup(shared, "Out of ammo. Gun Fu lets them go");
            return;
        }
        self.ground = ground;
        self.set_mode(
            shared,
            if ground {
                Mode::ExecuteG
            } else {
                Mode::ExecuteS
            },
        );
    }

    unsafe fn update_execution(&mut self, shared: &Shared, delta: f32) -> PortResult<()> {
        let clip: &Clip = &shared.resources().gfu.clips[self.active_clip as usize];
        if self.waiting {
            self.wait_time += delta;
            self.shot_clock += delta;
            self.phase_blend += delta;
            if self.fire_requested {
                self.fire_requested = false;
                if !self.has_ammo(shared) {
                    self.cleanup(shared, "Out of ammo. Gun Fu lets them go");
                    return Ok(());
                }
                let fired = self.next_shot;
                let shot = clip.shot_slots[fired as usize];
                self.fire_shot(shared, shot);
                if !self.sequence_active {
                    return Ok(());
                }
                self.next_shot = self.next_shot.wrapping_add(1);
                self.blend_shot_index = fired as i32;
                self.blend_shot_clock = self.shot_clock;
                self.blend_time = 0.0;
                self.blend_active = true;
                self.waiting = false;
                self.base_time = clip.shot_slots[fired as usize].time;
            } else if self.wait_time >= SHOT_WAIT_SECONDS + SHOT_BLEND_SECONDS {
                self.cleanup(shared, "you waited too long: let go");
                return Ok(());
            }
        } else {
            self.base_time += delta;
            if self.blend_active {
                self.blend_time += delta;
                self.blend_shot_clock += delta;
                if self.blend_time >= SHOT_BLEND_SECONDS {
                    self.blend_active = false;
                }
            }
            if self.next_shot < clip.shot_count
                && self.base_time >= clip.shot_slots[self.next_shot as usize].time
            {
                self.base_time = clip.shot_slots[self.next_shot as usize].time;
                self.waiting = true;
                self.wait_time = 0.0;
                self.shot_clock = 0.0;
                self.phase_blend = 0.0;
            } else if self.base_time >= clip.duration && self.next_shot >= clip.shot_count {
                self.cleanup(shared, "over, they live");
                return Ok(());
            }
        }

        let mut player_sample;
        let mut target_sample;
        if self.waiting {
            let shot = self.next_shot as usize;
            let weight = smoothstep(self.phase_blend / SHOT_BLEND_SECONDS);
            player_sample = blend_samples(
                &sample_track(&clip.player_base, self.base_time)?,
                &sample_track_loop(&clip.player_shots[shot], self.shot_clock)?,
                weight,
            )?;
            target_sample = blend_samples(
                &sample_track(&clip.target_base, self.base_time)?,
                &sample_track_loop(&clip.target_shots[shot], self.shot_clock)?,
                weight,
            )?;
        } else {
            player_sample = sample_track(&clip.player_base, self.base_time)?;
            target_sample = sample_track(&clip.target_base, self.base_time)?;
            if self.blend_active && self.blend_shot_index >= 0 {
                let shot = self.blend_shot_index as usize;
                let weight = 1.0 - smoothstep(self.blend_time / SHOT_BLEND_SECONDS);
                player_sample = blend_samples(
                    &player_sample,
                    &sample_track_loop(&clip.player_shots[shot], self.blend_shot_clock)?,
                    weight,
                )?;
                target_sample = blend_samples(
                    &target_sample,
                    &sample_track_loop(&clip.target_shots[shot], self.blend_shot_clock)?,
                    weight,
                )?;
            }
        }
        self.apply_frame(shared, player_sample, target_sample, 0.0, 0.0, false, delta)
    }

    unsafe fn update_hold_transition(&mut self, shared: &Shared, delta: f32) -> PortResult<()> {
        let hold = self.transition_hold(shared);
        self.state_time += delta;
        if matches!(self.mode, Mode::ExecuteS | Mode::ExecuteG)
            && self.next_shot < hold.shot_count
            && self.state_time >= hold.shot_slots[self.next_shot as usize].time
        {
            if !self.has_ammo(shared) {
                self.cleanup(shared, "no round left");
                return Ok(());
            }
            let shot = hold.shot_slots[self.next_shot as usize];
            self.fire_shot(shared, shot);
            if !self.sequence_active {
                return Ok(());
            }
            self.next_shot = self.next_shot.wrapping_add(1);
        }
        if self.state_time >= hold.duration {
            match self.mode {
                Mode::Throw | Mode::Down | Mode::Up => {
                    self.set_mode(shared, Mode::Hold);
                    return Ok(());
                }
                Mode::ExecuteS | Mode::ExecuteG => {
                    self.cleanup(shared, "done");
                    return Ok(());
                }
                _ => {}
            }
        }
        let current = self.transition_hold(shared);
        let time = min_f32(self.state_time, current.duration);
        let player_sample = sample_track(&current.player, time)?;
        let target_sample = sample_track(&current.target, time)?;
        let player_scalars = Self::sample_scalars(&current.scalars, time)?;
        let target_scalars = Self::sample_scalars(&current.scalars, time)?;
        self.apply_frame(
            shared,
            player_sample,
            target_sample,
            player_scalars.0,
            target_scalars.1,
            true,
            delta,
        )
    }

    fn axis_cell(axis: &[f32], value: f32) -> (u32, f32) {
        if value <= axis[0] {
            return (0, 0.0);
        }
        if value >= axis[axis.len() - 1] {
            return (axis.len().wrapping_sub(2) as u32, 1.0);
        }
        for index in 0..axis.len() - 1 {
            if value >= axis[index] && value < axis[index + 1] {
                let width = axis[index + 1] - axis[index];
                return (
                    index as u32,
                    if width > 0.0 {
                        (value - axis[index]) / width
                    } else {
                        0.0
                    },
                );
            }
        }
        (0, 0.0)
    }

    fn sample_grid(grid: &ThrowGrid, a: f32, b: f32) -> PortResult<PoseSample> {
        let (a0, a_weight) = Self::axis_cell(&grid.axis_a, a);
        let (b0, b_weight) = Self::axis_cell(&grid.axis_b, b);
        let a1 = a0.wrapping_add(1).min(grid.count_a.wrapping_sub(1));
        let b1 = b0.wrapping_add(1).min(grid.count_b.wrapping_sub(1));
        let frame = |x: u32, y: u32| -> PortResult<PoseSample> {
            Ok(sample_track_frame(&grid.grid, grid.grid_index(x, y)?)?)
        };
        let low = blend_samples(&frame(a0, b0)?, &frame(a1, b0)?, a_weight)?;
        let high = blend_samples(&frame(a0, b1)?, &frame(a1, b1)?, a_weight)?;
        Ok(blend_samples(&low, &high, b_weight)?)
    }

    unsafe fn update_holding(&mut self, shared: &Shared, delta: f32) -> PortResult<()> {
        self.state_time += delta;
        let grid = &shared.resources().gfh.grids[if self.ground { 1 } else { 0 }];
        let camera = shared.natives.camera_rotation();
        let target_a = wrap_pi(camera.z - self.aim_base_heading);
        let target_b = camera.x;
        if !self.grid_axes_initialized {
            self.grid_a = target_a;
            self.grid_b = target_b;
            self.grid_axes_initialized = true;
        } else {
            let blend = clamp01(delta * 5.0);
            self.grid_a += wrap_pi(target_a - self.grid_a) * blend;
            self.grid_b += (target_b - self.grid_b) * blend;
        }
        self.grid_a = clamp_f32(
            self.grid_a,
            grid.axis_a[0],
            grid.axis_a[grid.axis_a.len() - 1],
        );
        self.grid_b = clamp_f32(
            self.grid_b,
            grid.axis_b[0],
            grid.axis_b[grid.axis_b.len() - 1],
        );
        let mut player_sample = Self::sample_grid(grid, self.grid_a, self.grid_b)?;
        let target_sample = sample_track_loop(&grid.target, self.state_time)?;
        let transition_player = sample_track_loop(&grid.player, self.state_time)?;
        player_sample = blend_samples(&player_sample, &transition_player, 0.35)?;
        self.apply_frame(shared, player_sample, target_sample, 0.0, 0.0, false, delta)
    }
}

impl Runtime {
    unsafe fn muzzle_position(&self, shared: &Shared) -> Vec3 {
        let mut ok = false;
        let bone = shared
            .natives
            .bone_coords(self.player, joaat(b"SKEL_R_Hand"), &mut ok);
        if ok && finite_vec(bone) {
            return bone;
        }
        let mut fallback = shared.natives.coords(self.player);
        fallback.z += 1.2;
        fallback
    }

    unsafe fn fire_shot(&mut self, shared: &Shared, shot: Shot) {
        if !shared.natives.weapon_ready(self.player) {
            shared.natives.refill_current_weapon(self.player);
        }
        if !self.account_ammo(shared, true) {
            self.cleanup(shared, "Ammo could not be read; shot cancelled");
            return;
        }
        let Some(before) = self.ammo(shared) else {
            self.cleanup(shared, "Ammo could not be read; shot cancelled");
            return;
        };
        self.ammo_before_shot = before;
        self.ammo_debt_active = before > 0;
        self.ammo_debt_frames = 8;
        let remaining = (self.saved_health - self.damage_dealt).max(1);
        if shot.type_ == 1 {
            let low_health = remaining.clamp(1, 60);
            shared
                .natives
                .set_max_health(self.target, self.saved_max_health);
            shared.natives.set_health(self.target, low_health);
            self.last_target_health = low_health;
            shared.natives.clear_last_damage(self.target);
            self.lethal_pending = true;
            self.lethal_stage = 0;
            self.lethal_timer = 0.0;
        } else if self.shots_fired == 0 {
            shared.natives.play_pain(self.target);
        }
        let mut bone_ok = false;
        let mut target_position =
            shared
                .natives
                .bone_coords(self.target, shot.bone_hash, &mut bone_ok);
        if !bone_ok || !finite_vec(target_position) {
            target_position = shared.natives.coords(self.target);
            target_position.z += if shot.type_ == 1 { 1.4 } else { 0.7 };
        }
        let muzzle = self.muzzle_position(shared);
        let dx = target_position.x - muzzle.x;
        let dy = target_position.y - muzzle.y;
        let dz = target_position.z - muzzle.z;
        let length = max_f32(0.001, (dx * dx + dy * dy + dz * dz).sqrt());
        let aim = Vec3 {
            x: target_position.x + dx / length * 0.5,
            y: target_position.y + dy / length * 0.5,
            z: target_position.z + dz / length * 0.5,
        };
        shared.natives.shoot_trigger(self.player, aim);
        self.shots_fired += 1;
        self.status = if shot.type_ == 1 {
            "Lethal shot fired.".to_owned()
        } else {
            "Shot fired.".to_owned()
        };
    }

    unsafe fn account_ammo(&mut self, shared: &Shared, force: bool) -> bool {
        if !self.ammo_debt_active {
            return true;
        }
        if !self.player.valid() || !shared.natives.exists(self.player) {
            self.ammo_debt_active = false;
            return true;
        }
        if !force && self.ammo_debt_frames > 0 {
            self.ammo_debt_frames -= 1;
            return true;
        }
        let Some(current) = self.ammo(shared) else {
            if force {
                shared.log(
                    LogLevel::Warn,
                    "Gun Fu could not read ammo for delayed accounting",
                );
            }
            return false;
        };
        if self.ammo_before_shot > 0 && current >= self.ammo_before_shot {
            shared
                .natives
                .set_ammo(self.player, self.ammo_type, self.ammo_before_shot - 1);
        }
        self.ammo_debt_active = false;
        true
    }

    unsafe fn observe_target_damage(&mut self, shared: &Shared) {
        if !shared.natives.exists(self.target) {
            return;
        }
        let current = shared.natives.health(self.target);
        if current >= 0 && self.last_target_health > current {
            self.damage_dealt += self.last_target_health - current;
        }
        self.last_target_health = current;
    }

    unsafe fn update_lethal_fallback(&mut self, shared: &Shared, delta: f32) {
        if !self.lethal_pending {
            return;
        }
        if shared.natives.dead(self.target) {
            self.lethal_pending = false;
            return;
        }
        self.lethal_timer += delta;
        let mut bone_ok = false;
        let mut target_position =
            shared
                .natives
                .bone_coords(self.target, joaat(b"SKEL_Head"), &mut bone_ok);
        if !bone_ok {
            target_position = shared.natives.coords(self.target);
            target_position.z += 1.4;
        }
        if self.lethal_stage == 0 && self.lethal_timer >= 0.45 {
            let muzzle = self.muzzle_position(shared);
            shared.natives.shoot_bullet(
                muzzle,
                target_position,
                5000,
                self.weapon,
                self.player,
                true,
            );
            self.lethal_stage = 1;
            self.lethal_timer = 0.0;
        } else if self.lethal_stage == 1 && self.lethal_timer >= 0.35 {
            shared
                .natives
                .damage(self.target, 5000, self.player, self.weapon);
            self.lethal_stage = 2;
            self.lethal_timer = 0.0;
        } else if self.lethal_stage == 2 && self.lethal_timer >= 0.20 {
            shared.natives.set_health(self.target, 0);
            self.last_target_health = 0;
            self.lethal_pending = false;
        }
    }

    fn finish_cleanup(&mut self, reason: &str) {
        self.sequence_active = false;
        self.paused = false;
        self.mode = Mode::Idle;
        self.active_clip = -1;
        self.waiting = false;
        self.blend_active = false;
        self.fire_requested = false;
        self.lethal_pending = false;
        self.ammo_debt_active = false;
        self.sequence_time = 0.0;
        self.motion_diagnostic_pending = false;
        self.motion_diagnostic_frame = 0;
        self.have_last_samples = false;
        self.next_frozen_pose = None;
        self.transition_active = false;
        self.player_motion = ActorMotion::default();
        self.target_motion = ActorMotion::default();
        self.player = Handle::default();
        self.target = Handle::default();
        self.status = reason.to_owned();
    }

    unsafe fn cleanup(&mut self, shared: &Shared, reason: &str) {
        self.restore_time_scale(shared);
        if self.sequence_active {
            let generation = shared.generation.load(Ordering::Acquire);
            shared.emit_clear(generation);
            let _ = self.account_ammo(shared, true);
            let player_exists = shared.natives.exists(self.player);
            let target_exists = shared.natives.exists(self.target);
            if player_exists && target_exists {
                shared.natives.no_collision(self.player, self.target, false);
                shared.natives.no_collision(self.target, self.player, false);
            }
            if player_exists {
                shared.natives.freeze(self.player, false);
                shared.natives.invincible(self.player, false);
                shared
                    .natives
                    .set_can_be_damaged(self.player, self.saved_player_can_damage);
            }
            if target_exists {
                shared.natives.freeze(self.target, false);
                shared.natives.can_ragdoll(self.target, true);
                shared.natives.block_events(self.target, false);
                shared.natives.keep_task(self.target, false);
                shared
                    .natives
                    .set_can_be_damaged(self.target, self.saved_target_can_damage);
                shared
                    .natives
                    .set_max_health(self.target, self.saved_max_health);
                if !shared.natives.dead(self.target) {
                    let restored = 1
                        .max(self.saved_health - self.damage_dealt)
                        .max((self.saved_max_health + 2) / 3);
                    shared.natives.set_health(self.target, restored);
                    shared.natives.clear_tasks(self.target);
                }
            }
            shared.log(LogLevel::Info, &format!("Gun Fu cleanup: {reason}"));
        }
        self.finish_cleanup(reason);
    }

    fn cleanup_off_script_thread(&mut self, shared: &Shared, reason: &str) {
        // PengVIn does not specify shutdown's thread. Unlike tick, this path
        // must not call Natives unless on_script_thread explicitly confirms the
        // script context. Keep all thread-safe event/state cleanup, and make
        // the unavoidable omitted native restoration visible in the log.
        if self.sequence_active {
            shared.log(
                LogLevel::Warn,
                "Gun Fu shutdown is off the script thread; native time-scale and actor restoration skipped",
            );
            let generation = shared.generation.load(Ordering::Acquire);
            shared.emit_clear(generation);
            shared.log(LogLevel::Info, &format!("Gun Fu cleanup: {reason}"));
        }
        self.finish_cleanup(reason);
    }

    fn shutdown(&mut self, shared: &Shared) {
        if self.sequence_active {
            if shared.on_script_thread() {
                // SAFETY: explicitly verified immediately before this cleanup.
                unsafe { self.cleanup(shared, "mod unloaded") };
            } else {
                self.cleanup_off_script_thread(shared, "mod unloaded");
            }
        }
        let generation = shared.generation.load(Ordering::Acquire);
        shared.emit_clear(generation);
        let _ = shared.emit_vise_event("gunfu.dummy.delete", "D1");
        let subscription = shared.ready_subscription.load(Ordering::Acquire);
        if subscription != 0 && (shared.host.raw().events.unsubscribe as usize) != 0 {
            let _ = shared.host.events().unsubscribe(subscription);
        }
        shared.ready_subscription.store(0, Ordering::Release);
    }

    unsafe fn request_test_dummy(
        &mut self,
        shared: &Shared,
        player_ready: bool,
        facing_away: bool,
    ) -> PortResult<()> {
        if !shared.config_bool(&shared.config_enabled, true) {
            return Ok(());
        }
        if self.sequence_active {
            self.status =
                "Finish or release the current target before spawning a test dummy.".to_owned();
            return Ok(());
        }
        if !player_ready {
            self.status = "The player is not ready for a test scenario.".to_owned();
            return Ok(());
        }
        let player = shared.natives.player_ped();
        if !self.valid_player(shared, player) {
            self.status = "Get out of the vehicle and stand up first.".to_owned();
            return Ok(());
        }
        const MODELS: [u64; 3] = [
            0xb71c_a950_f8ea_dfe5,
            0x99aa_b817_c549_b47e,
            0xa761_2a34_7c55_134d,
        ];
        let position = shared.natives.coords(player);
        let heading = shared.natives.heading(player);
        let forward = forward(heading);
        let mut spawn = Vec3 {
            x: position.x + forward.x * 1.8,
            y: position.y + forward.y * 1.8,
            z: position.z,
        };
        let mut ground = spawn.z;
        let probe = Vec3 {
            x: spawn.x,
            y: spawn.y,
            z: spawn.z + 2.0,
        };
        if shared.natives.ground_z(probe, &mut ground) {
            spawn.z = ground;
        }
        self.dummy_request_serial = self.dummy_request_serial.wrapping_add(1);
        if self.dummy_request_serial == 0 {
            self.dummy_request_serial = self.dummy_request_serial.wrapping_add(1);
        }
        let dummy_heading = wrap_pi(heading + if facing_away { 0.0 } else { MOTION_PI });
        let model_index = self.dummy_model_index;
        self.dummy_model_index = self.dummy_model_index.wrapping_add(1);
        let packet = DummySpawnPacket {
            id: self.dummy_request_serial,
            model: MODELS[(model_index as usize) % MODELS.len()],
            position: spawn,
            heading: dummy_heading,
        };
        let encoded = encode_dummy_spawn_packet(&packet)?;
        if !shared.emit_vise_event("gunfu.dummy.spawn", &encoded) {
            self.status = "Could not send the test scenario to VISE.".to_owned();
            return Ok(());
        }
        self.status = if facing_away {
            "Test dummy requested, facing away.".to_owned()
        } else {
            "Test dummy requested, facing you.".to_owned()
        };
        Ok(())
    }

    unsafe fn delete_test_dummy(&mut self, shared: &Shared) {
        if self.sequence_active && self.is_test_dummy(shared, self.target) {
            self.status = "Finish or release the current test dummy first.".to_owned();
            return;
        }
        if !shared.emit_vise_event("gunfu.dummy.delete", "D1") {
            self.status = "Could not send test dummy deletion to VISE.".to_owned();
            return;
        }
        self.status = "Test dummy deletion requested.".to_owned();
    }

    fn draw_text(&self, shared: &Shared, text: &str, x: f32, y: f32, scale: f32, color: u32) {
        let api = &shared.host.raw().draw2d;
        if (api.text as usize) != 0 {
            // SAFETY: text is borrowed for the synchronous draw2d call.
            unsafe { (api.text)(api.ctx, Utf8::new(text), x, y, scale, color, 0) };
        }
    }

    fn clip_choice_name(&self, shared: &Shared, choice: u32) -> String {
        if choice == 0 {
            return "Automatic".to_owned();
        }
        let clips = &shared.resources().gfu.clips;
        if choice <= clips.len() as u32 {
            return clips[(choice - 1) as usize].display_name.clone();
        }
        "Automatic".to_owned()
    }

    unsafe fn draw_hud(&self, shared: &Shared) {
        if (shared.host.raw().draw2d.rect as usize) == 0
            || !should_draw_hud(
                shared.config_bool(&shared.config_enabled, true),
                shared.config_bool(&shared.config_overlay, true),
                self.menu_open,
            )
        {
            return;
        }
        let mut width = 1920_u32;
        let mut height = 1080_u32;
        let memory_ext = &shared.host.raw().memory_ext;
        if (memory_ext.output_size as usize) != 0 {
            // SAFETY: both outputs are live writable u32 values for this call.
            unsafe { (memory_ext.output_size)(memory_ext.ctx, &raw mut width, &raw mut height) };
        }
        if width == 0 || height == 0 {
            return;
        }
        let layout = make_hud_layout(height);
        let ui = layout.ui;
        let x = layout.x;
        let y = layout.y;
        let text_scale = layout.text_scale;
        let background = 0x1018_20e6;
        let foreground = 0xf4f7_fbff;
        let accent = 0x55d6_beff;
        let warning = 0xffcc_66ff;
        let draw = shared.host.draw2d();
        if self.menu_open {
            draw.rect(
                x - 10.0 * ui,
                y - 10.0 * ui,
                570.0 * ui,
                layout.panel_height(11),
                background,
            );
            self.draw_text(
                shared,
                "GUN FU 1.0.4 - native PengVIn port",
                x,
                layout.row(0),
                text_scale,
                accent,
            );
            let items = [
                format!(
                    "Enabled: {}",
                    if shared.config_bool(&shared.config_enabled, true) {
                        "yes"
                    } else {
                        "no"
                    }
                ),
                format!(
                    "Controller (all 4 slots): {}",
                    if shared.config_bool(&shared.config_controller, true) {
                        "yes"
                    } else {
                        "no"
                    }
                ),
                format!(
                    "Slow-motion shot window: {}",
                    if shared.config_bool(&shared.config_slow_motion, true) {
                        "yes"
                    } else {
                        "no"
                    }
                ),
                format!(
                    "HUD overlay: {}",
                    if shared.config_bool(&shared.config_overlay, true) {
                        "yes"
                    } else {
                        "no"
                    }
                ),
                format!(
                    "Preferred clip: {}",
                    self.clip_choice_name(shared, shared.config_choice(&shared.config_clip))
                ),
                "Spawn test dummy: facing you".to_owned(),
                "Spawn test dummy: facing away".to_owned(),
                "Delete test dummy".to_owned(),
                "Close".to_owned(),
            ];
            for (index, item) in items.iter().enumerate() {
                let row_y = layout.row((index + 1) as u32);
                self.draw_text(
                    shared,
                    if index == self.menu_index as usize {
                        "> "
                    } else {
                        "  "
                    },
                    x,
                    row_y,
                    text_scale,
                    accent,
                );
                self.draw_text(shared, item, x + 24.0 * ui, row_y, text_scale, foreground);
            }
            self.draw_text(
                shared,
                "Arrows/D-pad: change   Enter/A: select   Esc/B: close",
                x,
                layout.row(11),
                text_scale * 0.85,
                foreground,
            );
            return;
        }

        let last_row = if self.sequence_active && self.paused {
            4
        } else {
            3
        };
        draw.rect(
            x - 10.0 * ui,
            y - 10.0 * ui,
            760.0 * ui,
            layout.panel_height(last_row),
            background,
        );
        self.draw_text(shared, "GUN FU", x, layout.row(0), text_scale, accent);
        self.draw_text(
            shared,
            &self.status,
            x,
            layout.row(1),
            text_scale * 0.9,
            foreground,
        );
        if self.sequence_active {
            let mut details = mode_name(self.mode).to_owned();
            if self.mode == Mode::Execution && self.active_clip >= 0 {
                let clip = &shared.resources().gfu.clips[self.active_clip as usize];
                details.push_str(" - ");
                details.push_str(&clip.display_name);
                if self.waiting {
                    let seconds =
                        max_f32(0.0, SHOT_WAIT_SECONDS + SHOT_BLEND_SECONDS - self.wait_time)
                            as i32;
                    details.push_str(&format!(" - FIRE: click/RT ({seconds}s)"));
                }
            } else if matches!(self.mode, Mode::Hold | Mode::Down) {
                details.push_str(if self.ground {
                    " - A/G: ground finish; T/D-down: stand"
                } else {
                    " - A/G: finish; T/D-down: ground; B: release"
                });
            } else if self.mode == Mode::Throw {
                details.push_str(" - B/Space: release");
            }
            self.draw_text(
                shared,
                &details,
                x,
                layout.row(2),
                text_scale * 0.88,
                if self.waiting { warning } else { foreground },
            );
            let rounds = self.ammo(shared);
            let ammo_text = match rounds {
                None => "Ammo: unavailable".to_owned(),
                Some(rounds) if rounds < 0 => "Ammo: unlimited".to_owned(),
                Some(rounds) => format!("Ammo: {rounds}"),
            };
            self.draw_text(
                shared,
                &ammo_text,
                x,
                layout.row(3),
                text_scale * 0.85,
                foreground,
            );
            if self.paused {
                self.draw_text(shared, "PAUSED", x, layout.row(4), text_scale, warning);
            }
        } else {
            self.draw_text(
                shared,
                "G / LB+R3: execute    T / LB+L3: throw",
                x,
                layout.row(2),
                text_scale * 0.85,
                foreground,
            );
            self.draw_text(
                shared,
                "F7 / LB+View: menu and test scenario",
                x,
                layout.row(3),
                text_scale * 0.85,
                foreground,
            );
        }
    }
}

struct InstanceSlotGuard(bool);

impl InstanceSlotGuard {
    fn acquire() -> Result<Self, String> {
        INSTANCE_ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self(true))
            .map_err(|_| "Gun Fu initialization failed: mod is already loaded".to_owned())
    }

    fn disarm(mut self) {
        self.0 = false;
    }
}

impl Drop for InstanceSlotGuard {
    fn drop(&mut self) {
        if self.0 {
            INSTANCE_ACTIVE.store(false, Ordering::Release);
        }
    }
}

pub(crate) struct GunFuMod {
    shared: Arc<Shared>,
    runtime: Mutex<Runtime>,
    shutdown_started: AtomicBool,
    owns_instance_slot: bool,
}

impl GunFuMod {
    fn register_config(&self) {
        let config = self.shared.host.config();
        let raw = config.raw();
        if (raw.register_bool as usize) != 0 {
            let id = config
                .register_bool(
                    "enabled",
                    "Gun Fu enabled",
                    "Enable executions, throwing, input handling and the Gun Fu menu.",
                    true,
                    None,
                    0,
                )
                .unwrap_or(0);
            self.shared.config_enabled.store(id, Ordering::Release);
            let id = config
                .register_bool(
                    "controller",
                    "Steam Controller / gamepad",
                    "Poll all four slots using Xbox-layout buttons and triggers.",
                    true,
                    None,
                    0,
                )
                .unwrap_or(0);
            self.shared.config_controller.store(id, Ordering::Release);
            let id = config
                .register_bool(
                    "slow_motion",
                    "Slow-motion shot window",
                    "Slow time while waiting for a manual execution shot.",
                    true,
                    None,
                    0,
                )
                .unwrap_or(0);
            self.shared.config_slow_motion.store(id, Ordering::Release);
            let id = config
                .register_bool(
                    "overlay",
                    "HUD overlay",
                    "Show the status HUD. The Gun Fu menu remains available when hidden.",
                    true,
                    None,
                    0,
                )
                .unwrap_or(0);
            self.shared.config_overlay.store(id, Ordering::Release);
        }
        if (raw.register_int as usize) != 0 {
            let id = config
                .register_int(
                    "menu_key",
                    "Menu virtual-key code",
                    "Windows virtual-key code; 0x76 is F7.",
                    0x76,
                    0,
                    255,
                    1,
                    None,
                    0,
                )
                .unwrap_or(0);
            self.shared.config_menu_key.store(id, Ordering::Release);
        }
        if (raw.register_choice as usize) != 0 {
            let options = [
                "Automatic",
                "Head Off",
                "Over The Hip",
                "Leg And Head",
                "Behind You",
                "On Your Knees",
            ];
            let id = config
                .register_choice(
                    "clip",
                    "Preferred execution",
                    "Prefer a clip when its orientation and ammo requirements fit.",
                    &options,
                    0,
                    None,
                    0,
                )
                .unwrap_or(0);
            self.shared.config_clip.store(id, Ordering::Release);
        }
        if (raw.register_button as usize) != 0 {
            let user = self as *const Self as usize;
            let id = config
                .register_button(
                    "spawn_dummy",
                    "Spawn test scenario",
                    "Spawn a tagged, stationary practice ped in front of the player.",
                    config_button_callback,
                    user,
                )
                .unwrap_or(0);
            self.shared.config_spawn_dummy.store(id, Ordering::Release);
            let id = config
                .register_button(
                    "spawn_dummy_back",
                    "Spawn test dummy facing away",
                    "Spawn a tagged practice ped facing away for the ground execution.",
                    config_button_callback,
                    user,
                )
                .unwrap_or(0);
            self.shared
                .config_spawn_dummy_back
                .store(id, Ordering::Release);
            let id = config
                .register_button(
                    "delete_dummy",
                    "Delete test dummy",
                    "Delete the practice ped and cancel any pending test spawn.",
                    config_button_callback,
                    user,
                )
                .unwrap_or(0);
            self.shared.config_delete_dummy.store(id, Ordering::Release);
        }
    }

    fn register_inner(&self, host: Host) -> Result<(), String> {
        self.register_config();
        let resources = load_resources(&self.shared.mod_dir)
            .map_err(|error| format!("Gun Fu initialization failed: {error}"))?;
        if self.shared.resources.set(resources).is_err() {
            return Err("Gun Fu initialization failed: resources already registered".to_owned());
        }
        lock_unpoison(&self.runtime).resources_ready = true;

        let user = self as *const Self as usize;
        let subscription = host
            .events()
            .subscribe("vise:ready", vise_ready_callback, user)
            .unwrap_or(0);
        self.shared
            .ready_subscription
            .store(subscription, Ordering::Release);
        self.shared.emit_registration();
        lock_unpoison(&self.runtime).status =
            "Ready. Equip a pistol; F7 or LB+View opens the menu.".to_owned();
        self.shared.log(
            LogLevel::Info,
            "Gun Fu 1.0.4 native port initialized; original ASI was not executed",
        );
        Ok(())
    }

    fn abort_with_error(&self, message: &str) {
        let shared = Arc::clone(&self.shared);
        // Keep the C++ cleanup reason and status/log ordering. Cleanup and the
        // final diagnostic are separately contained so a secondary panic still
        // cannot escape the FFI callback or suppress the Port error report.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let mut runtime = lock_unpoison(&self.runtime);
            if runtime.sequence_active {
                // SAFETY: abort_with_error is only called from the tick boundary.
                unsafe { runtime.cleanup(&shared, "port error: sequence stopped") };
            }
        }));
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let mut runtime = lock_unpoison(&self.runtime);
            runtime.status = format!("Port error: {message}");
            shared.log(LogLevel::Error, &runtime.status);
        }));
    }

    fn shutdown_impl(&self) {
        if self.shutdown_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let shared = Arc::clone(&self.shared);
        // The C++ shutdown callback swallows every exception. Keep that
        // boundary, including its early-exit behavior if cleanup itself fails.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            lock_unpoison(&self.runtime).shutdown(&shared);
        }));
    }
}

impl NativeMod for GunFuMod {
    const HAS_OVERLAY: bool = false;
    const HAS_MOUSE_LISTENER: bool = true;

    fn init(host: Host) -> Result<Self, String> {
        let slot = InstanceSlotGuard::acquire()?;
        if host.title_timestamp() != EXPECTED_TITLE_TIMESTAMP {
            return Err("Gun Fu: unsupported game build; expected timestamp 1794606036".to_owned());
        }
        let raw = host.raw();
        if (raw.log as usize) == 0
            || (raw.natives.invoke as usize) == 0
            || (raw.memory.read as usize) == 0
            || (raw.input.pad_state as usize) == 0
            || (raw.events.subscribe as usize) == 0
            || (raw.events.emit as usize) == 0
            || (raw.draw2d.rect as usize) == 0
        {
            return Err(
                "Gun Fu initialization failed: required PengVIn services are unavailable"
                    .to_owned(),
            );
        }
        let result = Self {
            shared: Arc::new(Shared::new(host)),
            runtime: Mutex::new(Runtime::new()),
            shutdown_started: AtomicBool::new(false),
            owns_instance_slot: true,
        };
        slot.disarm();
        Ok(result)
    }

    fn register(&self, host: Host) -> Result<(), String> {
        match catch_unwind(AssertUnwindSafe(|| self.register_inner(host))) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(message)) => {
                // run_entry logs only after register returns; cleanup here
                // preserves the C++ initialize-failure ordering.
                self.shutdown_impl();
                Err(message)
            }
            Err(payload) => {
                let message = format!("Gun Fu initialization failed: {}", panic_text(payload));
                self.shutdown_impl();
                Err(message)
            }
        }
    }

    fn tick(&self, frame: u32, dt: f64, player_ready: bool) {
        let shared = Arc::clone(&self.shared);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut runtime = lock_unpoison(&self.runtime);
            // SAFETY: PengVIn guarantees tick runs on the title script thread.
            unsafe { runtime.tick(&shared, frame, dt, player_ready) }
        }));
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => self.abort_with_error(&error.to_string()),
            Err(payload) => self.abort_with_error(&panic_text(payload)),
        }
    }

    fn on_mouse(&self, buttons: u8, _dx: i32, _dy: i32, _wheel: i32) -> bool {
        self.shared.mouse(buttons);
        false
    }

    fn shutdown(&self) {
        // Deliberately perform cleanup in the host's shutdown context, as the
        // C++ callback did. Runtime::shutdown verifies script-thread context
        // before any native call and uses its explicit safe fallback otherwise.
        self.shutdown_impl();
    }
}

impl Drop for GunFuMod {
    fn drop(&mut self) {
        // Also covers registration failure/panic, where declare_mod! destroys
        // the instance without issuing a separate shutdown callback.
        self.shutdown_impl();
        if self.owns_instance_slot {
            INSTANCE_ACTIVE.store(false, Ordering::Release);
            self.owns_instance_slot = false;
        }
    }
}

unsafe extern "C" fn config_button_callback(user: usize, id: ConfigId) {
    if user == 0 {
        return;
    }
    // SAFETY: register passes this stable NativeMod address and the host does
    // not invoke config callbacks after mod destruction.
    let this = unsafe { &*(user as *const GunFuMod) };
    let outcome = catch_unwind(AssertUnwindSafe(|| this.shared.on_config_button(id)));
    if let Err(payload) = outcome {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            this.shared.log(
                LogLevel::Error,
                &format!("panic in Gun Fu config button: {}", panic_text(payload)),
            );
        }));
    }
}

unsafe extern "C" fn vise_ready_callback(user: usize, _name: Utf8, _payload: Utf8) {
    if user == 0 {
        return;
    }
    // SAFETY: the subscription is removed before the stable mod address is
    // destroyed, and the host pins it until shutdown completes.
    let this = unsafe { &*(user as *const GunFuMod) };
    // Match the C++ ready callback's catch-all: registration/clear/generation
    // work is attempted in order and any panic is contained at this boundary.
    let _ = catch_unwind(AssertUnwindSafe(|| this.shared.on_vise_ready()));
}
