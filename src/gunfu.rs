#![allow(unsafe_op_in_unsafe_fn)]

//! Behavior-preserving Rust port of the Gun Fu C++ runtime and PengVIn entry.
//!
//! All methods marked `unsafe` that reach `Natives` are confined to PengVIn's
//! script-thread tick. Shutdown checks the thread before using the same path;
//! its documented off-thread fallback never invokes a script native. The
//! original Windows ASI is never loaded or executed.

use crate::codec::{
    CodecError, DummyDeletePacket, DummySpawnPacket, PosePacket, PoseRow, encode_clear_packet,
    encode_dummy_delete_packet, encode_dummy_spawn_packet, encode_pose_packet,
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
use crate::validation::{
    CancellationSource, ChordRouter, ChordSample, DummyIdentity, LethalAction, MENU_CLOSE_INDEX,
    MENU_ITEM_COUNT, MENU_VALIDATION_INDEX, ShotContext, ShotGate, ShotGuard, ShotObservation,
    StartOutcome, TimeScaleSnapshot, VALIDATION_KEY, VALIDATION_PAD_MASK, ValidationDriver,
    ValidationInput, ValidationLogLevel, ValidationRunner, ValidationSnapshot, ValidationStart,
    ValidationState, actor_loss_detected, catch_runner_unwind, evaluate_shot_gate,
    lethal_stage_action, outer_cancellation_source, wrap_menu_index,
};
use pengvin_mod::actions::{KeyChord, PadChord};
use pengvin_mod::config::ConfigId;
use pengvin_mod::events::{EVENT_DEFERRED, EVENT_EXCLUDE_SELF};
use pengvin_mod::input::{
    BLOCK_ALL_PAD, BLOCK_KEYBOARD, BLOCK_MOUSE, BLOCK_PAD_NAV, MOD_ALT, MOD_CTRL, MOD_SHIFT,
    MOUSE_LEFT, PAD_A, PAD_B, PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT, PAD_DPAD_UP,
    PAD_LEFT_SHOULDER, PAD_LEFT_THUMB, PAD_MENU, PAD_RIGHT_THUMB, PAD_VIEW, VK_BACK, VK_CONTROL,
    VK_DOWN, VK_ESCAPE, VK_G, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_MENU, VK_RCONTROL,
    VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_SHIFT, VK_SPACE, VK_T, VK_UP,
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

fn test_dummy_serial_name() -> u32 {
    joaat(b"gunfu_test_dummy_serial")
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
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

pub(crate) fn ground_for_transition(current: Mode, next: Mode, ground: bool) -> bool {
    match next {
        Mode::Down | Mode::Up | Mode::ExecuteG => true,
        Mode::ExecuteS => false,
        Mode::Hold => match current {
            Mode::Down => true,
            Mode::Up | Mode::Throw => false,
            _ => ground,
        },
        _ => ground,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HoldInputAction {
    None,
    StandingFinish,
    GroundFinish,
    Down,
    Up,
}

pub(crate) const fn hold_input_action(ground: bool, finish: bool, toggle: bool) -> HoldInputAction {
    if finish {
        if ground {
            HoldInputAction::GroundFinish
        } else {
            HoldInputAction::StandingFinish
        }
    } else if toggle {
        if ground {
            HoldInputAction::Up
        } else {
            HoldInputAction::Down
        }
    } else {
        HoldInputAction::None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SequenceTickGate {
    TogglePauseAndReturn,
    PausedReturn,
    RunInputAndUpdate,
}

pub(crate) const fn menu_tick_consumed(menu_open: bool, menu_was_open: bool) -> bool {
    menu_open || menu_was_open
}

pub(crate) const fn sequence_tick_gate(paused: bool, pause_edge: bool) -> SequenceTickGate {
    if pause_edge {
        SequenceTickGate::TogglePauseAndReturn
    } else if paused {
        SequenceTickGate::PausedReturn
    } else {
        SequenceTickGate::RunInputAndUpdate
    }
}

const fn cleanup_context_retained(validation_active: bool, cleanup_failed: bool) -> bool {
    validation_active && cleanup_failed
}

const fn validation_time_scale_retry_blocked(
    validation_active: bool,
    result: Option<TimeScaleResult>,
) -> bool {
    validation_active
        && matches!(
            result,
            Some(TimeScaleResult::Invalid | TimeScaleResult::WriteFailed)
        )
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
    consume_validation_keyboard: bool,
    consume_validation_pad: bool,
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

impl From<ValidationInput> for InputState {
    fn from(input: ValidationInput) -> Self {
        Self {
            pause: input.pause,
            execute: input.execute,
            throw_pressed: input.throw_pressed,
            fire: input.fire,
            release: input.release,
            accept: input.accept,
            down: input.down,
            ..Self::default()
        }
    }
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
    shot_context: Option<ShotContext>,
    ammo_debt_active: bool,
    ammo_debt_frames: i32,
    ammo_before_shot: i32,
    last_time_scale_result: Option<TimeScaleResult>,
    cleanup_error: Option<String>,
    cleanup_retry_blocked: Option<String>,
    validation: ValidationRunner,
    validation_chords: ChordRouter,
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
    validation_requested: AtomicBool,
    validation_action_id: AtomicU32,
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
            validation_requested: AtomicBool::new(false),
            validation_action_id: AtomicU32::new(0),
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

    fn validation_bindings(&self) -> (KeyChord, PadChord) {
        let id = self.validation_action_id.load(Ordering::Acquire);
        if id == 0 || (self.host.raw().actions_ext.get_binding as usize) == 0 {
            return (KeyChord::UNBOUND, PadChord::UNBOUND);
        }
        self.host
            .actions_ext()
            .get_binding(id)
            .unwrap_or((KeyChord::UNBOUND, PadChord::UNBOUND))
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
            VK_G,
            VK_T,
            VK_SPACE,
            VK_ESCAPE,
            VK_RETURN,
            VK_BACK,
            VK_LEFT,
            VK_UP,
            VK_RIGHT,
            VK_DOWN,
            VK_SHIFT,
            VK_LSHIFT,
            VK_RSHIFT,
            VK_CONTROL,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_MENU,
            VK_LMENU,
            VK_RMENU,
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
        let mut modifiers = 0_u8;
        if down[VK_SHIFT as usize] || down[VK_LSHIFT as usize] || down[VK_RSHIFT as usize] {
            modifiers |= MOD_SHIFT;
        }
        if down[VK_CONTROL as usize] || down[VK_LCONTROL as usize] || down[VK_RCONTROL as usize] {
            modifiers |= MOD_CTRL;
        }
        if down[VK_MENU as usize] || down[VK_LMENU as usize] || down[VK_RMENU as usize] {
            modifiers |= MOD_ALT;
        }
        let (validation_key, validation_pad) = shared.validation_bindings();
        let routing = self.validation_chords.update(
            ChordSample {
                t_down: down[VK_T as usize],
                modifiers,
                buttons,
            },
            validation_key,
            validation_pad,
        );
        let pad_edge = |bit: u32| (buttons & bit) != 0 && (self.previous_buttons & bit) == 0;
        let chord = |bits: u32| (buttons & bits) == bits && (self.previous_buttons & bits) != bits;
        let keyboard = !routing.suppress_keyboard;
        let pad = !routing.suppress_pad;
        let lb = PAD_LEFT_SHOULDER;
        result.menu = (keyboard && edge[menu_index]) || (pad && chord(lb | PAD_VIEW));
        result.pause = (keyboard && edge[VK_ESCAPE as usize]) || (pad && pad_edge(PAD_MENU));
        result.execute = (keyboard && edge[VK_G as usize]) || (pad && chord(lb | PAD_RIGHT_THUMB));
        result.throw_pressed = routing.throw_pressed || (pad && chord(lb | PAD_LEFT_THUMB));
        result.release = (keyboard && edge[VK_SPACE as usize]) || (pad && pad_edge(PAD_B));
        result.accept = (keyboard && edge[VK_RETURN as usize]) || (pad && pad_edge(PAD_A));
        result.back = (keyboard && edge[VK_BACK as usize]) || (pad && pad_edge(PAD_B));
        result.up = (keyboard && edge[VK_UP as usize]) || (pad && pad_edge(PAD_DPAD_UP));
        result.down = (keyboard && edge[VK_DOWN as usize]) || (pad && pad_edge(PAD_DPAD_DOWN));
        result.left = (keyboard && edge[VK_LEFT as usize]) || (pad && pad_edge(PAD_DPAD_LEFT));
        result.right = (keyboard && edge[VK_RIGHT as usize]) || (pad && pad_edge(PAD_DPAD_RIGHT));
        result.consume_validation_keyboard = routing.suppress_keyboard;
        result.consume_validation_pad = routing.suppress_pad;

        let mouse = shared.mouse_buttons.load(Ordering::Acquire);
        let mouse_edge = shared.mouse_fire_edge.swap(false, Ordering::AcqRel)
            || ((mouse & MOUSE_LEFT as u8) != 0 && (self.previous_mouse & MOUSE_LEFT as u8) == 0);
        result.fire =
            mouse_edge || (pad && right_trigger >= 0.5 && self.previous_right_trigger < 0.5);
        self.previous_mouse = mouse;
        self.previous_buttons = buttons;
        self.previous_right_trigger = right_trigger;
        if self.validation.active() {
            // Real menu/pause remain cancellation routes.  Every other polled
            // input is ignored while the controller supplies synthetic input.
            result = InputState {
                menu: result.menu,
                pause: result.pause,
                consume_validation_keyboard: result.consume_validation_keyboard,
                consume_validation_pad: result.consume_validation_pad,
                ..InputState::default()
            };
        }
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
        self.menu_index = self.menu_index.clamp(0, MENU_ITEM_COUNT - 1);
        if input.up {
            self.menu_index = wrap_menu_index(self.menu_index, -1);
        }
        if input.down {
            self.menu_index = wrap_menu_index(self.menu_index, 1);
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
                if direction < 0 {
                    self.cancel_active(shared, CancellationSource::Disable, "disabled");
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
            MENU_VALIDATION_INDEX => {
                shared.validation_requested.store(true, Ordering::Release);
                self.menu_open = false;
            }
            MENU_CLOSE_INDEX => self.menu_open = false,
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
        let result = if begun {
            TimeScaleResult::Unchanged
        } else {
            TimeScaleResult::Invalid
        };
        self.last_time_scale_result = Some(result);
        let baseline = self.time_scale_owner.baseline();
        let diagnostic = self.time_scale_diagnostic(
            shared,
            "begin",
            baseline,
            result,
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
            self.last_time_scale_result = Some(TimeScaleResult::Inactive);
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
        self.last_time_scale_result = Some(result);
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
        self.last_time_scale_result = Some(result);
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

    unsafe fn test_dummy_serial(&self, shared: &Shared, ped: Handle) -> Option<u32> {
        let mut value = 0_i32;
        if !shared
            .natives
            .decor_int(ped, test_dummy_serial_name(), &mut value)
        {
            return None;
        }
        let serial = value as u32;
        (serial != 0 && serial <= i32::MAX as u32).then_some(serial)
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

    fn refuse_start(&mut self, status: &str) -> Result<StartOutcome, String> {
        self.status = status.to_owned();
        Ok(StartOutcome::Refused)
    }

    unsafe fn transform_matches(
        &self,
        shared: &Shared,
        actor: Handle,
        position: Vec3,
        heading: f32,
    ) -> bool {
        let (Some(actual_position), Some(actual_heading)) = (
            shared.natives.coords_checked(actor),
            shared.natives.heading_checked(actor),
        ) else {
            return false;
        };
        finite_vec(actual_position)
            && actual_heading.is_finite()
            && distance_xy(actual_position, position) <= 0.01
            && (actual_position.z - position.z).abs() <= 0.01
            && wrap_pi(actual_heading - heading).abs() <= 0.001
    }

    unsafe fn validate_start_context(
        &self,
        shared: &Shared,
        expected: &ValidationStart,
    ) -> Result<(), String> {
        let saved = &expected.saved;
        let player = shared.natives.player_ped();
        if player != saved.player || !self.valid_player(shared, player) {
            return Err(format!(
                "player changed or became invalid before mutation: expected={}:{:x} actual={}:{:x}",
                saved.player.lo, saved.player.hi, player.lo, player.hi
            ));
        }
        let weapon = shared.natives.current_weapon(player);
        let ammo_type = shared.natives.ammo_type(player, weapon);
        if weapon != saved.weapon || ammo_type != saved.ammo_type {
            return Err(format!(
                "loadout changed before mutation: expected weapon={} type={} actual weapon={weapon} type={ammo_type}",
                saved.weapon, saved.ammo_type
            ));
        }
        let ammo = shared.natives.ammo(player, ammo_type);
        if ammo != Some(expected.ammo) {
            return Err(format!(
                "ammo changed before mutation: expected={} actual={ammo:?}",
                expected.ammo
            ));
        }
        if shared.natives.exists_checked(expected.target) != Some(true)
            || shared.natives.dead_checked(expected.target) != Some(false)
            || !self.valid_target(shared, expected.target, player)
            || !self.is_test_dummy(shared, expected.target)
            || self.test_dummy_serial(shared, expected.target) != Some(expected.serial)
        {
            return Err(format!(
                "target identity/tag/liveness changed before mutation: expected={}:{:x}/serial={}",
                expected.target.lo, expected.target.hi, expected.serial
            ));
        }
        Ok(())
    }

    unsafe fn try_start(&mut self, shared: &Shared, throw_mode: bool, player_ready: bool) {
        match self.try_start_internal(shared, throw_mode, player_ready, None) {
            Ok(_) => {}
            Err(error) => {
                self.status = error.clone();
                if self.sequence_active {
                    self.cleanup(shared, &error);
                } else {
                    self.finish_cleanup(&error);
                }
                shared.log(LogLevel::Warn, &error);
            }
        }
    }

    unsafe fn try_start_validated(
        &mut self,
        shared: &Shared,
        expected: &ValidationStart,
        throw_mode: bool,
    ) -> Result<StartOutcome, String> {
        self.try_start_internal(shared, throw_mode, true, Some(expected))
    }

    unsafe fn try_start_internal(
        &mut self,
        shared: &Shared,
        throw_mode: bool,
        player_ready: bool,
        expected: Option<&ValidationStart>,
    ) -> Result<StartOutcome, String> {
        if !self.resources_ready || self.sequence_active || !player_ready {
            return self.refuse_start("Gun Fu is not ready to start.");
        }
        if let Some(expected) = expected {
            self.validate_start_context(shared, expected)?;
        }

        self.player = shared.natives.player_ped();
        if !self.valid_player(shared, self.player) {
            return self.refuse_start("Get out of the vehicle and stand up first.");
        }
        self.weapon = shared.natives.current_weapon(self.player);
        let group = shared.natives.weapon_group(self.weapon);
        if self.weapon == 0
            || ((group as u32) != joaat(b"GROUP_PISTOL")
                && (group as u32) != joaat(b"GROUP_REVOLVER"))
        {
            return self.refuse_start("Take a pistol in your hand first.");
        }
        self.ammo_type = shared.natives.ammo_type(self.player, self.weapon);
        let available_ammo = self.ammo(shared);
        if self.ammo_type == 0 || available_ammo.is_none() {
            return self.refuse_start("Ammo could not be read.");
        }
        let available_ammo = available_ammo.unwrap();
        if let Some(expected) = expected
            && (self.player != expected.saved.player
                || self.weapon != expected.saved.weapon
                || self.ammo_type != expected.saved.ammo_type
                || available_ammo != expected.ammo)
        {
            return Err("player/loadout/ammo changed during start resolution".to_owned());
        }
        if available_ammo == 0 {
            return self.refuse_start("No ammo left.");
        }

        let mut target = Handle::default();
        if let Some(expected) = expected {
            // Deliberately no second unconstrained search for validation.
            target = expected.target;
        } else if !self.find_target(shared, self.player, &mut target) {
            let status = self.status.clone();
            return self.refuse_start(&status);
        }
        if let Some(expected) = expected {
            self.validate_start_context(shared, expected)?;
        }
        let orientation_class = self.orientation(shared, self.player, target);
        let clip_index = if throw_mode {
            -1
        } else {
            self.select_clip(shared, orientation_class, available_ammo)
        };
        if !throw_mode && clip_index < 0 {
            return self.refuse_start("None of the executions fits here or your remaining ammo.");
        }
        if let Some(expected) = expected
            && clip_index != expected.expected_clip
        {
            return Err(format!(
                "clip changed before mutation: expected={} actual={clip_index}",
                expected.expected_clip
            ));
        }
        self.target = target;
        self.active_clip = clip_index;
        let resources = shared.resources();
        let placement = if throw_mode {
            resources.gfh.placement
        } else {
            resources.gfu.clips[clip_index as usize].placement
        };
        let (
            Some(player_position),
            Some(player_heading),
            Some(target_position),
            Some(target_heading),
        ) = (
            shared.natives.coords_checked(self.player),
            shared.natives.heading_checked(self.player),
            shared.natives.coords_checked(self.target),
            shared.natives.heading_checked(self.target),
        )
        else {
            return self.refuse_start("Actor transforms could not be read.");
        };
        if !finite_vec(player_position)
            || !finite_vec(target_position)
            || !player_heading.is_finite()
            || !target_heading.is_finite()
        {
            return self.refuse_start("Actor transforms were non-finite.");
        }
        let mut sequence = make_sequence_placement(
            player_position,
            player_heading,
            target_position,
            target_heading,
            placement,
            throw_mode,
            orientation_class,
        );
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

        if let Some(expected) = expected {
            self.validate_start_context(shared, expected)?;
        }
        let player_probe = shared.natives.set_coords_heading(
            self.player,
            sequence.player.desired_position,
            sequence.player.desired_heading,
        );
        let target_probe = shared.natives.set_coords_heading(
            self.target,
            sequence.target.desired_position,
            sequence.target.desired_heading,
        );
        let room = shared.natives.clear_los(self.player, self.target);
        let player_restore =
            shared
                .natives
                .set_coords_heading(self.player, player_position, player_heading);
        let target_restore =
            shared
                .natives
                .set_coords_heading(self.target, target_position, target_heading);
        if !player_probe || !target_probe || !player_restore || !target_restore {
            return self.refuse_start("Placement write/restoration failed.");
        }
        if expected.is_some()
            && (!self.transform_matches(shared, self.player, player_position, player_heading)
                || !self.transform_matches(shared, self.target, target_position, target_heading))
        {
            return Err("placement restoration readback differed".to_owned());
        }
        if !room {
            self.player = Handle::default();
            self.target = Handle::default();
            return self.refuse_start("There's no room, or something is in the way.");
        }

        if let Some(expected) = expected {
            self.validate_start_context(shared, expected)?;
        }
        let (
            Some(target_health),
            Some(target_max_health),
            Some(player_can_damage),
            Some(target_can_damage),
        ) = (
            shared.natives.health(self.target),
            shared.natives.max_health(self.target),
            shared.natives.can_be_damaged(self.player),
            shared.natives.can_be_damaged(self.target),
        )
        else {
            return self.refuse_start("Target health or damage flags could not be read.");
        };
        self.saved_health = target_health.max(1);
        self.saved_max_health = self.saved_health.max(target_max_health);
        self.saved_player_can_damage = player_can_damage;
        self.saved_target_can_damage = target_can_damage;
        self.damage_dealt = 0;
        self.last_target_health = 2000;
        self.ammo_debt_active = false;
        self.lethal_pending = false;
        self.lethal_stage = 0;
        self.lethal_timer = 0.0;
        self.shots_fired = 0;
        self.shot_context = Some(ShotContext {
            player: self.player,
            target: self.target,
            weapon: self.weapon,
            ammo_type: self.ammo_type,
            serial: expected.map(|expected| expected.serial),
        });
        self.mode = if throw_mode {
            Mode::Throw
        } else {
            Mode::Execution
        };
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
        self.player_motion = ActorMotion::default();
        self.target_motion = ActorMotion::default();
        self.player_motion.handle = self.player;
        self.target_motion.handle = self.target;
        self.player_motion.placement = sequence.player;
        self.target_motion.placement = sequence.target;
        self.begin_time_scale(shared);
        let generation = shared.generation.load(Ordering::Acquire);
        shared.emit_clear(generation);
        let _ = shared.generation.fetch_add(1, Ordering::AcqRel);

        macro_rules! start_write {
            ($expression:expr, $name:expr) => {{
                if let Some(expected) = expected {
                    if let Err(error) = self.validate_start_context(shared, expected) {
                        self.cleanup(shared, &error);
                        return Err(error);
                    }
                }
                let ok = $expression;
                if !ok {
                    let error = format!("start native write failed: {}", $name);
                    self.cleanup(shared, &error);
                    return Err(error);
                }
            }};
        }

        start_write!(shared.natives.mission_entity(self.target), "mission_entity");
        start_write!(
            shared.natives.block_events(self.target, true),
            "block_events"
        );
        start_write!(shared.natives.keep_task(self.target, true), "keep_task");
        start_write!(shared.natives.clear_tasks(self.target), "clear_tasks");
        start_write!(
            shared.natives.stand_still(self.target, 60_000),
            "stand_still"
        );
        start_write!(
            shared.natives.can_ragdoll(self.target, false),
            "can_ragdoll"
        );
        start_write!(
            shared.natives.set_max_health(self.target, 2000),
            "set_max_health"
        );
        start_write!(shared.natives.set_health(self.target, 2000), "set_health");
        start_write!(shared.natives.freeze(self.target, true), "freeze target");
        start_write!(shared.natives.freeze(self.player, true), "freeze player");
        start_write!(
            shared.natives.invincible(self.player, true),
            "invincible player"
        );
        if !shared.natives.weapon_ready(self.player) {
            if expected.is_some() {
                let error = "validation requires a ready weapon; refill is forbidden".to_owned();
                self.cleanup(shared, &error);
                return Err(error);
            }
            start_write!(
                shared.natives.refill_current_weapon(self.player),
                "refill weapon"
            );
        }

        let bone_ids = &shared.resources().gfu.bone_ids;
        let player_bones_ready = resolve_bones(shared, &mut self.player_motion, bone_ids, "player");
        let target_bones_ready = resolve_bones(shared, &mut self.target_motion, bone_ids, "target");
        if !player_bones_ready || !target_bones_ready {
            let error = "the game's skeleton could not be read".to_owned();
            self.cleanup(shared, &error);
            return Err(error);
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
        Ok(StartOutcome::Started)
    }

    unsafe fn update_sequence(
        &mut self,
        shared: &Shared,
        input: &InputState,
        delta: f32,
    ) -> PortResult<()> {
        match sequence_tick_gate(self.paused, input.pause) {
            SequenceTickGate::TogglePauseAndReturn => {
                self.paused = !self.paused;
                self.status = if self.paused {
                    "Paused. Esc/Menu resumes.".to_owned()
                } else {
                    "Resumed.".to_owned()
                };
                self.update_time_scale(shared);
                if self.paused {
                    self.refresh_frozen_poses(shared)?;
                }
                // A pause edge consumes the whole tick.  In particular,
                // handle_sequence_input cannot also release/fire/start a finish.
                self.block_menu_input(shared);
                return Ok(());
            }
            SequenceTickGate::PausedReturn => {
                self.update_time_scale(shared);
                self.refresh_frozen_poses(shared)?;
                self.block_menu_input(shared);
                return Ok(());
            }
            SequenceTickGate::RunInputAndUpdate => {}
        }
        self.handle_sequence_input(shared, input);
        if !self.sequence_active {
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
        Ok(())
    }

    fn start_validation(&mut self, shared: &Shared) {
        let (runner, outcome) =
            catch_runner_unwind(std::mem::take(&mut self.validation), |runner| {
                let mut driver = RuntimeValidationDriver {
                    runtime: self,
                    shared,
                };
                runner.start(&mut driver);
            });
        self.validation = runner;
        if let Err(payload) = outcome {
            std::panic::resume_unwind(payload);
        }
    }

    fn cancel_validation(&mut self, shared: &Shared, source: CancellationSource, detail: &str) {
        shared.validation_requested.store(false, Ordering::Release);
        let (runner, outcome) =
            catch_runner_unwind(std::mem::take(&mut self.validation), |runner| {
                let mut driver = RuntimeValidationDriver {
                    runtime: self,
                    shared,
                };
                runner.cancel(&mut driver, source, detail);
            });
        self.validation = runner;
        if let Err(payload) = outcome {
            std::panic::resume_unwind(payload);
        }
    }

    fn tick_validation(&mut self, shared: &Shared, delta: f32) {
        let (runner, outcome) =
            catch_runner_unwind(std::mem::take(&mut self.validation), |runner| {
                let mut driver = RuntimeValidationDriver {
                    runtime: self,
                    shared,
                };
                runner.tick(&mut driver, delta);
            });
        self.validation = runner;
        if let Err(payload) = outcome {
            std::panic::resume_unwind(payload);
        }
    }

    unsafe fn cancel_active(&mut self, shared: &Shared, source: CancellationSource, reason: &str) {
        shared.validation_requested.store(false, Ordering::Release);
        if self.validation.active() {
            self.cancel_validation(shared, source, reason);
        } else if self.sequence_active {
            self.cleanup(shared, reason);
        }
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
        if (input.consume_validation_keyboard || input.consume_validation_pad)
            && (shared.host.raw().input.block_title as usize) != 0
        {
            let mut mask = 0;
            if input.consume_validation_keyboard {
                mask |= BLOCK_KEYBOARD;
            }
            if input.consume_validation_pad {
                mask |= BLOCK_ALL_PAD;
            }
            shared.host.input().block_title(mask);
        }
        let external_dummy_request = shared.spawn_requested.load(Ordering::Acquire)
            || shared.spawn_back_requested.load(Ordering::Acquire)
            || shared.delete_requested.load(Ordering::Acquire);
        if self.validation.active() && external_dummy_request {
            self.cancel_validation(
                shared,
                CancellationSource::External,
                "an external dummy request arrived",
            );
            if self.validation.cleanup_pending() {
                // Do not let a new spawn/delete mutate actors while scoped
                // cleanup is still establishing restoration and removal.
                shared.spawn_requested.store(false, Ordering::Release);
                shared.spawn_back_requested.store(false, Ordering::Release);
                shared.delete_requested.store(false, Ordering::Release);
                self.block_menu_input(shared);
                self.tick_validation(shared, delta);
                self.draw_hud(shared);
                return Ok(());
            }
        }
        let spawn_back = shared.spawn_back_requested.swap(false, Ordering::AcqRel);
        let spawn_front = shared.spawn_requested.swap(false, Ordering::AcqRel);
        if spawn_back || spawn_front {
            let _ = self.request_test_dummy(shared, player_ready, spawn_back)?;
        }
        if shared.delete_requested.swap(false, Ordering::AcqRel) {
            let _ = self.delete_test_dummy(shared);
        }
        if !shared.config_bool(&shared.config_enabled, true) {
            shared.validation_requested.store(false, Ordering::Release);
            let source =
                outer_cancellation_source(self.validation.active(), true, false, false, false)
                    .unwrap_or(CancellationSource::Disable);
            self.cancel_active(shared, source, "disabled");
            self.menu_open = false;
            if self.validation.cleanup_pending() {
                self.block_menu_input(shared);
                self.tick_validation(shared, delta);
            }
            self.draw_hud(shared);
            return Ok(());
        }

        // A menu must never postpone actor-loss cleanup and leave time frozen.
        if self.sequence_active || self.validation.active() {
            let menu_player = shared.natives.player_ped();
            let expected_player = if self.sequence_active {
                self.player
            } else {
                self.validation.player().unwrap_or(menu_player)
            };
            let actor_lost = actor_loss_detected(
                player_ready,
                menu_player,
                expected_player,
                shared.natives.exists_checked(expected_player),
                self.sequence_active,
                shared.natives.exists_checked(self.target),
            );
            let source = outer_cancellation_source(
                self.validation.active(),
                false,
                actor_lost,
                false,
                false,
            );
            if actor_lost {
                self.cancel_active(
                    shared,
                    source.unwrap_or(CancellationSource::ActorLoss),
                    if player_ready {
                        "cut short: an actor is gone"
                    } else {
                        "cut short: you're gone"
                    },
                );
                if self.validation.cleanup_pending() {
                    self.tick_validation(shared, delta);
                }
                self.draw_hud(shared);
                return Ok(());
            }
        }

        let menu_was_open = self.menu_open;
        self.handle_menu(shared, &input);
        if menu_tick_consumed(self.menu_open, menu_was_open) {
            if self.validation.active() {
                let source = outer_cancellation_source(true, false, false, true, input.pause)
                    .unwrap_or(CancellationSource::Menu);
                self.cancel_validation(shared, source, "menu opened");
            } else if shared.validation_requested.load(Ordering::Acquire) {
                // Preserve the existing menu-close consumption tick.  The
                // queued validation start is handled on the following tick.
                self.menu_open = false;
            }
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
            self.cancel_active(
                shared,
                CancellationSource::ActorLoss,
                "cut short: you're gone",
            );
            self.draw_hud(shared);
            return Ok(());
        }
        let current_player = shared.natives.player_ped();
        if self.sequence_active || self.validation.active() {
            let expected_player = if self.sequence_active {
                self.player
            } else {
                self.validation.player().unwrap_or(current_player)
            };
            let actor_lost = actor_loss_detected(
                player_ready,
                current_player,
                expected_player,
                shared.natives.exists_checked(expected_player),
                self.sequence_active,
                shared.natives.exists_checked(self.target),
            );
            let source = outer_cancellation_source(
                self.validation.active(),
                false,
                actor_lost,
                false,
                false,
            );
            if actor_lost {
                self.cancel_active(
                    shared,
                    source.unwrap_or(CancellationSource::ActorLoss),
                    "cut short: an actor is gone",
                );
                if self.validation.cleanup_pending() {
                    self.tick_validation(shared, delta);
                }
                self.draw_hud(shared);
                return Ok(());
            }
        }
        if self.validation.active() && input.pause {
            let source = outer_cancellation_source(true, false, false, false, true)
                .unwrap_or(CancellationSource::Pause);
            self.cancel_validation(shared, source, "pause requested");
            self.block_menu_input(shared);
            if self.validation.cleanup_pending() {
                self.tick_validation(shared, delta);
            }
            self.draw_hud(shared);
            return Ok(());
        }

        let hosted_validation = shared.validation_requested.swap(false, Ordering::AcqRel);
        if hosted_validation {
            if self.validation.active() {
                self.cancel_validation(
                    shared,
                    CancellationSource::Trigger,
                    "trigger pressed again",
                );
            } else if self.sequence_active {
                shared.log(
                    LogLevel::Warn,
                    "Gun Fu validation request rejected: finish the active sequence first",
                );
                self.status = "Finish the active sequence before validation.".to_owned();
            } else {
                self.start_validation(shared);
            }
        }
        if self.validation.active() {
            // Host Action consumption covers the trigger chord.  This separate
            // title gate covers all polled input for the complete runner.
            self.block_menu_input(shared);
            self.tick_validation(shared, delta);
        } else if self.sequence_active {
            self.update_sequence(shared, &input, delta)?;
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

impl Runtime {
    unsafe fn shot_observation(&self, shared: &Shared, _expected: &ShotContext) -> ShotObservation {
        let player = shared.natives.player_ped();
        let weapon = shared.natives.current_weapon(player);
        let target = self.target;
        let target_exists = shared.natives.exists_checked(target);
        ShotObservation {
            player,
            player_valid: self.valid_player(shared, player),
            weapon,
            ammo_type: shared.natives.ammo_type(player, weapon),
            target,
            target_exists,
            target_dead: shared.natives.dead_checked(target),
            target_valid: target_exists == Some(true) && self.valid_target(shared, target, player),
            target_tagged: self.is_test_dummy(shared, target),
            target_serial: self.test_dummy_serial(shared, target),
        }
    }

    fn shot_timing(&self, shared: &Shared, delta: f32) -> (bool, bool) {
        let shot = match self.mode {
            Mode::Execution if self.waiting && self.active_clip >= 0 => shared
                .resources()
                .gfu
                .clips
                .get(self.active_clip as usize)
                .and_then(|clip| clip.shot_slots.get(self.next_shot as usize))
                .map(|shot| (true, *shot)),
            Mode::ExecuteS | Mode::ExecuteG => {
                let hold =
                    &shared.resources().gfh.holds[if self.mode == Mode::ExecuteS { 1 } else { 3 }];
                hold.shot_slots
                    .get(self.next_shot as usize)
                    .map(|shot| (self.state_time + delta >= shot.time, *shot))
            }
            _ => None,
        };
        shot.map_or((false, false), |(pending, shot)| (pending, shot.type_ == 1))
    }
}

struct RuntimeValidationDriver<'a> {
    runtime: &'a mut Runtime,
    shared: &'a Shared,
}

impl RuntimeValidationDriver<'_> {
    fn set_ammo_impl(&mut self, ammo: i32) -> Result<(), String> {
        if ammo < 0 {
            return Err(format!("validation requires finite ammo, got {ammo}"));
        }
        // SAFETY: script-thread driver; expected identity is checked before writing.
        unsafe {
            let player = self.shared.natives.player_ped();
            let weapon = self.shared.natives.current_weapon(player);
            let ammo_type = self.shared.natives.ammo_type(player, weapon);
            if player != self.runtime.player
                || weapon != self.runtime.weapon
                || ammo_type != self.runtime.ammo_type
                || self.shared.natives.exists_checked(player) != Some(true)
            {
                return Err("cannot set ammo: player/loadout changed".to_owned());
            }
            if ammo_type == 0 || !self.shared.natives.set_ammo(player, ammo_type, ammo) {
                return Err("cannot set ammo: native invocation failed".to_owned());
            }
            let actual = self.shared.natives.ammo(player, ammo_type);
            if actual != Some(ammo) {
                return Err(format!(
                    "ammo write readback expected={ammo} actual={actual:?}"
                ));
            }
            Ok(())
        }
    }
}

impl ValidationDriver for RuntimeValidationDriver<'_> {
    fn snapshot(&mut self) -> ValidationSnapshot {
        // SAFETY: the driver is created only on the script thread.  This reads
        // actual state and never substitutes a newly resolved player handle.
        unsafe {
            let player = self.shared.natives.player_ped();
            let weapon = self.shared.natives.current_weapon(player);
            let ammo_type = self.shared.natives.ammo_type(player, weapon);
            let ammo = self.shared.natives.ammo(player, ammo_type);
            let target = self.runtime.target;
            let target_exists = shared_target_exists(self.shared, target);
            ValidationSnapshot {
                sequence_active: self.runtime.sequence_active,
                mode: self.runtime.mode,
                active_clip: self.runtime.active_clip,
                waiting: self.runtime.waiting,
                next_shot: self.runtime.next_shot,
                shots_fired: self.runtime.shots_fired,
                ground: self.runtime.ground,
                paused: self.runtime.paused,
                menu_open: self.runtime.menu_open,
                enabled: self.shared.config_bool(&self.shared.config_enabled, true),
                overlay: self.shared.config_bool(&self.shared.config_overlay, true),
                ammo,
                target,
                target_exists,
                target_valid: target_exists == Some(true)
                    && self.runtime.valid_target(self.shared, target, player),
                target_dead: self.shared.natives.dead_checked(target),
                target_serial: self.runtime.test_dummy_serial(self.shared, target),
                target_health: self.shared.natives.health(target),
                lethal_pending: self.runtime.lethal_pending,
                player,
                player_exists: self.shared.natives.exists_checked(player),
                player_valid: self.runtime.valid_player(self.shared, player),
                weapon,
                ammo_type,
                status: self.runtime.status.clone(),
                time_scale: TimeScaleSnapshot {
                    result: self.runtime.last_time_scale_result,
                    active: self.runtime.time_scale_owner.active(),
                    baseline: self.runtime.time_scale_owner.baseline(),
                    last: self.runtime.time_scale_owner.last(),
                    current: self.shared.natives.time_scale(),
                },
            }
        }
    }

    fn log(&mut self, level: ValidationLogLevel, text: &str) {
        let level = match level {
            ValidationLogLevel::Info => LogLevel::Info,
            ValidationLogLevel::Warn => LogLevel::Warn,
            ValidationLogLevel::Error => LogLevel::Error,
        };
        self.shared.log(level, text);
    }

    fn set_status(&mut self, text: &str) {
        self.runtime.status = text.to_owned();
    }

    fn capture_state(&mut self) -> Result<ValidationState, String> {
        // SAFETY: validation starts from the script-thread tick.
        unsafe {
            let player = self.shared.natives.player_ped();
            if !self.runtime.valid_player(self.shared, player) {
                return Err("player is not ready".to_owned());
            }
            let weapon = self.shared.natives.current_weapon(player);
            let ammo_type = self.shared.natives.ammo_type(player, weapon);
            let ammo = self.shared.natives.ammo(player, ammo_type);
            if weapon == 0 || ammo_type == 0 {
                return Err("current weapon/ammo type is unavailable".to_owned());
            }
            let Some(ammo) = ammo else {
                return Err("ammo could not be read".to_owned());
            };
            if ammo < 0 {
                return Err("unlimited ammo cannot be restored with SET_AMMO".to_owned());
            }
            let (Some(position), Some(heading)) = (
                self.shared.natives.coords_checked(player),
                self.shared.natives.heading_checked(player),
            ) else {
                return Err("player transform could not be read".to_owned());
            };
            if !finite_vec(position) || !heading.is_finite() {
                return Err("player transform was non-finite".to_owned());
            }
            self.runtime.player = player;
            self.runtime.weapon = weapon;
            self.runtime.ammo_type = ammo_type;
            Ok(ValidationState {
                player,
                weapon,
                ammo_type,
                ammo,
                preferred_clip: self.shared.config_choice(&self.shared.config_clip),
                overlay: self.shared.config_bool(&self.shared.config_overlay, true),
                slow_motion: self
                    .shared
                    .config_bool(&self.shared.config_slow_motion, true),
                enabled: self.shared.config_bool(&self.shared.config_enabled, true),
                position,
                heading,
            })
        }
    }

    fn restore_state(
        &mut self,
        state: &ValidationState,
        preserve_disabled: bool,
    ) -> Result<(), String> {
        let enabled = if preserve_disabled {
            false
        } else {
            state.enabled
        };
        self.shared
            .set_choice(&self.shared.config_clip, state.preferred_clip);
        self.shared
            .set_bool(&self.shared.config_overlay, state.overlay);
        self.shared
            .set_bool(&self.shared.config_slow_motion, state.slow_motion);
        self.shared.set_bool(&self.shared.config_enabled, enabled);
        let mut errors = Vec::new();
        if self.shared.config_choice(&self.shared.config_clip) != state.preferred_clip
            || self.shared.config_bool(&self.shared.config_overlay, true) != state.overlay
            || self
                .shared
                .config_bool(&self.shared.config_slow_motion, true)
                != state.slow_motion
            || self.shared.config_bool(&self.shared.config_enabled, true) != enabled
        {
            errors.push("config readback differed".to_owned());
        }
        // SAFETY: restoration is on the script thread and never writes ammo or
        // transforms through a changed player/loadout identity.
        unsafe {
            let player = self.shared.natives.player_ped();
            if player != state.player || self.shared.natives.exists_checked(player) != Some(true) {
                errors
                    .push("player changed or was lost; native restoration unavailable".to_owned());
            } else {
                let weapon = self.shared.natives.current_weapon(player);
                let ammo_type = self.shared.natives.ammo_type(player, weapon);
                if weapon != state.weapon || ammo_type != state.ammo_type {
                    errors.push(format!(
                        "loadout changed and no supported weapon-restore path exists: expected weapon={} type={} actual weapon={weapon} type={ammo_type}",
                        state.weapon, state.ammo_type
                    ));
                } else {
                    if !self
                        .shared
                        .natives
                        .set_ammo(player, state.ammo_type, state.ammo)
                    {
                        errors.push("ammo restoration invocation failed".to_owned());
                    }
                    let actual = self.shared.natives.ammo(player, state.ammo_type);
                    if actual != Some(state.ammo) {
                        errors.push(format!(
                            "ammo readback expected={} actual={actual:?}",
                            state.ammo
                        ));
                    }
                }
                if !self
                    .shared
                    .natives
                    .set_coords_heading(player, state.position, state.heading)
                {
                    errors.push("transform restoration invocation failed".to_owned());
                }
                if !self.runtime.transform_matches(
                    self.shared,
                    player,
                    state.position,
                    state.heading,
                ) {
                    errors.push("transform readback differed".to_owned());
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn configure_scenario(
        &mut self,
        expected: &ValidationState,
        enabled: bool,
        preferred_clip: u32,
        overlay: bool,
        slow_motion: bool,
        ammo: i32,
    ) -> Result<(), String> {
        // SAFETY: verify the captured loadout before any scenario write.
        unsafe {
            let player = self.shared.natives.player_ped();
            let weapon = self.shared.natives.current_weapon(player);
            let ammo_type = self.shared.natives.ammo_type(player, weapon);
            if player != expected.player
                || self.shared.natives.exists_checked(player) != Some(true)
                || weapon != expected.weapon
                || ammo_type != expected.ammo_type
            {
                return Err(format!(
                    "loadout changed before scenario; expected player={}:{:x} weapon={} type={} actual player={}:{:x} weapon={weapon} type={ammo_type}",
                    expected.player.lo,
                    expected.player.hi,
                    expected.weapon,
                    expected.ammo_type,
                    player.lo,
                    player.hi
                ));
            }
            self.runtime.player = player;
            self.runtime.weapon = weapon;
            self.runtime.ammo_type = ammo_type;
        }
        self.shared.set_bool(&self.shared.config_enabled, enabled);
        self.shared
            .set_choice(&self.shared.config_clip, preferred_clip);
        self.shared.set_bool(&self.shared.config_overlay, overlay);
        self.shared
            .set_bool(&self.shared.config_slow_motion, slow_motion);
        if self.shared.config_bool(&self.shared.config_enabled, true) != enabled
            || self.shared.config_choice(&self.shared.config_clip) != preferred_clip
            || self.shared.config_bool(&self.shared.config_overlay, true) != overlay
            || self
                .shared
                .config_bool(&self.shared.config_slow_motion, true)
                != slow_motion
        {
            return Err("scenario config readback differed".to_owned());
        }
        self.set_ammo_impl(ammo)
    }

    fn set_ammo(&mut self, ammo: i32) -> Result<(), String> {
        self.set_ammo_impl(ammo)
    }

    fn tagged_dummies(&mut self) -> Vec<DummyIdentity> {
        // SAFETY: read-only handle/tag/serial enumeration; no handle ownership.
        unsafe {
            let player = self.shared.natives.player_ped();
            self.shared
                .natives
                .nearby_peds(player)
                .into_iter()
                .filter(|candidate| {
                    self.shared.natives.exists_checked(*candidate) == Some(true)
                        && self.runtime.is_test_dummy(self.shared, *candidate)
                })
                .map(|handle| DummyIdentity {
                    handle,
                    serial: self.runtime.test_dummy_serial(self.shared, handle),
                })
                .collect()
        }
    }

    fn actor_exists(&mut self, actor: Handle) -> Option<bool> {
        // SAFETY: script-thread existence query; uncertainty stays unknown.
        unsafe { self.shared.natives.exists_checked(actor) }
    }

    fn request_dummy(&mut self, facing_away: bool) -> Result<u32, String> {
        // SAFETY: script-thread worker request path; no native dummy deletion.
        unsafe {
            match self
                .runtime
                .request_test_dummy(self.shared, true, facing_away)
            {
                Ok(true) => Ok(self.runtime.dummy_request_serial),
                Ok(false) => Err(self.runtime.status.clone()),
                Err(error) => Err(error.to_string()),
            }
        }
    }

    fn request_delete_dummy(&mut self, serial: u32) -> Result<(), String> {
        // Serial-scoped worker request; true means transport only.
        if self.runtime.emit_dummy_delete(self.shared, serial) {
            Ok(())
        } else {
            Err(self.runtime.status.clone())
        }
    }

    fn target_live(&mut self, target: Handle) -> bool {
        // SAFETY: reuse production target validity on the script thread.
        unsafe {
            let player = self.shared.natives.player_ped();
            self.shared.natives.exists_checked(target) == Some(true)
                && self.shared.natives.dead_checked(target) == Some(false)
                && self.runtime.valid_target(self.shared, target, player)
        }
    }

    fn orientation(&mut self, target: Handle) -> i32 {
        // SAFETY: reuse production orientation calculation on the script thread.
        unsafe {
            let player = self.shared.natives.player_ped();
            self.runtime.orientation(self.shared, player, target)
        }
    }

    fn try_start(
        &mut self,
        expected: &ValidationStart,
        throw_mode: bool,
    ) -> Result<StartOutcome, String> {
        // SAFETY: reuses production setup/selection/placement/bone mapping with
        // the complete expected context and no unconstrained second search.
        unsafe {
            self.runtime
                .try_start_validated(self.shared, expected, throw_mode)
        }
    }

    fn shot_guard(&mut self, expected: &ValidationStart, delta: f32) -> ShotGuard {
        // SAFETY: script-thread read-only context checks and resource lookup.
        unsafe {
            let context = expected.shot_context();
            let gate = evaluate_shot_gate(
                &context,
                self.runtime.shot_observation(self.shared, &context),
            );
            let (pending, next_lethal) = self.runtime.shot_timing(self.shared, delta);
            ShotGuard {
                gate,
                pending,
                next_lethal,
                fallback_pending: self.runtime.lethal_pending,
            }
        }
    }

    fn sequence_tick(&mut self, input: ValidationInput, delta: f32) -> Result<(), String> {
        let input = InputState::from(input);
        // SAFETY: this is the same real input/update/fire/ammo path as manual play.
        unsafe {
            self.runtime
                .update_sequence(self.shared, &input, delta)
                .map_err(|error| error.to_string())
        }
    }

    fn cleanup(&mut self, reason: &str) -> Result<(), String> {
        // SAFETY: every production driver cleanup is on the script thread.
        unsafe {
            self.runtime.cleanup(self.shared, reason);
        }
        if let Some(error) = self.runtime.cleanup_error.take() {
            return Err(error);
        }
        if self.runtime.sequence_active {
            return Err("sequence remained active after cleanup".to_owned());
        }
        if matches!(
            self.runtime.last_time_scale_result,
            Some(TimeScaleResult::Invalid | TimeScaleResult::WriteFailed)
        ) {
            return Err(format!(
                "time-scale restoration was not verified: {:?}",
                self.runtime.last_time_scale_result
            ));
        }
        Ok(())
    }

    fn restoration_limit(&mut self) -> Option<String> {
        Some("freeze/invincible/ragdoll/event-flag readback is unavailable; off-script native restoration is not guaranteed".to_owned())
    }
}

unsafe fn shared_target_exists(shared: &Shared, target: Handle) -> Option<bool> {
    if target.valid() {
        shared.natives.exists_checked(target)
    } else {
        None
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
        self.ground = ground_for_transition(self.mode, next, self.ground);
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
                match hold_input_action(
                    self.ground,
                    input.execute || input.accept,
                    input.throw_pressed || input.down,
                ) {
                    HoldInputAction::StandingFinish => {
                        self.begin_hold_execution(shared, false);
                    }
                    HoldInputAction::GroundFinish => {
                        self.begin_hold_execution(shared, true);
                    }
                    HoldInputAction::Down => self.set_mode(shared, Mode::Down),
                    HoldInputAction::Up => self.set_mode(shared, Mode::Up),
                    HoldInputAction::None => {}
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
                if !self.fire_shot(shared, shot) || !self.sequence_active {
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
            if !self.fire_shot(shared, shot) || !self.sequence_active {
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

    unsafe fn fire_shot(&mut self, shared: &Shared, shot: Shot) -> bool {
        let Some(context) = self.shot_context else {
            self.cleanup(shared, "Shot cancelled: expected context is missing");
            return false;
        };
        macro_rules! shot_write {
            ($expression:expr, $name:expr) => {{
                match evaluate_shot_gate(&context, self.shot_observation(shared, &context)) {
                    ShotGate::Allow => {}
                    ShotGate::ActualDeath => {
                        self.lethal_pending = false;
                        self.cleanup(shared, "Shot cancelled: target is actually dead");
                        return false;
                    }
                    ShotGate::Cancel(reason) => {
                        self.lethal_pending = false;
                        self.cleanup(shared, &format!("Shot cancelled: {reason}"));
                        return false;
                    }
                }
                if !$expression {
                    let reason = format!("Shot native invocation failed: {}", $name);
                    self.lethal_pending = false;
                    self.cleanup(shared, &reason);
                    return false;
                }
            }};
        }

        if !shared.natives.weapon_ready(self.player) {
            if context.serial.is_some() {
                self.cleanup(
                    shared,
                    "Shot cancelled: validation weapon is not ready; refill forbidden",
                );
                return false;
            }
            shot_write!(shared.natives.refill_current_weapon(self.player), "refill");
        }
        match evaluate_shot_gate(&context, self.shot_observation(shared, &context)) {
            ShotGate::Allow => {}
            ShotGate::ActualDeath => {
                self.cleanup(shared, "Shot cancelled: target is actually dead");
                return false;
            }
            ShotGate::Cancel(reason) => {
                self.cleanup(shared, &format!("Shot cancelled: {reason}"));
                return false;
            }
        }
        if !self.account_ammo(shared, true) {
            self.cleanup(shared, "Ammo could not be read; shot cancelled");
            return false;
        }
        let Some(before) = self.ammo(shared) else {
            self.cleanup(shared, "Ammo could not be read; shot cancelled");
            return false;
        };
        self.ammo_before_shot = before;
        self.ammo_debt_active = before > 0;
        self.ammo_debt_frames = 8;
        let remaining = (self.saved_health - self.damage_dealt).max(1);
        if shot.type_ == 1 {
            let low_health = remaining.clamp(1, 60);
            shot_write!(
                shared
                    .natives
                    .set_max_health(self.target, self.saved_max_health),
                "set_max_health"
            );
            shot_write!(
                shared.natives.set_health(self.target, low_health),
                "set_health"
            );
            self.last_target_health = low_health;
            shot_write!(
                shared.natives.clear_last_damage(self.target),
                "clear_last_damage"
            );
            self.lethal_pending = true;
            self.lethal_stage = 0;
            self.lethal_timer = 0.0;
        } else if self.shots_fired == 0 {
            shot_write!(shared.natives.play_pain(self.target), "play_pain");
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
        shot_write!(
            shared.natives.shoot_trigger(self.player, aim),
            "shoot_trigger"
        );
        self.shots_fired += 1;
        self.status = if shot.type_ == 1 {
            "Lethal shot request accepted; outcome unverified.".to_owned()
        } else {
            "Shot request accepted; outcome unverified.".to_owned()
        };
        true
    }

    unsafe fn account_ammo(&mut self, shared: &Shared, force: bool) -> bool {
        if !self.ammo_debt_active {
            return true;
        }
        if !self.player.valid() || shared.natives.exists_checked(self.player) != Some(true) {
            return false;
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
            let expected = self.ammo_before_shot - 1;
            if !shared
                .natives
                .set_ammo(self.player, self.ammo_type, expected)
                || self.ammo(shared) != Some(expected)
            {
                shared.log(
                    LogLevel::Warn,
                    "Gun Fu could not verify delayed ammo accounting",
                );
                return false;
            }
        }
        self.ammo_debt_active = false;
        true
    }

    unsafe fn observe_target_damage(&mut self, shared: &Shared) {
        if shared.natives.exists_checked(self.target) != Some(true) {
            return;
        }
        let Some(current) = shared.natives.health(self.target) else {
            // Unknown health is neither zero nor proof of death/damage.
            return;
        };
        if current >= 0 && self.last_target_health > current {
            self.damage_dealt += self.last_target_health - current;
        }
        self.last_target_health = current;
    }

    unsafe fn update_lethal_fallback(&mut self, shared: &Shared, delta: f32) {
        if !self.lethal_pending {
            return;
        }
        let Some(context) = self.shot_context else {
            self.cleanup(
                shared,
                "Lethal fallback cancelled: expected context is missing",
            );
            return;
        };
        let gate = evaluate_shot_gate(&context, self.shot_observation(shared, &context));
        let action = match lethal_stage_action(self.lethal_stage, self.lethal_timer, delta, gate) {
            Ok(action) => action,
            Err(reason) => {
                self.lethal_pending = false;
                self.cleanup(shared, &format!("Lethal fallback cancelled: {reason}"));
                return;
            }
        };
        match action {
            LethalAction::Clear => {
                self.lethal_pending = false;
                self.lethal_stage = 0;
                self.lethal_timer = 0.0;
                return;
            }
            LethalAction::Wait => {
                self.lethal_timer += delta;
                return;
            }
            LethalAction::ShootBullet | LethalAction::Damage | LethalAction::SetHealth => {}
        }

        let mut bone_ok = false;
        let mut target_position =
            shared
                .natives
                .bone_coords(self.target, joaat(b"SKEL_Head"), &mut bone_ok);
        if !bone_ok || !finite_vec(target_position) {
            target_position = shared.natives.coords(self.target);
            target_position.z += 1.4;
        }
        let muzzle = self.muzzle_position(shared);
        macro_rules! lethal_write {
            ($expression:expr, $name:expr) => {{
                match evaluate_shot_gate(&context, self.shot_observation(shared, &context)) {
                    ShotGate::Allow => {}
                    ShotGate::ActualDeath => {
                        self.lethal_pending = false;
                        self.lethal_stage = 0;
                        self.lethal_timer = 0.0;
                        return;
                    }
                    ShotGate::Cancel(reason) => {
                        self.lethal_pending = false;
                        self.cleanup(shared, &format!("Lethal fallback cancelled: {reason}"));
                        return;
                    }
                }
                if !$expression {
                    let reason = format!("Lethal native invocation failed: {}", $name);
                    self.lethal_pending = false;
                    self.cleanup(shared, &reason);
                    return;
                }
            }};
        }
        match action {
            LethalAction::ShootBullet => {
                lethal_write!(
                    shared.natives.shoot_bullet(
                        muzzle,
                        target_position,
                        5000,
                        self.weapon,
                        self.player,
                        true,
                    ),
                    "shoot_bullet"
                );
                self.lethal_stage = 1;
            }
            LethalAction::Damage => {
                lethal_write!(
                    shared
                        .natives
                        .damage(self.target, 5000, self.player, self.weapon),
                    "damage"
                );
                self.lethal_stage = 2;
            }
            LethalAction::SetHealth => {
                lethal_write!(shared.natives.set_health(self.target, 0), "set_health");
                // Invocation is not proof of death. Stage 3 waits for an
                // independent dead query; no lethal success is logged here.
                self.lethal_stage = 3;
            }
            LethalAction::Wait | LethalAction::Clear => unreachable!(),
        }
        self.lethal_timer = 0.0;
    }

    fn finish_cleanup(&mut self, reason: &str) {
        self.sequence_active = false;
        self.paused = false;
        self.mode = Mode::Idle;
        self.active_clip = -1;
        self.waiting = false;
        self.blend_active = false;
        self.fire_requested = false;
        self.ground = false;
        self.lethal_pending = false;
        self.lethal_stage = 0;
        self.lethal_timer = 0.0;
        self.shot_context = None;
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
        if let Some(error) = self.cleanup_retry_blocked.clone() {
            // The time-scale owner released an unreadable/failed value. Without
            // a fresh ownership proof, retrying could overwrite another writer.
            self.cleanup_error = Some(error);
            return;
        }
        self.cleanup_error = None;
        macro_rules! record_error {
            ($message:expr) => {{
                let message = $message;
                if self.cleanup_error.is_none() {
                    self.cleanup_error = Some(message.to_owned());
                }
            }};
        }
        macro_rules! cleanup_write {
            ($expression:expr, $name:expr) => {{
                if !$expression {
                    record_error!(format!("cleanup native invocation failed: {}", $name));
                }
            }};
        }
        self.restore_time_scale(shared);
        let time_scale_result = self.last_time_scale_result;
        if matches!(
            time_scale_result,
            Some(TimeScaleResult::Invalid | TimeScaleResult::WriteFailed)
        ) {
            let error =
                "time-scale restoration was not verified; current value will not be overwritten";
            if validation_time_scale_retry_blocked(self.validation.active(), time_scale_result) {
                self.cleanup_retry_blocked = Some(error.to_owned());
            }
            record_error!(error);
        }
        if self.sequence_active {
            let generation = shared.generation.load(Ordering::Acquire);
            shared.emit_clear(generation);
            if !self.account_ammo(shared, true) {
                record_error!("delayed ammo accounting could not be verified");
            }
            let player_exists = shared.natives.exists_checked(self.player);
            let target_exists = shared.natives.exists_checked(self.target);
            if player_exists.is_none() {
                record_error!("player existence is unknown during cleanup");
            }
            if target_exists.is_none() {
                record_error!("target existence is unknown during cleanup");
            }
            if player_exists == Some(true) && target_exists == Some(true) {
                cleanup_write!(
                    shared.natives.no_collision(self.player, self.target, false),
                    "no_collision player"
                );
                cleanup_write!(
                    shared.natives.no_collision(self.target, self.player, false),
                    "no_collision target"
                );
            }
            if player_exists == Some(true) {
                cleanup_write!(shared.natives.freeze(self.player, false), "unfreeze player");
                cleanup_write!(
                    shared.natives.invincible(self.player, false),
                    "player invincible"
                );
                cleanup_write!(
                    shared
                        .natives
                        .set_can_be_damaged(self.player, self.saved_player_can_damage),
                    "player damage flag"
                );
                if shared.natives.can_be_damaged(self.player) != Some(self.saved_player_can_damage)
                {
                    record_error!("player damage-flag readback differed");
                }
            }
            if target_exists == Some(true) {
                cleanup_write!(shared.natives.freeze(self.target, false), "unfreeze target");
                cleanup_write!(
                    shared.natives.can_ragdoll(self.target, true),
                    "target ragdoll"
                );
                cleanup_write!(
                    shared.natives.block_events(self.target, false),
                    "target block_events"
                );
                cleanup_write!(
                    shared.natives.keep_task(self.target, false),
                    "target keep_task"
                );
                cleanup_write!(
                    shared
                        .natives
                        .set_can_be_damaged(self.target, self.saved_target_can_damage),
                    "target damage flag"
                );
                cleanup_write!(
                    shared
                        .natives
                        .set_max_health(self.target, self.saved_max_health),
                    "target max health"
                );
                if shared.natives.can_be_damaged(self.target) != Some(self.saved_target_can_damage)
                {
                    record_error!("target damage-flag readback differed");
                }
                if shared.natives.max_health(self.target) != Some(self.saved_max_health) {
                    record_error!("target max-health readback differed");
                }
                match shared.natives.dead_checked(self.target) {
                    Some(false) => {
                        let restored = 1
                            .max(self.saved_health - self.damage_dealt)
                            .max((self.saved_max_health + 2) / 3);
                        cleanup_write!(
                            shared.natives.set_health(self.target, restored),
                            "target health"
                        );
                        cleanup_write!(
                            shared.natives.clear_tasks(self.target),
                            "target clear_tasks"
                        );
                        if shared.natives.health(self.target) != Some(restored) {
                            record_error!("target health readback differed");
                        }
                    }
                    Some(true) => {}
                    None => record_error!("target death state is unknown during cleanup"),
                }
            }
            shared.log(LogLevel::Info, &format!("Gun Fu cleanup: {reason}"));
        }
        if let Some(error) = &self.cleanup_error {
            shared.log(LogLevel::Warn, error);
        }
        if cleanup_context_retained(self.validation.active(), self.cleanup_error.is_some()) {
            // Validation retries need the original actor/health/flag context.
            // Manual cleanup retains its original finish-on-error behavior.
            self.status = reason.to_owned();
        } else {
            self.finish_cleanup(reason);
        }
    }

    fn cleanup_off_script_thread(&mut self, shared: &Shared, reason: &str) {
        // PengVIn does not specify shutdown's thread. Unlike tick, this path
        // must not call Natives unless on_script_thread explicitly confirms the
        // script context. Keep all thread-safe event/state cleanup, and make
        // the unavoidable omitted native restoration visible in the log.
        if self.sequence_active {
            self.cleanup_error = Some(
                "off-script shutdown omitted native time-scale and actor restoration".to_owned(),
            );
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
        shared.validation_requested.store(false, Ordering::Release);
        let on_script = shared.on_script_thread();
        let mut serials = self.validation.owned_serials();
        let mut restoration_unverified = false;
        if on_script {
            if self.validation.active() {
                self.cancel_validation(shared, CancellationSource::Shutdown, "mod unloaded");
            }
            if self.validation.cleanup_pending() {
                restoration_unverified = true;
                shared.log(
                    LogLevel::Error,
                    "Gun Fu validation shutdown cleanup is still pending; recovery is transferred to the scoped worker cleanup record and incomplete native restoration is UNVERIFIED",
                );
            }
            if self.sequence_active {
                // SAFETY: explicitly verified immediately before this cleanup.
                unsafe { self.cleanup(shared, "mod unloaded") };
            }
        } else if self.validation.active() || self.sequence_active {
            restoration_unverified = true;
            shared.log(
                LogLevel::Error,
                "Gun Fu shutdown is off the script thread; native time-scale, transform, ammo, and actor restoration is UNVERIFIED",
            );
        }

        if let Some(abandoned) = self.validation.abandon() {
            restoration_unverified = true;
            for serial in abandoned.serials {
                if !serials.contains(&serial) {
                    serials.push(serial);
                }
            }
            let state = abandoned.saved;
            let enabled = if abandoned.preserve_disabled {
                false
            } else {
                state.enabled
            };
            shared.set_choice(&shared.config_clip, state.preferred_clip);
            shared.set_bool(&shared.config_overlay, state.overlay);
            shared.set_bool(&shared.config_slow_motion, state.slow_motion);
            shared.set_bool(&shared.config_enabled, enabled);
        }
        if !on_script && self.sequence_active {
            self.cleanup_off_script_thread(shared, "mod unloaded");
        }
        if self.dummy_request_serial != 0 && !serials.contains(&self.dummy_request_serial) {
            serials.push(self.dummy_request_serial);
        }

        let generation = shared.generation.load(Ordering::Acquire);
        shared.emit_clear(generation);
        for serial in serials {
            let _ = self.emit_dummy_delete(shared, serial);
        }
        if restoration_unverified {
            self.status =
                "Mod unloaded with native restoration UNVERIFIED; scoped worker cleanup requested."
                    .to_owned();
            shared.log(LogLevel::Error, &self.status);
        }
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
    ) -> PortResult<bool> {
        if !shared.config_bool(&shared.config_enabled, true) {
            return Ok(false);
        }
        if self.sequence_active {
            self.status =
                "Finish or release the current target before spawning a test dummy.".to_owned();
            return Ok(false);
        }
        if !player_ready {
            self.status = "The player is not ready for a test scenario.".to_owned();
            return Ok(false);
        }
        let player = shared.natives.player_ped();
        if !self.valid_player(shared, player) {
            self.status = "Get out of the vehicle and stand up first.".to_owned();
            return Ok(false);
        }
        const MODELS: [u64; 3] = [
            0xb71c_a950_f8ea_dfe5,
            0x99aa_b817_c549_b47e,
            0xa761_2a34_7c55_134d,
        ];
        let (Some(position), Some(heading)) = (
            shared.natives.coords_checked(player),
            shared.natives.heading_checked(player),
        ) else {
            self.status = "Player transform could not be read for a test dummy.".to_owned();
            return Ok(false);
        };
        if !finite_vec(position) || !heading.is_finite() {
            self.status = "Player transform was non-finite for a test dummy.".to_owned();
            return Ok(false);
        }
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
        let Some(next_serial) = self.dummy_request_serial.checked_add(1) else {
            self.status = "Test dummy serial exhausted; reload before another spawn.".to_owned();
            return Ok(false);
        };
        if next_serial == 0 || next_serial > i32::MAX as u32 {
            self.status = "Test dummy serial exhausted; reload before another spawn.".to_owned();
            return Ok(false);
        }
        self.dummy_request_serial = next_serial;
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
            return Ok(false);
        }
        self.status = if facing_away {
            "Test dummy requested, facing away.".to_owned()
        } else {
            "Test dummy requested, facing you.".to_owned()
        };
        Ok(true)
    }

    /// Returns only whether the serial-scoped worker request was sent, never
    /// deletion completion.  This method performs no native calls and is also
    /// usable by the thread-safe shutdown event path.
    fn emit_dummy_delete(&mut self, shared: &Shared, serial: u32) -> bool {
        let encoded = match encode_dummy_delete_packet(&DummyDeletePacket { id: serial }) {
            Ok(encoded) => encoded,
            Err(error) => {
                self.status = format!("Could not encode scoped test dummy deletion: {error}");
                return false;
            }
        };
        if !shared.emit_vise_event("gunfu.dummy.delete", &encoded) {
            self.status =
                format!("Could not send test dummy deletion for serial {serial} to VISE.");
            return false;
        }
        self.status = format!("Test dummy deletion requested for serial {serial}.");
        true
    }

    /// Returns only whether every required worker request was sent, never
    /// deletion completion.  Unknown/untagged identities fail closed rather
    /// than reintroducing an unscoped delete-all command.
    unsafe fn delete_test_dummy(&mut self, shared: &Shared) -> bool {
        if self.sequence_active && self.is_test_dummy(shared, self.target) {
            self.status = "Finish or release the current test dummy first.".to_owned();
            return false;
        }
        let player = shared.natives.player_ped();
        let mut serials = Vec::new();
        for candidate in shared.natives.nearby_peds(player) {
            if !self.is_test_dummy(shared, candidate) {
                continue;
            }
            let Some(serial) = self.test_dummy_serial(shared, candidate) else {
                self.status =
                    "Tagged dummy has no readable serial; scoped deletion refused.".to_owned();
                return false;
            };
            if !serials.contains(&serial) {
                serials.push(serial);
            }
        }
        if self.dummy_request_serial != 0 && !serials.contains(&self.dummy_request_serial) {
            serials.push(self.dummy_request_serial);
        }
        if serials.is_empty() {
            self.status = "No serial-scoped test dummy request is known.".to_owned();
            return false;
        }
        let mut sent = true;
        for serial in serials {
            sent &= self.emit_dummy_delete(shared, serial);
        }
        sent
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
                "GUN FU 0.1.0 - standalone",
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
                "Run sequential validation".to_owned(),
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

        let last_row = if (self.sequence_active && self.paused)
            || (!self.sequence_active && !self.validation.active())
        {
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
                    if self.validation.active() {
                        details.push_str(" - validation shot guarded");
                    } else {
                        let seconds =
                            max_f32(0.0, SHOT_WAIT_SECONDS + SHOT_BLEND_SECONDS - self.wait_time)
                                as i32;
                        details.push_str(&format!(" - FIRE: click/RT ({seconds}s)"));
                    }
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
        } else if self.validation.active() {
            self.draw_text(
                shared,
                "Sequential validation active; real sequence input is gated",
                x,
                layout.row(2),
                text_scale * 0.85,
                foreground,
            );
            self.draw_text(
                shared,
                "Shift+T / LB+RB: cancel",
                x,
                layout.row(3),
                text_scale * 0.85,
                foreground,
            );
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
            self.draw_text(
                shared,
                "Shift+T / LB+RB: run sequential validation",
                x,
                layout.row(4),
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
        let user = self as *const Self as usize;
        let validation_action = host
            .actions()
            .action("sequential_validation", "Run sequential validation")
            .description("Run the real Gun Fu state machine through deterministic sequential scenarios; press again to cancel.")
            .default_key(KeyChord::new(VALIDATION_KEY, MOD_SHIFT))
            .default_pad(PadChord::new(VALIDATION_PAD_MASK))
            .consume(true)
            .on_trigger(validation_action_callback, user)
            .ok_or_else(|| {
                "Gun Fu initialization failed: could not register sequential validation action"
                    .to_owned()
            })?;
        self.shared
            .validation_action_id
            .store(validation_action, Ordering::Release);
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
            "Gun Fu 0.1.0 standalone initialized; original ASI was not executed",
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
            // SAFETY: abort_with_error is only called from the tick boundary.
            unsafe {
                runtime.cancel_active(
                    &shared,
                    CancellationSource::Error,
                    "port error: sequence stopped",
                );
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
            || (raw.actions.register as usize) == 0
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

unsafe extern "C" fn validation_action_callback(user: usize, _id: u32) {
    if user == 0 {
        return;
    }
    // SAFETY: register passes this stable NativeMod address and the host does
    // not invoke action callbacks after mod destruction.
    let this = unsafe { &*(user as *const GunFuMod) };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        this.shared
            .validation_requested
            .store(true, Ordering::Release);
    }));
    if let Err(payload) = outcome {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            this.shared.log(
                LogLevel::Error,
                &format!("panic in Gun Fu validation action: {}", panic_text(payload)),
            );
        }));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_cleanup_retry_policy_preserves_context_without_changing_manual_cleanup() {
        assert!(cleanup_context_retained(true, true));
        assert!(!cleanup_context_retained(true, false));
        assert!(
            !cleanup_context_retained(false, true),
            "manual cleanup keeps its original finish-on-error behavior"
        );
        assert!(!cleanup_context_retained(false, false));

        assert!(validation_time_scale_retry_blocked(
            true,
            Some(TimeScaleResult::Invalid)
        ));
        assert!(validation_time_scale_retry_blocked(
            true,
            Some(TimeScaleResult::WriteFailed)
        ));
        assert!(!validation_time_scale_retry_blocked(
            true,
            Some(TimeScaleResult::ExternalChange)
        ));
        assert!(!validation_time_scale_retry_blocked(
            true,
            Some(TimeScaleResult::Unchanged)
        ));
        assert!(!validation_time_scale_retry_blocked(
            false,
            Some(TimeScaleResult::Invalid)
        ));
        assert!(!validation_time_scale_retry_blocked(true, None));
    }

    #[test]
    fn ground_transitions_keep_ground_hold_up_and_finish_routes_real() {
        let mut ground = false;
        ground = ground_for_transition(Mode::Throw, Mode::Hold, ground);
        assert!(!ground);
        ground = ground_for_transition(Mode::Hold, Mode::Down, ground);
        assert!(ground);
        ground = ground_for_transition(Mode::Down, Mode::Hold, ground);
        assert!(
            ground,
            "completed Down must return to persistent ground Hold"
        );
        assert_eq!(hold_input_action(ground, false, true), HoldInputAction::Up);
        assert_eq!(
            hold_input_action(ground, true, false),
            HoldInputAction::GroundFinish
        );
        ground = ground_for_transition(Mode::Hold, Mode::ExecuteG, ground);
        assert!(ground);

        ground = ground_for_transition(Mode::Hold, Mode::Up, true);
        assert!(ground, "Up retains ground until the transition completes");
        ground = ground_for_transition(Mode::Up, Mode::Hold, ground);
        assert!(!ground, "completed Up returns to standing Hold");
        assert_eq!(
            hold_input_action(ground, false, true),
            HoldInputAction::Down
        );
        assert_eq!(
            hold_input_action(ground, true, false),
            HoldInputAction::StandingFinish
        );
        assert!(!ground_for_transition(Mode::Hold, Mode::ExecuteS, true));
    }

    #[test]
    fn pause_edge_and_paused_ticks_bar_sequence_input() {
        assert_eq!(
            sequence_tick_gate(false, false),
            SequenceTickGate::RunInputAndUpdate
        );
        assert_eq!(
            sequence_tick_gate(false, true),
            SequenceTickGate::TogglePauseAndReturn
        );
        assert_eq!(
            sequence_tick_gate(true, false),
            SequenceTickGate::PausedReturn
        );
        assert_eq!(
            sequence_tick_gate(true, true),
            SequenceTickGate::TogglePauseAndReturn
        );
    }

    #[test]
    fn menu_close_tick_remains_consumed() {
        assert!(menu_tick_consumed(true, false));
        assert!(menu_tick_consumed(false, true), "closing tick is consumed");
        assert!(menu_tick_consumed(true, true));
        assert!(!menu_tick_consumed(false, false));
    }
}
