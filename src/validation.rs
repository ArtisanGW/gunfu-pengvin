//! Deterministic sequential validation planning, input routing, and safety gates.
//! The production driver calls the real sequence runtime. Dummy commands are
//! serial-scoped one-way requests; Luau remains the sole dummy-handle owner.
//! Request counters are never proof of native shot/lethal outcomes.

use crate::gunfu::Mode;
use crate::native::Handle;
use crate::resources::Vec3;
use crate::time_scale::TimeScaleResult;
use pengvin_mod::actions::{KeyChord, PadChord};
use pengvin_mod::input::{
    MOD_ALT, MOD_CTRL, MOD_SHIFT, PAD_A, PAD_B, PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT,
    PAD_DPAD_UP, PAD_LEFT_SHOULDER, PAD_LEFT_THUMB, PAD_MENU, PAD_RIGHT_SHOULDER, PAD_RIGHT_THUMB,
    PAD_VIEW, PAD_X, PAD_Y, VK_T,
};
use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub(crate) const VALIDATION_KEY: u8 = VK_T;
pub(crate) const VALIDATION_PAD_MASK: u32 = PAD_LEFT_SHOULDER | PAD_RIGHT_SHOULDER;
pub(crate) const MENU_ITEM_COUNT: i32 = 10;
pub(crate) const MENU_VALIDATION_INDEX: i32 = 8;
pub(crate) const MENU_CLOSE_INDEX: i32 = 9;
const MAX_SCENARIO_TICKS: u32 = 2_400;
const MAX_CLEANUP_TICKS: u32 = 2_400;
const CLEANUP_QUIESCENCE_TICKS: u32 = 2;
const WORKER_TIMEOUT_SECONDS: f32 = 10.0;
const RUNNER_AMMO: i32 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChordSample {
    pub t_down: bool,
    pub modifiers: u8,
    pub buttons: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChordRouting {
    pub throw_pressed: bool,
    pub suppress_keyboard: bool,
    pub suppress_pad: bool,
    /// Test/diagnostic mirror of the host gate, never a second trigger.
    pub ordered_pad_edge: bool,
}

#[derive(Default)]
pub(crate) struct ChordRouter {
    previous_t: bool,
    previous_keyboard_chord: bool,
    previous_key_binding: KeyChord,
    keyboard_latched: bool,
    pad_latched: bool,
    pad_armed: bool,
    pad_active: bool,
    previous_pad_binding: u32,
}

impl ChordRouter {
    pub(crate) fn update(
        &mut self,
        sample: ChordSample,
        key: KeyChord,
        pad: PadChord,
    ) -> ChordRouting {
        const MOD_MASK: u8 = MOD_CTRL | MOD_SHIFT | MOD_ALT;
        if key != self.previous_key_binding {
            self.keyboard_latched = false;
            self.previous_keyboard_chord = false;
        }
        self.previous_key_binding = key;
        let keyboard_selected = key.is_bound() && key.vk == VALIDATION_KEY;
        let keyboard_chord = keyboard_selected
            && sample.t_down
            && sample.modifiers & MOD_MASK == key.modifiers & MOD_MASK;
        if !keyboard_selected {
            self.keyboard_latched = false;
            self.previous_keyboard_chord = false;
        } else if keyboard_chord && !self.previous_keyboard_chord {
            self.keyboard_latched = true;
        }
        let suppress_keyboard = keyboard_selected && (self.keyboard_latched || keyboard_chord);
        let keyboard_released =
            keyboard_selected && !sample.t_down && sample.modifiers & key.modifiers & MOD_MASK == 0;
        if keyboard_released && self.keyboard_latched {
            self.keyboard_latched = false; // consumption includes the release tick
        }
        let throw_pressed = sample.t_down
            && !self.previous_t
            && sample.modifiers & MOD_MASK == 0
            && !suppress_keyboard;

        if pad.buttons != self.previous_pad_binding {
            self.pad_latched = false;
            self.pad_armed = false;
            self.pad_active = false;
            self.previous_pad_binding = pad.buttons;
        }
        let mut ordered_pad_edge = false;
        if pad.is_bound() {
            let first = pad_chord_first(pad.buttons);
            let rest = pad.buttons & !first;
            let first_down = first != 0 && sample.buttons & first != 0;
            let rest_held = sample.buttons & rest;
            if !first_down {
                self.pad_armed = false;
                self.pad_active = false;
            } else if rest == 0 {
                self.pad_armed = false;
                self.pad_active = false;
                ordered_pad_edge = !self.pad_latched;
                self.pad_latched = true;
            } else if !self.pad_armed && !self.pad_active {
                // Host semantics: first button must be held before the rest.
                if rest_held == 0 {
                    self.pad_armed = true;
                }
            } else if self.pad_armed && rest_held == rest {
                self.pad_armed = false;
                self.pad_active = true;
                self.pad_latched = true;
                ordered_pad_edge = true;
            } else if self.pad_active && rest_held == 0 {
                self.pad_active = false;
                self.pad_armed = true;
            }
        } else {
            self.pad_latched = false;
            self.pad_armed = false;
            self.pad_active = false;
        }
        let pad_release = pad.is_bound() && sample.buttons & pad.buttons == 0;
        let suppress_pad = pad.is_bound() && (self.pad_latched || self.pad_active);
        if pad_release && self.pad_latched && !self.pad_active {
            self.pad_latched = false;
        }
        self.previous_keyboard_chord = keyboard_chord;
        self.previous_t = sample.t_down;
        ChordRouting {
            throw_pressed,
            suppress_keyboard,
            suppress_pad,
            ordered_pad_edge,
        }
    }
}

fn pad_chord_first(buttons: u32) -> u32 {
    const ORDER: &[u32] = &[
        PAD_MENU,
        PAD_VIEW,
        PAD_LEFT_THUMB,
        PAD_RIGHT_THUMB,
        PAD_LEFT_SHOULDER,
        PAD_RIGHT_SHOULDER,
        PAD_A,
        PAD_B,
        PAD_X,
        PAD_Y,
        PAD_DPAD_UP,
        PAD_DPAD_DOWN,
        PAD_DPAD_LEFT,
        PAD_DPAD_RIGHT,
    ];
    ORDER
        .iter()
        .copied()
        .find(|bit| buttons & bit != 0)
        .unwrap_or(0)
}

pub(crate) const fn wrap_menu_index(index: i32, direction: i32) -> i32 {
    (index + direction + MENU_ITEM_COUNT) % MENU_ITEM_COUNT
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ValidationInput {
    pub pause: bool,
    pub execute: bool,
    pub throw_pressed: bool,
    pub fire: bool,
    pub release: bool,
    pub accept: bool,
    pub down: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TimeScaleSnapshot {
    pub result: Option<TimeScaleResult>,
    pub active: bool,
    pub baseline: Option<f32>,
    pub last: Option<f32>,
    pub current: Option<f32>,
}

#[derive(Clone, Debug)]
pub(crate) struct ValidationSnapshot {
    pub sequence_active: bool,
    pub mode: Mode,
    pub active_clip: i32,
    pub waiting: bool,
    pub next_shot: u32,
    pub shots_fired: i32,
    pub ground: bool,
    pub paused: bool,
    pub menu_open: bool,
    pub enabled: bool,
    pub overlay: bool,
    pub ammo: Option<i32>,
    pub target: Handle,
    pub target_exists: Option<bool>,
    pub target_valid: bool,
    pub target_dead: Option<bool>,
    pub target_serial: Option<u32>,
    pub target_health: Option<i32>,
    pub lethal_pending: bool,
    pub player: Handle,
    pub player_exists: Option<bool>,
    pub player_valid: bool,
    pub weapon: u32,
    pub ammo_type: i32,
    pub status: String,
    pub time_scale: TimeScaleSnapshot,
}

impl Default for ValidationSnapshot {
    fn default() -> Self {
        Self {
            sequence_active: false,
            mode: Mode::Idle,
            active_clip: -1,
            waiting: false,
            next_shot: 0,
            shots_fired: 0,
            ground: false,
            paused: false,
            menu_open: false,
            enabled: true,
            overlay: true,
            ammo: Some(RUNNER_AMMO),
            target: Handle::default(),
            target_exists: None,
            target_valid: false,
            target_dead: None,
            target_serial: None,
            target_health: None,
            lethal_pending: false,
            player: Handle::default(),
            player_exists: None,
            player_valid: false,
            weapon: 0,
            ammo_type: 0,
            status: String::new(),
            time_scale: TimeScaleSnapshot::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ValidationState {
    pub player: Handle,
    pub weapon: u32,
    pub ammo_type: i32,
    pub ammo: i32,
    pub preferred_clip: u32,
    pub overlay: bool,
    pub slow_motion: bool,
    pub enabled: bool,
    pub position: Vec3,
    pub heading: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ValidationStart {
    pub saved: ValidationState,
    pub target: Handle,
    pub serial: u32,
    pub ammo: i32,
    pub expected_clip: i32,
}

impl ValidationStart {
    pub(crate) fn shot_context(&self) -> ShotContext {
        ShotContext {
            player: self.saved.player,
            target: self.target,
            weapon: self.saved.weapon,
            ammo_type: self.saved.ammo_type,
            serial: Some(self.serial),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DummyIdentity {
    pub handle: Handle,
    pub serial: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShotContext {
    pub player: Handle,
    pub target: Handle,
    pub weapon: u32,
    pub ammo_type: i32,
    pub serial: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShotObservation {
    pub player: Handle,
    pub player_valid: bool,
    pub weapon: u32,
    pub ammo_type: i32,
    pub target: Handle,
    pub target_exists: Option<bool>,
    pub target_dead: Option<bool>,
    pub target_valid: bool,
    pub target_tagged: bool,
    pub target_serial: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShotGate {
    Allow,
    ActualDeath,
    Cancel(&'static str),
}

pub(crate) fn evaluate_shot_gate(expected: &ShotContext, actual: ShotObservation) -> ShotGate {
    if actual.player != expected.player || !actual.player_valid {
        return ShotGate::Cancel("player identity/readiness changed");
    }
    if actual.weapon != expected.weapon || actual.ammo_type != expected.ammo_type {
        return ShotGate::Cancel("player loadout changed");
    }
    if actual.target != expected.target {
        return ShotGate::Cancel("target handle changed");
    }
    match actual.target_exists {
        Some(true) => {}
        Some(false) => return ShotGate::Cancel("target was deleted"),
        None => return ShotGate::Cancel("target existence is unknown"),
    }
    if let Some(serial) = expected.serial
        && (!actual.target_tagged || actual.target_serial != Some(serial))
    {
        return ShotGate::Cancel("validation target tag/serial changed or handle was reused");
    }
    match actual.target_dead {
        Some(true) => return ShotGate::ActualDeath,
        None => return ShotGate::Cancel("target death state is unknown"),
        Some(false) => {}
    }
    if !actual.target_valid {
        return ShotGate::Cancel("target is invalid but still alive");
    }
    ShotGate::Allow
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LethalAction {
    Wait,
    ShootBullet,
    Damage,
    SetHealth,
    Clear,
}

pub(crate) fn lethal_stage_action(
    stage: i32,
    timer: f32,
    delta: f32,
    gate: ShotGate,
) -> Result<LethalAction, &'static str> {
    match gate {
        ShotGate::ActualDeath => return Ok(LethalAction::Clear),
        ShotGate::Cancel(reason) => return Err(reason),
        ShotGate::Allow => {}
    }
    let elapsed = timer + delta;
    match stage {
        0 if elapsed >= 0.45 => Ok(LethalAction::ShootBullet),
        1 if elapsed >= 0.35 => Ok(LethalAction::Damage),
        2 if elapsed >= 0.20 => Ok(LethalAction::SetHealth),
        0..=3 => Ok(LethalAction::Wait),
        _ => Err("invalid lethal stage"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ShotGuard {
    pub gate: ShotGate,
    pub pending: bool,
    pub next_lethal: bool,
    pub fallback_pending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValidationLogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CancellationSource {
    Menu,
    Pause,
    Disable,
    ActorLoss,
    Shutdown,
    Trigger,
    Error,
    External,
}

impl CancellationSource {
    fn name(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::Pause => "pause",
            Self::Disable => "disable",
            Self::ActorLoss => "actor-loss",
            Self::Shutdown => "shutdown",
            Self::Trigger => "trigger",
            Self::Error => "error",
            Self::External => "external",
        }
    }
}

pub(crate) fn actor_loss_detected(
    player_ready: bool,
    current_player: Handle,
    expected_player: Handle,
    player_exists: Option<bool>,
    sequence_active: bool,
    target_exists: Option<bool>,
) -> bool {
    !player_ready
        || !current_player.valid()
        || current_player != expected_player
        || player_exists != Some(true)
        || (sequence_active && target_exists != Some(true))
}

pub(crate) fn outer_cancellation_source(
    validation_active: bool,
    disabled: bool,
    actor_lost: bool,
    menu_consumed: bool,
    pause: bool,
) -> Option<CancellationSource> {
    if !validation_active {
        return None;
    }
    if disabled {
        Some(CancellationSource::Disable)
    } else if actor_lost {
        Some(CancellationSource::ActorLoss)
    } else if menu_consumed {
        Some(CancellationSource::Menu)
    } else if pause {
        Some(CancellationSource::Pause)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartOutcome {
    Started,
    Refused,
}

pub(crate) trait ValidationDriver {
    fn snapshot(&mut self) -> ValidationSnapshot;
    fn log(&mut self, level: ValidationLogLevel, text: &str);
    fn set_status(&mut self, text: &str);
    fn capture_state(&mut self) -> Result<ValidationState, String>;
    fn restore_state(
        &mut self,
        state: &ValidationState,
        preserve_disabled: bool,
    ) -> Result<(), String>;
    fn configure_scenario(
        &mut self,
        expected: &ValidationState,
        enabled: bool,
        preferred_clip: u32,
        overlay: bool,
        slow_motion: bool,
        ammo: i32,
    ) -> Result<(), String>;
    fn set_ammo(&mut self, ammo: i32) -> Result<(), String>;
    fn tagged_dummies(&mut self) -> Vec<DummyIdentity>;
    fn actor_exists(&mut self, actor: Handle) -> Option<bool>;
    fn request_dummy(&mut self, facing_away: bool) -> Result<u32, String>;
    fn request_delete_dummy(&mut self, serial: u32) -> Result<(), String>;
    fn target_live(&mut self, target: Handle) -> bool;
    fn orientation(&mut self, target: Handle) -> i32;
    fn try_start(
        &mut self,
        expected: &ValidationStart,
        throw_mode: bool,
    ) -> Result<StartOutcome, String>;
    fn shot_guard(&mut self, expected: &ValidationStart, delta: f32) -> ShotGuard;
    fn sequence_tick(&mut self, input: ValidationInput, delta: f32) -> Result<(), String>;
    fn cleanup(&mut self, reason: &str) -> Result<(), String>;
    fn restoration_limit(&mut self) -> Option<String> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScenarioKind {
    Execution(usize),
    ThrowHold,
    GroundTransitions,
    StandingFinish,
    GroundFinish,
    AmmoStartFailure,
    AmmoShotFailure,
    AmmoHoldFailure,
    Cancel(CancellationSource),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Scenario {
    pub name: &'static str,
    pub kind: ScenarioKind,
    pub facing_away: bool,
    pub expected_shots: i32,
    pub overlay: Option<bool>,
    pub slow_motion: Option<bool>,
    pub check_time_scale: bool,
}

macro_rules! scenario {
    ($name:expr, $kind:expr, $away:expr, $shots:expr, $overlay:expr, $slow:expr, $time:expr) => {
        Scenario {
            name: $name,
            kind: $kind,
            facing_away: $away,
            expected_shots: $shots,
            overlay: $overlay,
            slow_motion: $slow,
            check_time_scale: $time,
        }
    };
}

pub(crate) const SCENARIOS: &[Scenario] = &[
    scenario!(
        "execution[0]/Head Off+cooperative-time-scale",
        ScenarioKind::Execution(0),
        false,
        1,
        None,
        Some(true),
        true
    ),
    scenario!(
        "execution[1]/Over The Hip",
        ScenarioKind::Execution(1),
        false,
        1,
        None,
        None,
        false
    ),
    scenario!(
        "execution[2]/Leg And Head",
        ScenarioKind::Execution(2),
        false,
        2,
        None,
        None,
        false
    ),
    scenario!(
        "execution[3]/Behind You",
        ScenarioKind::Execution(3),
        false,
        1,
        None,
        None,
        false
    ),
    scenario!(
        "execution[4]/On Your Knees+facing-away",
        ScenarioKind::Execution(4),
        true,
        1,
        None,
        None,
        false
    ),
    scenario!(
        "throw/hold/release+overlay-hidden",
        ScenarioKind::ThrowHold,
        false,
        0,
        Some(false),
        None,
        false
    ),
    scenario!(
        "hold/down/ground-hold/up",
        ScenarioKind::GroundTransitions,
        false,
        0,
        None,
        None,
        false
    ),
    scenario!(
        "finish/standing",
        ScenarioKind::StandingFinish,
        false,
        2,
        None,
        None,
        false
    ),
    scenario!(
        "finish/ground",
        ScenarioKind::GroundFinish,
        false,
        2,
        None,
        None,
        false
    ),
    scenario!(
        "ammo/start-zero",
        ScenarioKind::AmmoStartFailure,
        false,
        0,
        None,
        None,
        false
    ),
    scenario!(
        "ammo/waiting-shot-zero",
        ScenarioKind::AmmoShotFailure,
        false,
        0,
        None,
        None,
        false
    ),
    scenario!(
        "ammo/hold-finish-zero",
        ScenarioKind::AmmoHoldFailure,
        false,
        0,
        None,
        None,
        false
    ),
    scenario!(
        "cancel/menu",
        ScenarioKind::Cancel(CancellationSource::Menu),
        false,
        0,
        None,
        None,
        false
    ),
    scenario!(
        "cancel/pause",
        ScenarioKind::Cancel(CancellationSource::Pause),
        false,
        0,
        None,
        None,
        false
    ),
    scenario!(
        "cancel/disable",
        ScenarioKind::Cancel(CancellationSource::Disable),
        false,
        0,
        None,
        None,
        false
    ),
    scenario!(
        "cancel/actor-loss",
        ScenarioKind::Cancel(CancellationSource::ActorLoss),
        false,
        0,
        None,
        None,
        false
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Prepare,
    WaitDummy,
    Start,
    Run,
    Cleanup,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Pass,
    Fail,
    Skip,
    Unverified,
}

impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Self::Pass => "PASS",
            Self::Fail => "FAIL",
            Self::Skip => "SKIP",
            Self::Unverified => "UNVERIFIED",
        }
    }
}

enum Flow {
    Continue,
    Finish(Outcome, String),
}

#[derive(Debug)]
struct ShotEvidence {
    ammo_before: Option<i32>,
    health_before: Option<i32>,
    ammo_observed: bool,
    damage_observed: bool,
    death_observed: bool,
}

#[derive(Clone)]
struct CleanupState {
    outcome: Outcome,
    actual: String,
    reason: String,
    external: Option<CancellationSource>,
    sequence_cleanup_verified: bool,
    restore_verified: bool,
    pending_identities: Vec<DummyIdentity>,
    delete_requested: Vec<u32>,
    require_worker_timeout: bool,
    quiet_ticks: u32,
    quiet_seconds: f32,
    ticks: u32,
    errors: Vec<String>,
    terminal_logged: bool,
}

pub(crate) struct AbandonedValidation {
    pub saved: ValidationState,
    pub serials: Vec<u32>,
    pub preserve_disabled: bool,
}

pub(crate) struct ValidationRunner {
    active: bool,
    scenario_index: usize,
    step: Step,
    progress: u8,
    ticks: u32,
    saved: Option<ValidationState>,
    dummy: Option<DummyIdentity>,
    dummy_requested: Option<u32>,
    dummy_observed: bool,
    retired: Vec<DummyIdentity>,
    observed_waiting_shot: Option<u32>,
    time_scale_skip_logged: bool,
    scenario_ammo: i32,
    last_ammo: Option<i32>,
    forced_ammo: Option<i32>,
    shot_evidence: Vec<ShotEvidence>,
    cleanup: Option<CleanupState>,
    preserve_disabled: bool,
    passed: usize,
    failed: usize,
    skipped: usize,
    unverified: usize,
    cancelled: usize,
}

impl Default for ValidationRunner {
    fn default() -> Self {
        Self {
            active: false,
            scenario_index: 0,
            step: Step::Prepare,
            progress: 0,
            ticks: 0,
            saved: None,
            dummy: None,
            dummy_requested: None,
            dummy_observed: false,
            retired: Vec::new(),
            observed_waiting_shot: None,
            time_scale_skip_logged: false,
            scenario_ammo: RUNNER_AMMO,
            last_ammo: None,
            forced_ammo: None,
            shot_evidence: Vec::new(),
            cleanup: None,
            preserve_disabled: false,
            passed: 0,
            failed: 0,
            skipped: 0,
            unverified: 0,
            cancelled: 0,
        }
    }
}

impl ValidationRunner {
    pub(crate) fn active(&self) -> bool {
        self.active
    }

    pub(crate) fn cleanup_pending(&self) -> bool {
        self.active && self.step == Step::Cleanup
    }

    pub(crate) fn player(&self) -> Option<Handle> {
        self.active
            .then(|| self.saved.map(|state| state.player))
            .flatten()
    }

    pub(crate) fn owned_serials(&self) -> Vec<u32> {
        let mut serials = Vec::new();
        for identity in self.retired.iter().chain(self.dummy.iter()).chain(
            self.cleanup
                .iter()
                .flat_map(|cleanup| cleanup.pending_identities.iter()),
        ) {
            if let Some(serial) = identity.serial
                && !serials.contains(&serial)
            {
                serials.push(serial);
            }
        }
        if let Some(serial) = self.dummy_requested
            && !serials.contains(&serial)
        {
            serials.push(serial);
        }
        serials
    }

    pub(crate) fn start(&mut self, driver: &mut dyn ValidationDriver) {
        if self.active {
            return;
        }
        match driver.capture_state() {
            Ok(saved) => {
                // Includes the parent restart fix: all stale timeout, scenario,
                // dummy, observation, and cleanup progress is cleared.
                *self = Self::default();
                self.saved = Some(saved);
                self.active = true;
                driver.log(ValidationLogLevel::Info, &format!("Gun Fu validation suite START scenarios={}; serial-scoped dummy cleanup; native shot/lethal attribution is UNVERIFIED unless independently observed", SCENARIOS.len()));
            }
            Err(error) => {
                *self = Self::default();
                driver.log(ValidationLogLevel::Error, &format!("Gun Fu validation suite FAIL setup expected=capturable finite ammo/loadout/transform actual={error}"));
                driver.set_status(&format!("Validation setup failed: {error}"));
            }
        }
    }

    pub(crate) fn tick(&mut self, driver: &mut dyn ValidationDriver, delta: f32) {
        if !self.active {
            return;
        }
        if self.step == Step::Cleanup {
            self.drive_cleanup(driver, delta);
            return;
        }
        self.ticks = self.ticks.saturating_add(1);
        if self.ticks > MAX_SCENARIO_TICKS {
            self.begin_cleanup(
                driver,
                Outcome::Fail,
                format!(
                    "expected scenario progress within {MAX_SCENARIO_TICKS} ticks actual=timeout"
                ),
                None,
            );
            self.drive_cleanup(driver, delta);
            return;
        }
        if let Err(error) = self.validated_snapshot(driver, delta) {
            self.begin_cleanup(driver, Outcome::Fail, error, None);
            self.drive_cleanup(driver, delta);
            return;
        }
        let flow = match self.step {
            Step::Prepare => self.prepare(driver),
            Step::WaitDummy => self.wait_dummy(driver),
            Step::Start => self.start_sequence(driver),
            Step::Run => self.run_sequence(driver, delta),
            Step::Cleanup => unreachable!(),
        };
        match flow {
            Ok(Flow::Continue) => {}
            Ok(Flow::Finish(outcome, actual)) => {
                self.begin_cleanup(driver, outcome, actual, None);
                self.drive_cleanup(driver, delta);
            }
            Err(error) => {
                self.begin_cleanup(driver, Outcome::Fail, error, None);
                self.drive_cleanup(driver, delta);
            }
        }
    }

    pub(crate) fn cancel(
        &mut self,
        driver: &mut dyn ValidationDriver,
        source: CancellationSource,
        detail: &str,
    ) {
        if !self.active {
            return;
        }
        if source == CancellationSource::Disable {
            self.preserve_disabled = true;
        }
        if self.step == Step::Cleanup {
            if let Some(cleanup) = &mut self.cleanup
                && cleanup.external.is_none()
            {
                cleanup.external = Some(source);
            }
            return;
        }
        let actual = format!(
            "validation {source} cancellation: {detail}",
            source = source.name()
        );
        self.begin_cleanup(driver, Outcome::Skip, actual, Some(source));
        self.drive_cleanup(driver, 0.0);
    }

    pub(crate) fn abandon(&mut self) -> Option<AbandonedValidation> {
        if !self.active {
            return None;
        }
        let abandoned = AbandonedValidation {
            saved: self.saved?,
            serials: self.owned_serials(),
            preserve_disabled: self.preserve_disabled,
        };
        self.active = false;
        Some(abandoned)
    }

    fn scenario(&self) -> &'static Scenario {
        &SCENARIOS[self.scenario_index.min(SCENARIOS.len() - 1)]
    }

    fn expectation(&self) -> ValidationStart {
        let saved = self.saved.expect("active runner has saved state");
        let dummy = self.dummy.expect("active sequence has a dummy");
        let expected_clip = match self.scenario().kind {
            ScenarioKind::Execution(index) => index as i32,
            ScenarioKind::AmmoStartFailure | ScenarioKind::AmmoShotFailure => 0,
            _ => -1,
        };
        ValidationStart {
            saved,
            target: dummy.handle,
            serial: dummy.serial.expect("fresh dummy has a serial"),
            ammo: self.scenario_ammo,
            expected_clip,
        }
    }

    fn validated_snapshot(
        &mut self,
        driver: &mut dyn ValidationDriver,
        _delta: f32,
    ) -> Result<ValidationSnapshot, String> {
        let snapshot = driver.snapshot();
        let saved = self.saved.ok_or("validation saved state is missing")?;
        if snapshot.menu_open {
            return Err("menu opened without the outer cancellation route running".to_owned());
        }
        if !snapshot.enabled {
            return Err("disabled without the outer cancellation route running".to_owned());
        }
        if snapshot.player != saved.player
            || snapshot.player_exists != Some(true)
            || snapshot.weapon != saved.weapon
            || snapshot.ammo_type != saved.ammo_type
        {
            return Err(format!(
                "player/loadout changed; expected player={}:{:x} weapon={} type={} actual player={}:{:x} exists={:?} weapon={} type={}",
                saved.player.lo,
                saved.player.hi,
                saved.weapon,
                saved.ammo_type,
                snapshot.player.lo,
                snapshot.player.hi,
                snapshot.player_exists,
                snapshot.weapon,
                snapshot.ammo_type
            ));
        }
        if self.step == Step::Start && !snapshot.player_valid {
            return Err("player is not ready immediately before start".to_owned());
        }
        if self.step != Step::Prepare {
            let ammo = snapshot.ammo.ok_or("ammo became unreadable")?;
            if let Some(forced) = self.forced_ammo {
                if ammo != forced {
                    return Err(format!(
                        "forced ammo changed expected={forced} actual={ammo}"
                    ));
                }
            } else {
                let floor = self.scenario_ammo - snapshot.shots_fired;
                if ammo > self.scenario_ammo || ammo < floor {
                    return Err(format!(
                        "ammo mutated outside observed shot accounting expected={floor}..={} actual={ammo} shots={}",
                        self.scenario_ammo, snapshot.shots_fired
                    ));
                }
            }
            if self.last_ammo.is_some_and(|previous| ammo > previous) {
                return Err(format!(
                    "ammo increased outside observed shot accounting previous={:?} actual={ammo}",
                    self.last_ammo
                ));
            }
            self.last_ammo = Some(ammo);
        }
        if matches!(self.step, Step::Start | Step::Run) && snapshot.sequence_active {
            let dummy = self.dummy.ok_or("validated dummy handle is missing")?;
            if snapshot.target != dummy.handle
                || snapshot.target_exists != Some(true)
                || snapshot.target_serial != dummy.serial
            {
                return Err(format!(
                    "target identity/tag changed expected={}:{:x}/serial={:?} actual={}:{:x} exists={:?} serial={:?}",
                    dummy.handle.lo,
                    dummy.handle.hi,
                    dummy.serial,
                    snapshot.target.lo,
                    snapshot.target.hi,
                    snapshot.target_exists,
                    snapshot.target_serial
                ));
            }
            if snapshot.target_dead.is_none() {
                return Err("target death state is unknown".to_owned());
            }
            if snapshot.target_dead == Some(false)
                && !snapshot.target_valid
                && (snapshot.lethal_pending || snapshot.waiting)
            {
                return Err("target is invalid but alive with lethal/shot work pending".to_owned());
            }
        }
        self.observe_shot_evidence(&snapshot);
        Ok(snapshot)
    }

    fn prepare(&mut self, driver: &mut dyn ValidationDriver) -> Result<Flow, String> {
        let scenario = self.scenario();
        let saved = self.saved.ok_or("validation saved state is missing")?;
        let preferred_clip = match scenario.kind {
            ScenarioKind::Execution(index) => index as u32 + 1,
            ScenarioKind::AmmoStartFailure | ScenarioKind::AmmoShotFailure => 1,
            _ => saved.preferred_clip,
        };
        let ammo = match scenario.kind {
            ScenarioKind::AmmoStartFailure => 0,
            ScenarioKind::AmmoShotFailure | ScenarioKind::AmmoHoldFailure => 1,
            _ => RUNNER_AMMO,
        };
        driver.configure_scenario(
            &saved,
            saved.enabled,
            preferred_clip,
            scenario.overlay.unwrap_or(saved.overlay),
            scenario.slow_motion.unwrap_or(saved.slow_motion),
            ammo,
        )?;
        self.retired = driver.tagged_dummies();
        self.dummy = None;
        self.dummy_requested = None;
        self.dummy_observed = false;
        self.observed_waiting_shot = None;
        self.time_scale_skip_logged = false;
        self.shot_evidence.clear();
        self.forced_ammo = None;
        self.scenario_ammo = ammo;
        self.last_ammo = Some(ammo);
        self.progress = 0;
        self.ticks = 0;
        let serial = driver.request_dummy(scenario.facing_away)?;
        if serial == 0 {
            return Err("worker returned zero dummy serial".to_owned());
        }
        self.dummy_requested = Some(serial);
        driver.set_status(&format!(
            "Validation {}/{}: {}",
            self.scenario_index + 1,
            SCENARIOS.len(),
            scenario.name
        ));
        driver.log(ValidationLogLevel::Info, &format!("Gun Fu validation scenario={} expected=fresh live tagged dummy serial={serial} facing={} ammo={ammo} result=START cleanup=pending", scenario.name, if scenario.facing_away { "away" } else { "you" }));
        self.step = Step::WaitDummy;
        Ok(Flow::Continue)
    }

    fn wait_dummy(&mut self, driver: &mut dyn ValidationDriver) -> Result<Flow, String> {
        let tagged = driver.tagged_dummies();
        if let Some(expected) = self.dummy {
            if !tagged.contains(&expected) {
                return Err(format!(
                    "dummy mutated during WaitDummy expected={}:{:x}/serial={:?} actual={tagged:?}",
                    expected.handle.lo, expected.handle.hi, expected.serial
                ));
            }
        } else {
            for retired in &self.retired {
                if driver.actor_exists(retired.handle) != Some(false) {
                    return Ok(Flow::Continue);
                }
            }
            let requested = self
                .dummy_requested
                .ok_or("dummy request serial is missing")?;
            if tagged.iter().any(|identity| {
                identity.serial != Some(requested) && !self.retired.contains(identity)
            }) {
                return Err(format!(
                    "unexpected stale/unscoped dummy arrival actual={tagged:?}"
                ));
            }
            if tagged.len() > 1 {
                return Err(format!("expected one fresh tagged dummy actual={tagged:?}"));
            }
            if let Some(candidate) = tagged.first().copied() {
                if candidate.serial != Some(requested) {
                    return Ok(Flow::Continue);
                }
                self.dummy = Some(candidate);
                self.dummy_observed = true;
            } else {
                return Ok(Flow::Continue);
            }
        }
        let candidate = self.dummy.ok_or("validated dummy handle is missing")?;
        let scenario = self.scenario();
        let expected_orientation = i32::from(scenario.facing_away);
        let actual_orientation = driver.orientation(candidate.handle);
        if !driver.target_live(candidate.handle) || actual_orientation != expected_orientation {
            return Err(format!(
                "expected fresh live tagged dummy serial={:?} orientation={expected_orientation} actual=live={} orientation={actual_orientation}",
                candidate.serial,
                driver.target_live(candidate.handle)
            ));
        }
        driver.log(ValidationLogLevel::Info, &format!("Gun Fu validation scenario={} expected=fresh live tagged dummy actual=observed handle={}:{:x} serial={:?} orientation={actual_orientation} result=OBSERVED cleanup=pending", scenario.name, candidate.handle.lo, candidate.handle.hi, candidate.serial));
        self.step = Step::Start;
        Ok(Flow::Continue)
    }

    fn start_sequence(&mut self, driver: &mut dyn ValidationDriver) -> Result<Flow, String> {
        let scenario = self.scenario();
        let expected = self.expectation();
        let execution_clip = match scenario.kind {
            ScenarioKind::Execution(index) => Some(index),
            ScenarioKind::AmmoStartFailure | ScenarioKind::AmmoShotFailure => Some(0),
            _ => None,
        };
        let throw_mode = execution_clip.is_none();
        match driver.try_start(&expected, throw_mode)? {
            StartOutcome::Refused => {
                let snapshot = driver.snapshot();
                if matches!(scenario.kind, ScenarioKind::AmmoStartFailure)
                    && !snapshot.sequence_active
                    && snapshot.status.contains("No ammo")
                {
                    return Ok(Flow::Finish(
                        Outcome::Pass,
                        format!("expected=zero-ammo refusal actual={}", snapshot.status),
                    ));
                }
                return Err(format!(
                    "production start refused actual={}",
                    snapshot.status
                ));
            }
            StartOutcome::Started => {}
        }
        let snapshot = self.validated_snapshot(driver, 0.0)?;
        let expected_mode = if throw_mode {
            Mode::Throw
        } else {
            Mode::Execution
        };
        let expected_clip = execution_clip.map_or(-1, |index| index as i32);
        if !snapshot.sequence_active
            || snapshot.mode != expected_mode
            || snapshot.active_clip != expected_clip
            || snapshot.target != expected.target
            || snapshot.target_serial != Some(expected.serial)
        {
            return Err(format!(
                "expected start mode={expected_mode:?} clip={expected_clip} target/serial=validated actual=active={} mode={:?} clip={} target={}:{:x} serial={:?} status={}",
                snapshot.sequence_active,
                snapshot.mode,
                snapshot.active_clip,
                snapshot.target.lo,
                snapshot.target.hi,
                snapshot.target_serial,
                snapshot.status
            ));
        }
        self.progress = 0;
        self.observed_waiting_shot = None;
        self.shot_evidence.clear();
        self.step = Step::Run;
        driver.log(ValidationLogLevel::Info, &format!("Gun Fu validation scenario={} expected={expected_mode:?}/clip={expected_clip} actual={:?}/clip={} result=STARTED cleanup=pending", scenario.name, snapshot.mode, snapshot.active_clip));
        Ok(Flow::Continue)
    }

    fn run_sequence(
        &mut self,
        driver: &mut dyn ValidationDriver,
        delta: f32,
    ) -> Result<Flow, String> {
        match self.scenario().kind {
            ScenarioKind::Execution(_) | ScenarioKind::AmmoShotFailure => {
                self.run_execution(driver, delta)
            }
            ScenarioKind::ThrowHold => self.run_throw_hold(driver, delta),
            ScenarioKind::GroundTransitions => self.run_ground_transitions(driver, delta),
            ScenarioKind::StandingFinish
            | ScenarioKind::GroundFinish
            | ScenarioKind::AmmoHoldFailure => self.run_finish(driver, delta),
            ScenarioKind::Cancel(source) => self.run_cancellation(driver, delta, source),
            ScenarioKind::AmmoStartFailure => {
                Err("ammo start scenario unexpectedly reached Run".to_owned())
            }
        }
    }

    fn run_execution(
        &mut self,
        driver: &mut dyn ValidationDriver,
        delta: f32,
    ) -> Result<Flow, String> {
        let scenario = self.scenario();
        let snapshot = self.validated_snapshot(driver, delta)?;
        if !snapshot.sequence_active {
            return self.completed_execution(snapshot);
        }
        if snapshot.mode != Mode::Execution {
            return Err(format!("expected Execution actual={:?}", snapshot.mode));
        }
        if snapshot.waiting {
            let first_observation = self.observed_waiting_shot != Some(snapshot.next_shot);
            if first_observation {
                self.observed_waiting_shot = Some(snapshot.next_shot);
                if matches!(scenario.kind, ScenarioKind::AmmoShotFailure) {
                    driver.set_ammo(0)?;
                    self.forced_ammo = Some(0);
                }
                self.drive(driver, ValidationInput::default(), delta)?;
                return Ok(Flow::Continue);
            }
            if scenario.check_time_scale {
                let scale = self.validated_snapshot(driver, delta)?;
                self.check_time_scale(driver, &scale)?;
            }
            let before = snapshot.shots_fired;
            let after = self.drive(
                driver,
                ValidationInput {
                    fire: true,
                    ..ValidationInput::default()
                },
                delta,
            )?;
            if matches!(scenario.kind, ScenarioKind::AmmoShotFailure) {
                if after.sequence_active
                    || after.shots_fired != before
                    || !after.status.contains("Out of ammo")
                {
                    return Err(format!(
                        "expected waiting zero-ammo cleanup without shot actual=active={} shots={}..{} status={}",
                        after.sequence_active, before, after.shots_fired, after.status
                    ));
                }
                return Ok(Flow::Finish(
                    Outcome::Pass,
                    format!(
                        "expected=waiting ammo failure/no shot actual=shots={} status={}",
                        after.shots_fired, after.status
                    ),
                ));
            }
            if after.sequence_active && after.shots_fired == before {
                return Err(format!(
                    "expected accepted waiting shot request {} actual=shots_fired={before}; native outcome remains UNVERIFIED",
                    snapshot.next_shot
                ));
            }
        } else {
            self.observed_waiting_shot = None;
            self.drive(driver, ValidationInput::default(), delta)?;
        }
        Ok(Flow::Continue)
    }

    fn completed_execution(&mut self, snapshot: ValidationSnapshot) -> Result<Flow, String> {
        let scenario = self.scenario();
        if snapshot.status.contains("invocation failed") {
            return Err(format!(
                "native shot invocation failed actual={}",
                snapshot.status
            ));
        }
        if matches!(scenario.kind, ScenarioKind::AmmoShotFailure) {
            if snapshot.shots_fired == 0 && snapshot.status.contains("Out of ammo") {
                return Ok(Flow::Finish(
                    Outcome::Pass,
                    format!("expected=ammo cleanup/no shot actual={}", snapshot.status),
                ));
            }
        } else if snapshot.shots_fired == scenario.expected_shots
            && snapshot.status.contains("over, they live")
        {
            return Ok(Flow::Finish(
                Outcome::Unverified,
                self.shot_outcome_text("execution state machine and cleanup observed"),
            ));
        }
        Err(format!(
            "expected execution completion accepted_requests={} status=over, they live actual=shots={} status={}",
            scenario.expected_shots, snapshot.shots_fired, snapshot.status
        ))
    }

    fn run_throw_hold(
        &mut self,
        driver: &mut dyn ValidationDriver,
        delta: f32,
    ) -> Result<Flow, String> {
        let snapshot = self.validated_snapshot(driver, delta)?;
        match self.progress {
            0 => {
                if snapshot.mode == Mode::Hold {
                    if snapshot.ground {
                        return Err("expected standing Hold after Throw actual=ground".to_owned());
                    }
                    self.progress = 1;
                    return Ok(Flow::Continue);
                }
                self.drive(driver, ValidationInput::default(), delta)?;
            }
            1 => {
                let after = self.drive(driver, ValidationInput::default(), delta)?;
                if after.mode != Mode::Hold || after.ground {
                    return Err(format!(
                        "expected standing update_holding actual={:?} ground={}",
                        after.mode, after.ground
                    ));
                }
                if driver.snapshot().overlay {
                    return Err(
                        "expected overlay hidden during throw/hold scenario actual=visible"
                            .to_owned(),
                    );
                }
                self.progress = 2;
            }
            2 => {
                let after = self.drive(
                    driver,
                    ValidationInput {
                        release: true,
                        ..ValidationInput::default()
                    },
                    delta,
                )?;
                if after.sequence_active || !after.status.contains("let go") {
                    return Err(format!(
                        "expected release cleanup actual=active={} status={}",
                        after.sequence_active, after.status
                    ));
                }
                return Ok(Flow::Finish(
                    Outcome::Pass,
                    format!(
                        "expected=Throw/Hold/update_holding/release cleanup actual={}",
                        after.status
                    ),
                ));
            }
            _ => return Err("invalid throw/hold progress".to_owned()),
        }
        Ok(Flow::Continue)
    }

    fn run_ground_transitions(
        &mut self,
        driver: &mut dyn ValidationDriver,
        delta: f32,
    ) -> Result<Flow, String> {
        let snapshot = self.validated_snapshot(driver, delta)?;
        match self.progress {
            0 => {
                if snapshot.mode == Mode::Hold {
                    self.progress = 1;
                    return Ok(Flow::Continue);
                }
                self.drive(driver, ValidationInput::default(), delta)?;
            }
            1 => {
                let after = self.drive(
                    driver,
                    ValidationInput {
                        down: true,
                        ..ValidationInput::default()
                    },
                    delta,
                )?;
                if after.mode != Mode::Down || !after.ground {
                    return Err(format!(
                        "expected Hold->Down with persistent ground actual={:?} ground={}",
                        after.mode, after.ground
                    ));
                }
                self.progress = 2;
            }
            2 => {
                if snapshot.mode == Mode::Hold {
                    if !snapshot.ground {
                        return Err(
                            "expected completed Down to return to ground Hold actual=standing"
                                .to_owned(),
                        );
                    }
                    self.progress = 3;
                    return Ok(Flow::Continue);
                }
                self.drive(driver, ValidationInput::default(), delta)?;
            }
            3 => {
                let after = self.drive(driver, ValidationInput::default(), delta)?;
                if after.mode != Mode::Hold || !after.ground {
                    return Err(
                        "expected ground update_holding grid actual=standing Hold".to_owned()
                    );
                }
                self.progress = 4;
            }
            4 => {
                let after = self.drive(
                    driver,
                    ValidationInput {
                        down: true,
                        ..ValidationInput::default()
                    },
                    delta,
                )?;
                if after.mode != Mode::Up || !after.ground {
                    return Err(format!(
                        "expected ground Hold->Up actual={:?} ground={}",
                        after.mode, after.ground
                    ));
                }
                self.progress = 5;
            }
            5 => {
                if snapshot.mode == Mode::Hold {
                    if snapshot.ground {
                        return Err(
                            "expected completed Up to return to standing Hold actual=ground"
                                .to_owned(),
                        );
                    }
                    self.progress = 6;
                    return Ok(Flow::Continue);
                }
                self.drive(driver, ValidationInput::default(), delta)?;
            }
            6 => {
                let after = self.drive(
                    driver,
                    ValidationInput {
                        release: true,
                        ..ValidationInput::default()
                    },
                    delta,
                )?;
                if after.sequence_active {
                    return Err(
                        "expected ground transition release cleanup actual=active".to_owned()
                    );
                }
                return Ok(Flow::Finish(
                    Outcome::Pass,
                    "expected=Down/ground Hold/Up/standing Hold + cleanup actual=passed".to_owned(),
                ));
            }
            _ => return Err("invalid ground transition progress".to_owned()),
        }
        Ok(Flow::Continue)
    }

    fn run_finish(
        &mut self,
        driver: &mut dyn ValidationDriver,
        delta: f32,
    ) -> Result<Flow, String> {
        let scenario = self.scenario();
        let ground_finish = matches!(scenario.kind, ScenarioKind::GroundFinish);
        let snapshot = self.validated_snapshot(driver, delta)?;
        match self.progress {
            0 => {
                if snapshot.mode == Mode::Hold {
                    self.progress = if ground_finish { 1 } else { 3 };
                    return Ok(Flow::Continue);
                }
                self.drive(driver, ValidationInput::default(), delta)?;
            }
            1 => {
                let after = self.drive(
                    driver,
                    ValidationInput {
                        down: true,
                        ..ValidationInput::default()
                    },
                    delta,
                )?;
                if after.mode != Mode::Down || !after.ground {
                    return Err("expected Down before ground finish".to_owned());
                }
                self.progress = 2;
            }
            2 => {
                if snapshot.mode == Mode::Hold {
                    if !snapshot.ground {
                        return Err("expected ground Hold before ground finish".to_owned());
                    }
                    self.progress = 3;
                    return Ok(Flow::Continue);
                }
                self.drive(driver, ValidationInput::default(), delta)?;
            }
            3 => {
                if matches!(scenario.kind, ScenarioKind::AmmoHoldFailure) {
                    driver.set_ammo(0)?;
                    self.forced_ammo = Some(0);
                }
                let after = self.drive(
                    driver,
                    ValidationInput {
                        execute: true,
                        ..ValidationInput::default()
                    },
                    delta,
                )?;
                if matches!(scenario.kind, ScenarioKind::AmmoHoldFailure) {
                    if after.sequence_active
                        || after.shots_fired != 0
                        || !after.status.contains("Out of ammo")
                    {
                        return Err(format!(
                            "expected hold-finish ammo refusal actual=active={} shots={} status={}",
                            after.sequence_active, after.shots_fired, after.status
                        ));
                    }
                    return Ok(Flow::Finish(
                        Outcome::Pass,
                        format!(
                            "expected=hold finish zero-ammo cleanup/no shot actual={}",
                            after.status
                        ),
                    ));
                }
                let expected_mode = if ground_finish {
                    Mode::ExecuteG
                } else {
                    Mode::ExecuteS
                };
                if after.mode != expected_mode || after.ground != ground_finish {
                    return Err(format!(
                        "expected {expected_mode:?} ground={ground_finish} actual={:?} ground={}",
                        after.mode, after.ground
                    ));
                }
                self.progress = 4;
            }
            4 => {
                self.drive(driver, ValidationInput::default(), delta)?;
                let after = self.validated_snapshot(driver, delta)?;
                if !after.sequence_active {
                    if after.status.contains("invocation failed") {
                        return Err(format!(
                            "native shot invocation failed actual={}",
                            after.status
                        ));
                    }
                    if after.shots_fired == scenario.expected_shots && after.status.contains("done")
                    {
                        return Ok(Flow::Finish(
                            Outcome::Unverified,
                            self.shot_outcome_text(if ground_finish {
                                "ground finish state machine and cleanup observed"
                            } else {
                                "standing finish state machine and cleanup observed"
                            }),
                        ));
                    }
                    return Err(format!(
                        "expected finish cleanup accepted_requests={} actual=shots={} status={}",
                        scenario.expected_shots, after.shots_fired, after.status
                    ));
                }
            }
            _ => return Err("invalid finish progress".to_owned()),
        }
        Ok(Flow::Continue)
    }

    fn run_cancellation(
        &mut self,
        driver: &mut dyn ValidationDriver,
        delta: f32,
        source: CancellationSource,
    ) -> Result<Flow, String> {
        let snapshot = self.validated_snapshot(driver, delta)?;
        if self.progress == 0 {
            if snapshot.mode == Mode::Hold {
                self.progress = 1;
                return Ok(Flow::Continue);
            }
            self.drive(driver, ValidationInput::default(), delta)?;
            return Ok(Flow::Continue);
        }
        if source == CancellationSource::Pause {
            let after = self.drive(
                driver,
                ValidationInput {
                    pause: true,
                    release: true,
                    ..ValidationInput::default()
                },
                delta,
            )?;
            if !after.sequence_active || !after.paused {
                return Err(format!(
                    "expected pause edge to bar release input actual=active={} paused={} status={}",
                    after.sequence_active, after.paused, after.status
                ));
            }
        }
        Ok(Flow::Finish(
            Outcome::Skip,
            format!(
                "expected={} cancellation through outer Runtime::tick actual=not synthesized; live outer route requires runtime verification",
                source.name()
            ),
        ))
    }

    fn drive(
        &mut self,
        driver: &mut dyn ValidationDriver,
        input: ValidationInput,
        delta: f32,
    ) -> Result<ValidationSnapshot, String> {
        let expected = self.expectation();
        let before = self.validated_snapshot(driver, delta)?;
        let guard = driver.shot_guard(&expected, delta);
        let final_shot_observed = self.scenario().expected_shots > 0
            && before.next_shot >= self.scenario().expected_shots as u32;
        match guard.gate {
            ShotGate::Allow => {}
            // A lethal final shot may be independently observed dead while the
            // real state machine and delayed fallback are still finishing.
            // Death before the final accepted shot remains a hard failure.
            ShotGate::ActualDeath if final_shot_observed && !input.fire => {}
            ShotGate::ActualDeath => {
                return Err("actual target death with another shot pending".to_owned());
            }
            ShotGate::Cancel(reason) => {
                return Err(format!("shot guard cancelled native write: {reason}"));
            }
        }
        let expects_request = (before.mode == Mode::Execution && before.waiting && input.fire)
            || (matches!(before.mode, Mode::ExecuteS | Mode::ExecuteG) && guard.pending);
        driver.sequence_tick(input, delta)?;
        let after = self.validated_snapshot(driver, delta)?;
        if expects_request && after.sequence_active && after.shots_fired == before.shots_fired {
            return Err(format!(
                "expected accepted {} shot request actual=counter unchanged; outcome is not PASS",
                if guard.next_lethal {
                    "lethal"
                } else {
                    "non-lethal"
                }
            ));
        }
        if after.shots_fired < before.shots_fired || after.shots_fired > before.shots_fired + 1 {
            return Err(format!(
                "shot request counter regressed or jumped actual={}..{}",
                before.shots_fired, after.shots_fired
            ));
        }
        if after.shots_fired > before.shots_fired {
            self.shot_evidence.push(ShotEvidence {
                ammo_before: before.ammo,
                health_before: before.target_health,
                ammo_observed: false,
                damage_observed: false,
                death_observed: false,
            });
            self.observe_shot_evidence(&after);
        }
        if after.status.contains("invocation failed") {
            return Err(format!(
                "native shot invocation failed actual={}",
                after.status
            ));
        }
        if matches!(
            after.time_scale.result,
            Some(
                TimeScaleResult::ExternalChange
                    | TimeScaleResult::Invalid
                    | TimeScaleResult::WriteFailed
            )
        ) {
            return Err(format!(
                "expected cooperative time scale actual={:?}; newer/external value must be preserved",
                after.time_scale.result
            ));
        }
        let before_phase = (before.mode, before.waiting, before.next_shot, before.ground);
        let after_phase = (after.mode, after.waiting, after.next_shot, after.ground);
        if before_phase != after_phase {
            driver.log(ValidationLogLevel::Info, &format!("Gun Fu validation scenario={} expected=real phase transition actual={:?} waiting={} next_shot={} ground={} result=OBSERVED cleanup=pending", self.scenario().name, after.mode, after.waiting, after.next_shot, after.ground));
        }
        Ok(after)
    }

    fn observe_shot_evidence(&mut self, snapshot: &ValidationSnapshot) {
        let Some(evidence) = self.shot_evidence.last_mut() else {
            return;
        };
        if !evidence.ammo_observed {
            evidence.ammo_observed = matches!((evidence.ammo_before, snapshot.ammo), (Some(before), Some(after)) if after < before);
        }
        if !evidence.damage_observed {
            evidence.damage_observed = matches!((evidence.health_before, snapshot.target_health), (Some(before), Some(after)) if after < before);
        }
        if !evidence.death_observed {
            evidence.death_observed = snapshot.target_dead == Some(true);
        }
    }

    fn shot_outcome_text(&self, prefix: &str) -> String {
        let total = self.shot_evidence.len();
        let ammo = self
            .shot_evidence
            .iter()
            .filter(|evidence| evidence.ammo_observed)
            .count();
        let damage = self
            .shot_evidence
            .iter()
            .filter(|evidence| evidence.damage_observed || evidence.death_observed)
            .count();
        format!(
            "{prefix}; accepted_requests={total} independent_ammo_decreases={ammo} independent_damage_or_death={damage}/{total}; native shot/lethal attribution=UNVERIFIED (request counters are not outcomes)"
        )
    }

    fn check_time_scale(
        &mut self,
        driver: &mut dyn ValidationDriver,
        snapshot: &ValidationSnapshot,
    ) -> Result<(), String> {
        let scale = snapshot.time_scale;
        if !scale.active {
            if !self.time_scale_skip_logged {
                self.time_scale_skip_logged = true;
                driver.log(ValidationLogLevel::Warn, &format!("Gun Fu validation scenario={} expected=cooperative 0.35 waiting scale actual=inactive result=SKIP time-scale-only; execution continues", self.scenario().name));
            }
            return Ok(());
        }
        let expected = scale.baseline.map(|baseline| baseline * 0.35);
        let matches = match (expected, scale.last, scale.current) {
            (Some(expected), Some(actual), Some(current)) => {
                (expected - actual).abs() <= 0.0001 && (actual - current).abs() <= 0.0001
            }
            _ => false,
        };
        driver.log(if matches { ValidationLogLevel::Info } else { ValidationLogLevel::Warn }, &format!("Gun Fu validation scenario={} expected=waiting time scale {:?} actual=last:{:?} current:{:?} result={}", self.scenario().name, expected, scale.last, scale.current, if matches { "PASS" } else { "FAIL" }));
        if matches {
            Ok(())
        } else {
            Err(format!(
                "expected cooperative waiting time scale {expected:?} actual={:?}",
                scale.last
            ))
        }
    }

    fn begin_cleanup(
        &mut self,
        driver: &mut dyn ValidationDriver,
        outcome: Outcome,
        actual: String,
        external: Option<CancellationSource>,
    ) {
        if self.step == Step::Cleanup {
            if let Some(cleanup) = &mut self.cleanup {
                if cleanup.external.is_none() {
                    cleanup.external = external;
                    if external.is_some() && cleanup.outcome != Outcome::Fail {
                        cleanup.outcome = Outcome::Skip;
                    }
                }
                if outcome == Outcome::Fail {
                    cleanup.outcome = Outcome::Fail;
                }
            }
            return;
        }
        let scenario = self.scenario();
        let reason = match external {
            Some(source) => format!("validation {} cancellation: {}", source.name(), actual),
            None => format!("validation {}: {}", outcome.name(), scenario.name),
        };
        let mut identities = self.retired.clone();
        if let Some(dummy) = self.dummy {
            identities.push(dummy);
        }
        identities.extend(driver.tagged_dummies());
        if let Some(serial) = self.dummy_requested
            && !identities
                .iter()
                .any(|identity| identity.serial == Some(serial))
        {
            identities.push(DummyIdentity {
                handle: Handle::default(),
                serial: Some(serial),
            });
        }
        let mut pending_identities = Vec::new();
        for identity in identities {
            if !pending_identities.contains(&identity) {
                pending_identities.push(identity);
            }
        }
        self.cleanup = Some(CleanupState {
            outcome,
            actual,
            reason,
            external,
            sequence_cleanup_verified: false,
            restore_verified: false,
            pending_identities,
            delete_requested: Vec::new(),
            require_worker_timeout: !self.dummy_observed,
            quiet_ticks: 0,
            quiet_seconds: 0.0,
            ticks: 0,
            errors: Vec::new(),
            terminal_logged: false,
        });
        self.step = Step::Cleanup;
        driver.set_status(
            "Validation cleanup pending: restoration and observed dummy removal required",
        );
    }

    fn drive_cleanup(&mut self, driver: &mut dyn ValidationDriver, delta: f32) {
        let Some(saved) = self.saved else {
            self.active = false;
            return;
        };
        let mut errors = Vec::new();
        let complete = {
            let cleanup = self.cleanup.as_mut().expect("cleanup step has state");
            cleanup.ticks = cleanup.ticks.saturating_add(1);
            if !cleanup.sequence_cleanup_verified {
                match driver.cleanup(&cleanup.reason) {
                    Ok(()) => cleanup.sequence_cleanup_verified = true,
                    Err(error) => errors.push(format!("sequence cleanup: {error}")),
                }
            }
            if !cleanup.restore_verified {
                match driver.restore_state(&saved, self.preserve_disabled) {
                    Ok(()) => cleanup.restore_verified = true,
                    Err(error) => errors.push(format!("state restoration: {error}")),
                }
            }
            for identity in driver.tagged_dummies() {
                if !cleanup.pending_identities.contains(&identity) {
                    cleanup.pending_identities.push(identity);
                }
            }
            let mut pending = Vec::new();
            for identity in cleanup.pending_identities.drain(..) {
                let exists = if identity.handle.valid() {
                    driver.actor_exists(identity.handle)
                } else {
                    Some(false)
                };
                if exists.is_none() {
                    errors.push(format!("dummy existence unknown for {identity:?}"));
                }
                if let Some(serial) = identity.serial {
                    if !cleanup.delete_requested.contains(&serial) {
                        match driver.request_delete_dummy(serial) {
                            Ok(()) => cleanup.delete_requested.push(serial),
                            Err(error) => {
                                errors.push(format!("scoped delete serial={serial}: {error}"))
                            }
                        }
                    }
                } else if exists != Some(false) {
                    errors.push(format!(
                        "cannot scope cleanup for untagged identity={identity:?}"
                    ));
                }
                let delete_done = identity
                    .serial
                    .is_none_or(|serial| cleanup.delete_requested.contains(&serial));
                if exists == Some(false) && delete_done {
                    continue;
                }
                pending.push(identity);
            }
            cleanup.pending_identities = pending;
            if cleanup.sequence_cleanup_verified
                && cleanup.restore_verified
                && cleanup.pending_identities.is_empty()
            {
                cleanup.quiet_ticks = cleanup.quiet_ticks.saturating_add(1);
                if delta.is_finite() && delta > 0.0 {
                    cleanup.quiet_seconds += delta;
                }
            } else {
                cleanup.quiet_ticks = 0;
                cleanup.quiet_seconds = 0.0;
            }
            cleanup.errors = errors.clone();
            cleanup.sequence_cleanup_verified
                && cleanup.restore_verified
                && cleanup.pending_identities.is_empty()
                && cleanup.quiet_ticks >= CLEANUP_QUIESCENCE_TICKS
                && (!cleanup.require_worker_timeout
                    || cleanup.quiet_seconds >= WORKER_TIMEOUT_SECONDS)
        };
        if complete {
            let cleanup = self.cleanup.clone().expect("cleanup state retained");
            self.complete_cleanup(driver, cleanup.outcome, cleanup.actual, cleanup.external);
            return;
        }
        let ticks = self.cleanup.as_ref().map_or(0, |cleanup| cleanup.ticks);
        if ticks > MAX_CLEANUP_TICKS {
            if let Some(cleanup) = &mut self.cleanup {
                cleanup.outcome = Outcome::Fail;
                if !cleanup.terminal_logged {
                    cleanup.terminal_logged = true;
                    driver.log(ValidationLogLevel::Error, &format!("Gun Fu validation cleanup result=FAIL expected=restoration readback + observed scoped dummy removal actual=pending errors={}", errors.join("; ")));
                    driver.set_status("Validation FAIL: cleanup requires persistent retry; recovery state retained");
                }
            }
        } else if !errors.is_empty() && ticks == 1 {
            driver.log(
                ValidationLogLevel::Warn,
                &format!(
                    "Gun Fu validation cleanup retry scheduled errors={}",
                    errors.join("; ")
                ),
            );
        }
    }

    fn complete_cleanup(
        &mut self,
        driver: &mut dyn ValidationDriver,
        mut outcome: Outcome,
        mut actual: String,
        external: Option<CancellationSource>,
    ) {
        if outcome == Outcome::Pass
            && let Some(limit) = driver.restoration_limit()
        {
            outcome = Outcome::Unverified;
            actual.push_str(&format!("; restoration readback limit={limit}"));
        }
        let scenario = self.scenario().name;
        match outcome {
            Outcome::Pass => self.passed = self.passed.saturating_add(1),
            Outcome::Fail => self.failed = self.failed.saturating_add(1),
            Outcome::Skip => self.skipped = self.skipped.saturating_add(1),
            Outcome::Unverified => self.unverified = self.unverified.saturating_add(1),
        }
        if external.is_some() {
            self.cancelled = self.cancelled.saturating_add(1);
        }
        let level = match outcome {
            Outcome::Pass => ValidationLogLevel::Info,
            Outcome::Fail => ValidationLogLevel::Error,
            Outcome::Skip | Outcome::Unverified => ValidationLogLevel::Warn,
        };
        driver.log(level, &format!("Gun Fu validation scenario={scenario} expected={} actual={actual} result={} cleanup=restoration-readback+observed-removal", self.scenario().expectation(), outcome.name()));
        self.dummy = None;
        self.dummy_requested = None;
        self.retired.clear();
        self.shot_evidence.clear();
        self.cleanup = None;
        self.observed_waiting_shot = None;
        self.forced_ammo = None;
        self.last_ammo = None;
        if external.is_some() || outcome == Outcome::Fail {
            self.active = false;
            self.saved = None;
            driver.set_status(&format!(
                "Validation {}: {actual}",
                if external.is_some() {
                    "cancelled"
                } else {
                    "FAIL"
                }
            ));
            driver.log(ValidationLogLevel::Error, &format!("Gun Fu validation suite STOP passed={} failed={} skipped={} unverified={} cancelled={}", self.passed, self.failed, self.skipped, self.unverified, self.cancelled));
            return;
        }
        self.scenario_index = self.scenario_index.saturating_add(1);
        if self.scenario_index >= SCENARIOS.len() {
            self.active = false;
            self.saved = None;
            driver.set_status(&format!(
                "Validation finished: {} passed, {} unverified, {} skipped; not runtime acceptance",
                self.passed, self.unverified, self.skipped
            ));
            driver.log(ValidationLogLevel::Info, &format!("Gun Fu validation suite COMPLETE passed={} failed={} skipped={} unverified={} cancelled={}; no runtime/visual/native-shot success claimed", self.passed, self.failed, self.skipped, self.unverified, self.cancelled));
        } else {
            self.step = Step::Prepare;
            self.progress = 0;
            self.ticks = 0;
        }
    }
}

impl Scenario {
    fn expectation(&self) -> String {
        match self.kind {
            ScenarioKind::Execution(index) => format!(
                "clip {index} all {} accepted shot requests and cleanup; native outcome UNVERIFIED",
                self.expected_shots
            ),
            ScenarioKind::ThrowHold => {
                "throw, standing hold, overlay restore, release cleanup".to_owned()
            }
            ScenarioKind::GroundTransitions => {
                "persistent ground Down/Hold/Up transitions and cleanup".to_owned()
            }
            ScenarioKind::StandingFinish => {
                "standing finish accepted requests and cleanup; native outcome UNVERIFIED"
                    .to_owned()
            }
            ScenarioKind::GroundFinish => {
                "ground finish accepted requests and cleanup; native outcome UNVERIFIED".to_owned()
            }
            ScenarioKind::AmmoStartFailure => "zero-ammo start refusal".to_owned(),
            ScenarioKind::AmmoShotFailure => "waiting-shot ammo failure without firing".to_owned(),
            ScenarioKind::AmmoHoldFailure => "hold-finish ammo failure without firing".to_owned(),
            ScenarioKind::Cancel(source) => format!(
                "{} outer cancellation; synthetic route is SKIP",
                source.name()
            ),
        }
    }
}

/// Restores runner ownership before an unwind reaches the outer Runtime abort
/// path, which can then attempt real cleanup with saved state intact.
pub(crate) fn catch_runner_unwind<T>(
    mut runner: ValidationRunner,
    operation: impl FnOnce(&mut ValidationRunner) -> T,
) -> (ValidationRunner, Result<T, Box<dyn Any + Send>>) {
    let result = catch_unwind(AssertUnwindSafe(|| operation(&mut runner)));
    (runner, result)
}

#[cfg(test)]
mod tests;
