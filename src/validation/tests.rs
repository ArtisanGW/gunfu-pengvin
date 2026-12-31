use super::*;
use pengvin_mod::actions::{KeyChord, PadChord};
use pengvin_mod::input::{
    MOD_CTRL, MOD_SHIFT, PAD_LEFT_SHOULDER, PAD_RIGHT_SHOULDER, PAD_RIGHT_THUMB, PAD_VIEW,
};

fn handle(value: u64) -> Handle {
    Handle { lo: value, hi: 0 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShotBehavior {
    Normal,
    InvocationFailure,
    Unconfirmed,
}

#[derive(Clone, Copy, Debug)]
enum Mutation {
    Weapon,
    Ammo(i32),
    LoseTag,
    LoseSerial,
    DeleteTarget,
    ReuseTarget,
    Player,
    Transform,
    InvalidAlive,
    Dead,
    UnknownDeath,
}

#[derive(Clone, Copy, Debug)]
struct PendingSpawn {
    ticks: usize,
    serial: u32,
    handle: Handle,
    facing_away: bool,
}

#[derive(Clone, Copy, Debug)]
struct PendingDelete {
    ticks: usize,
    serial: u32,
    handle: Handle,
}

struct FakeDriver {
    initial: ValidationState,
    state: ValidationState,
    snapshot: ValidationSnapshot,
    active_start: Option<ValidationStart>,
    existing: Vec<Handle>,
    unknown_handles: Vec<Handle>,
    worker_owned: Vec<(u32, Handle)>,
    tagged: Vec<DummyIdentity>,
    dummy: Handle,
    dummy_serial: u32,
    orientation: i32,
    dead: bool,
    death_unknown: bool,
    target_valid: bool,
    target_health: i32,
    health_unknown: bool,
    player_valid: bool,
    external_time_scale: bool,
    shot_behavior: ShotBehavior,
    confirm_lethal: bool,
    lethal_stage: i32,
    lethal_timer: f32,
    phase_ticks: usize,
    inputs: Vec<ValidationInput>,
    fire_while_not_waiting: usize,
    fire_while_waiting: usize,
    total_shots: i32,
    fallback_native_calls: usize,
    lethal_cancellations: Vec<(i32, &'static str)>,
    time_scale_writes: Vec<f32>,
    calls: Vec<String>,
    logs: Vec<(ValidationLogLevel, String)>,
    spawn_delay: usize,
    delete_delay: usize,
    pending_spawn: Option<PendingSpawn>,
    pending_deletes: Vec<PendingDelete>,
    delete_failures: usize,
    transport_delete_failures: usize,
    restore_failures: usize,
    cleanup_failures: usize,
    transform_failures: usize,
    mutate_on_start: Option<Mutation>,
    mutate_before_shot: Option<Mutation>,
    restoration_limit: bool,
}

impl FakeDriver {
    fn new() -> Self {
        let player = handle(1);
        let initial = ValidationState {
            player,
            weapon: 7,
            ammo_type: 9,
            ammo: 5,
            preferred_clip: 3,
            overlay: true,
            slow_motion: false,
            enabled: true,
            position: Vec3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            heading: 0.25,
        };
        let snapshot = ValidationSnapshot {
            ammo: Some(initial.ammo),
            player,
            player_exists: Some(true),
            player_valid: true,
            weapon: initial.weapon,
            ammo_type: initial.ammo_type,
            time_scale: TimeScaleSnapshot {
                current: Some(1.0),
                ..TimeScaleSnapshot::default()
            },
            ..ValidationSnapshot::default()
        };
        Self {
            state: initial,
            initial,
            snapshot,
            active_start: None,
            existing: vec![player],
            unknown_handles: Vec::new(),
            worker_owned: Vec::new(),
            tagged: Vec::new(),
            dummy: Handle::default(),
            dummy_serial: 0,
            orientation: 0,
            dead: false,
            death_unknown: false,
            target_valid: true,
            target_health: 2000,
            health_unknown: false,
            player_valid: true,
            external_time_scale: false,
            shot_behavior: ShotBehavior::Normal,
            confirm_lethal: true,
            lethal_stage: 0,
            lethal_timer: 0.0,
            phase_ticks: 0,
            inputs: Vec::new(),
            fire_while_not_waiting: 0,
            fire_while_waiting: 0,
            total_shots: 0,
            fallback_native_calls: 0,
            lethal_cancellations: Vec::new(),
            time_scale_writes: Vec::new(),
            calls: Vec::new(),
            logs: Vec::new(),
            spawn_delay: 0,
            delete_delay: 0,
            pending_spawn: None,
            pending_deletes: Vec::new(),
            delete_failures: 0,
            transport_delete_failures: 0,
            restore_failures: 0,
            cleanup_failures: 0,
            transform_failures: 0,
            mutate_on_start: None,
            mutate_before_shot: None,
            restoration_limit: false,
        }
    }

    fn shot_count(&self) -> u32 {
        const COUNTS: [u32; 5] = [1, 1, 2, 1, 1];
        if self.snapshot.active_clip >= 0 {
            COUNTS[self.snapshot.active_clip as usize]
        } else {
            0
        }
    }

    fn next_lethal(&self) -> bool {
        match self.snapshot.mode {
            Mode::Execution => self.snapshot.active_clip != 2 || self.snapshot.next_shot != 0,
            Mode::ExecuteS | Mode::ExecuteG => self.snapshot.next_shot == 1,
            _ => false,
        }
    }

    fn selected_clip(&self, orientation: i32, ammo: i32) -> i32 {
        let index = self.state.preferred_clip as i32 - 1;
        if !(0..5).contains(&index) {
            return -1;
        }
        let expected_orientation = i32::from(index == 4);
        let required = [1, 1, 2, 1, 1][index as usize];
        if orientation == expected_orientation && ammo >= required {
            index
        } else {
            -1
        }
    }

    fn apply_mutation(&mut self, mutation: Mutation) {
        match mutation {
            Mutation::Weapon => self.state.weapon += 1,
            Mutation::Ammo(ammo) => self.state.ammo = ammo,
            Mutation::LoseTag => self.tagged.retain(|identity| identity.handle != self.dummy),
            Mutation::LoseSerial => {
                for identity in &mut self.tagged {
                    if identity.handle == self.dummy {
                        identity.serial = None;
                    }
                }
            }
            Mutation::DeleteTarget => {
                self.existing.retain(|actor| *actor != self.dummy);
            }
            Mutation::ReuseTarget => {
                for identity in &mut self.tagged {
                    if identity.handle == self.dummy {
                        identity.serial = identity.serial.map(|serial| serial + 1000);
                    }
                }
                self.dead = false;
                self.target_valid = true;
            }
            Mutation::Player => {
                self.state.player = handle(999);
                self.existing.push(handle(999));
            }
            Mutation::Transform => {
                self.state.position.x += 20.0;
                self.state.heading += 1.0;
            }
            Mutation::InvalidAlive => {
                self.target_valid = false;
                self.dead = false;
            }
            Mutation::Dead => {
                self.dead = true;
                self.target_valid = false;
                self.target_health = 0;
            }
            Mutation::UnknownDeath => self.death_unknown = true,
        }
    }

    fn refresh(&mut self) -> ValidationSnapshot {
        let player = self.state.player;
        let target = self.snapshot.target;
        let identity = self
            .tagged
            .iter()
            .find(|identity| identity.handle == target)
            .copied();
        let player_exists = if self.unknown_handles.contains(&player) {
            None
        } else {
            Some(self.existing.contains(&player))
        };
        let target_exists = if !target.valid() || self.unknown_handles.contains(&target) {
            None
        } else {
            Some(self.existing.contains(&target))
        };
        self.snapshot.ammo = Some(self.state.ammo);
        self.snapshot.player = player;
        self.snapshot.player_exists = player_exists;
        self.snapshot.player_valid = self.player_valid && player_exists == Some(true);
        self.snapshot.weapon = self.state.weapon;
        self.snapshot.ammo_type = self.state.ammo_type;
        self.snapshot.enabled = self.state.enabled;
        self.snapshot.overlay = self.state.overlay;
        self.snapshot.target_exists = target_exists;
        self.snapshot.target_serial = identity.and_then(|identity| identity.serial);
        self.snapshot.target_dead = if target.valid() && !self.death_unknown {
            Some(self.dead)
        } else {
            None
        };
        self.snapshot.target_valid = target_exists == Some(true)
            && !self.dead
            && self.target_valid
            && player_exists == Some(true);
        self.snapshot.target_health = if target.valid() && !self.health_unknown {
            Some(self.target_health)
        } else {
            None
        };
        self.snapshot.clone()
    }

    fn observation(&mut self) -> ShotObservation {
        let snapshot = self.refresh();
        let target_tagged = self
            .tagged
            .iter()
            .any(|identity| identity.handle == snapshot.target);
        ShotObservation {
            player: snapshot.player,
            player_valid: snapshot.player_valid,
            weapon: snapshot.weapon,
            ammo_type: snapshot.ammo_type,
            target: snapshot.target,
            target_exists: snapshot.target_exists,
            target_dead: snapshot.target_dead,
            target_valid: snapshot.target_valid,
            target_tagged,
            target_serial: snapshot.target_serial,
        }
    }

    fn current_gate(&mut self) -> ShotGate {
        let Some(expected) = self.active_start else {
            return ShotGate::Cancel("expected context is missing");
        };
        let context = expected.shot_context();
        evaluate_shot_gate(&context, self.observation())
    }

    fn start_context_valid(&mut self, expected: &ValidationStart) -> bool {
        let snapshot = self.refresh();
        snapshot.player == expected.saved.player
            && snapshot.player_valid
            && snapshot.weapon == expected.saved.weapon
            && snapshot.ammo_type == expected.saved.ammo_type
            && snapshot.ammo == Some(expected.ammo)
            && snapshot.target == expected.target
            && snapshot.target_exists == Some(true)
            && snapshot.target_dead == Some(false)
            && snapshot.target_valid
            && snapshot.target_serial == Some(expected.serial)
            && self
                .tagged
                .iter()
                .any(|identity| identity.handle == expected.target)
    }

    fn update_time_scale(&mut self) {
        if self.external_time_scale
            && self.snapshot.sequence_active
            && self.snapshot.mode == Mode::Execution
            && self.snapshot.waiting
        {
            self.snapshot.time_scale.active = false;
            self.snapshot.time_scale.result = Some(TimeScaleResult::ExternalChange);
            self.snapshot.time_scale.current = Some(0.8);
            return;
        }
        if !self.snapshot.time_scale.active {
            self.snapshot.time_scale.result = Some(TimeScaleResult::Inactive);
            return;
        }
        let factor = if self.snapshot.paused || self.snapshot.menu_open {
            0.0
        } else if self.snapshot.mode == Mode::Execution
            && self.snapshot.waiting
            && self.state.slow_motion
        {
            0.35
        } else {
            1.0
        };
        let desired = self.snapshot.time_scale.baseline.unwrap_or(1.0) * factor;
        if self.snapshot.time_scale.current != Some(desired) {
            self.time_scale_writes.push(desired);
            self.snapshot.time_scale.current = Some(desired);
            self.snapshot.time_scale.result = Some(TimeScaleResult::Written);
        } else {
            self.snapshot.time_scale.result = Some(TimeScaleResult::Unchanged);
        }
        self.snapshot.time_scale.last = Some(desired);
    }

    fn cleanup_impl(&mut self, reason: &str) {
        self.calls.push(format!("cleanup:{reason}"));
        if self.snapshot.time_scale.active {
            let baseline = self.snapshot.time_scale.baseline.unwrap_or(1.0);
            if self.snapshot.time_scale.current != Some(baseline) {
                self.time_scale_writes.push(baseline);
                self.snapshot.time_scale.current = Some(baseline);
            }
            self.snapshot.time_scale.result = Some(TimeScaleResult::Unchanged);
        }
        self.snapshot.time_scale.active = false;
        self.snapshot.time_scale.baseline = None;
        self.snapshot.time_scale.last = None;
        self.snapshot.sequence_active = false;
        self.snapshot.mode = Mode::Idle;
        self.snapshot.active_clip = -1;
        self.snapshot.waiting = false;
        self.snapshot.ground = false;
        self.snapshot.paused = false;
        self.snapshot.target = Handle::default();
        self.snapshot.lethal_pending = false;
        self.snapshot.status = reason.to_owned();
        self.active_start = None;
        self.lethal_stage = 0;
        self.lethal_timer = 0.0;
        self.phase_ticks = 0;
    }

    fn fire_one(&mut self, lethal: bool) {
        if let Some(mutation) = self.mutate_before_shot.take() {
            self.apply_mutation(mutation);
        }
        if self.current_gate() != ShotGate::Allow {
            if lethal {
                self.lethal_cancellations
                    .push((self.lethal_stage, "initial shot gate"));
            }
            self.cleanup_impl("Shot cancelled: context changed");
            return;
        }
        if self.shot_behavior == ShotBehavior::InvocationFailure {
            self.cleanup_impl("Shot native invocation failed: shoot_trigger");
            return;
        }
        self.total_shots += 1;
        self.snapshot.shots_fired += 1;
        self.snapshot.next_shot = self.snapshot.next_shot.saturating_add(1);
        if self.shot_behavior != ShotBehavior::Unconfirmed {
            self.state.ammo -= 1;
            if lethal {
                self.target_health = 60;
                self.snapshot.lethal_pending = true;
                self.lethal_stage = 0;
                self.lethal_timer = 0.0;
            } else {
                self.target_health -= 10;
            }
        }
        self.calls.push(format!("fire:{lethal}"));
    }

    fn update_fallback(&mut self, delta: f32) {
        if !self.snapshot.lethal_pending {
            return;
        }
        let stage = self.lethal_stage;
        let gate = self.current_gate();
        let action = match lethal_stage_action(stage, self.lethal_timer, delta, gate) {
            Ok(action) => action,
            Err(reason) => {
                self.lethal_cancellations.push((stage, reason));
                self.cleanup_impl("Lethal fallback cancelled: context changed");
                return;
            }
        };
        match action {
            LethalAction::Clear => {
                self.snapshot.lethal_pending = false;
                self.lethal_stage = 0;
                self.lethal_timer = 0.0;
            }
            LethalAction::Wait => self.lethal_timer += delta,
            LethalAction::ShootBullet | LethalAction::Damage | LethalAction::SetHealth => {
                if self.current_gate() != ShotGate::Allow {
                    self.lethal_cancellations
                        .push((stage, "delayed write gate"));
                    self.cleanup_impl("Lethal fallback cancelled: delayed context changed");
                    return;
                }
                if self.shot_behavior == ShotBehavior::InvocationFailure {
                    self.cleanup_impl("Lethal native invocation failed: fallback");
                    return;
                }
                self.fallback_native_calls += 1;
                match action {
                    LethalAction::ShootBullet => self.lethal_stage = 1,
                    LethalAction::Damage => {
                        self.lethal_stage = 2;
                        self.target_health -= 5000;
                    }
                    LethalAction::SetHealth => {
                        self.lethal_stage = 3;
                        self.target_health = 0;
                        self.dead = self.confirm_lethal;
                        self.target_valid = !self.dead;
                    }
                    LethalAction::Wait | LethalAction::Clear => unreachable!(),
                }
                self.lethal_timer = 0.0;
            }
        }
    }

    fn worker_tick(&mut self) {
        let pending_handle = self.pending_spawn.map(|pending| pending.handle);
        self.worker_owned.retain(|(_, handle)| {
            Some(*handle) == pending_handle || self.existing.contains(handle)
        });
        self.tagged
            .retain(|identity| self.existing.contains(&identity.handle));
        if let Some(pending) = &mut self.pending_spawn {
            pending.ticks = pending.ticks.saturating_sub(1);
            if pending.ticks == 0 {
                let pending = self.pending_spawn.take().unwrap();
                if let Some(old) = self.tagged.first().map(|identity| identity.handle) {
                    self.existing.retain(|actor| *actor != old);
                    self.worker_owned.retain(|(_, handle)| *handle != old);
                }
                self.tagged.clear();
                self.dummy = pending.handle;
                self.existing.push(pending.handle);
                self.tagged.push(DummyIdentity {
                    handle: pending.handle,
                    serial: Some(pending.serial),
                });
                self.orientation = i32::from(pending.facing_away);
                self.dead = false;
                self.death_unknown = false;
                self.target_valid = true;
                self.target_health = 2000;
                self.health_unknown = false;
                for delete in &mut self.pending_deletes {
                    if !delete.handle.valid() && delete.serial == pending.serial {
                        delete.handle = pending.handle;
                        delete.ticks = self.delete_delay;
                    }
                }
            }
        }
        let mut index = 0;
        while index < self.pending_deletes.len() {
            let mut remove = false;
            {
                let pending = &mut self.pending_deletes[index];
                pending.ticks = pending.ticks.saturating_sub(1);
                if pending.ticks == 0 {
                    if self.delete_failures > 0 {
                        self.delete_failures -= 1;
                        pending.ticks = self.delete_delay;
                    } else {
                        let owned = self.worker_owned.iter().any(|(serial, handle)| {
                            *serial == pending.serial && *handle == pending.handle
                        });
                        if owned {
                            let exists = self.existing.contains(&pending.handle);
                            let identity_matches = self.tagged.iter().any(|identity| {
                                identity.handle == pending.handle
                                    && identity.serial == Some(pending.serial)
                            });
                            if !exists || identity_matches {
                                self.existing.retain(|actor| *actor != pending.handle);
                                self.tagged
                                    .retain(|identity| identity.handle != pending.handle);
                                self.worker_owned
                                    .retain(|(serial, _)| *serial != pending.serial);
                                remove = true;
                            } else {
                                // Match the worker's fail-closed active-handle
                                // path: retain and retry, never delete a reuse.
                                pending.ticks = self.delete_delay;
                            }
                        } else {
                            // An unscoped handle is only a cancellation marker
                            // while its tracked spawn is still unresolved.
                            // Keep it so a late arrival remains worker-owned.
                            remove = !self.pending_spawn.is_some_and(|spawn| {
                                spawn.serial == pending.serial && !pending.handle.valid()
                            });
                        }
                    }
                }
            }
            if remove {
                self.pending_deletes.remove(index);
            } else {
                index += 1;
            }
        }
    }

    fn run_suite(&mut self) -> ValidationRunner {
        let mut runner = ValidationRunner::default();
        runner.start(self);
        for _ in 0..50_000 {
            if !runner.active() {
                break;
            }
            self.worker_tick();
            runner.tick(self, 1.0 / 30.0);
        }
        runner
    }

    fn drive_cleanup_to_end(&mut self, runner: &mut ValidationRunner, limit: usize) {
        for _ in 0..limit {
            if !runner.active() {
                break;
            }
            self.worker_tick();
            runner.tick(self, 0.1);
        }
    }
}

impl ValidationDriver for FakeDriver {
    fn snapshot(&mut self) -> ValidationSnapshot {
        self.refresh()
    }

    fn log(&mut self, level: ValidationLogLevel, text: &str) {
        self.logs.push((level, text.to_owned()));
    }

    fn set_status(&mut self, text: &str) {
        self.snapshot.status = text.to_owned();
    }

    fn capture_state(&mut self) -> Result<ValidationState, String> {
        if !self.player_valid
            || !self.existing.contains(&self.state.player)
            || self.state.weapon == 0
            || self.state.ammo_type == 0
            || self.state.ammo < 0
            || !self.state.position.x.is_finite()
            || !self.state.position.y.is_finite()
            || !self.state.position.z.is_finite()
            || !self.state.heading.is_finite()
        {
            return Err("fake capture state is not finite/readable/ready".to_owned());
        }
        Ok(self.state)
    }

    fn restore_state(
        &mut self,
        state: &ValidationState,
        preserve_disabled: bool,
    ) -> Result<(), String> {
        self.calls.push("restore".to_owned());
        if self.restore_failures > 0 {
            self.restore_failures -= 1;
            return Err("injected restore invocation failure".to_owned());
        }
        let enabled = if preserve_disabled {
            false
        } else {
            state.enabled
        };
        self.state.preferred_clip = state.preferred_clip;
        self.state.overlay = state.overlay;
        self.state.slow_motion = state.slow_motion;
        self.state.enabled = enabled;
        let mut errors = Vec::new();
        if self.state.player != state.player || !self.existing.contains(&state.player) {
            errors.push("player changed; native restoration unavailable".to_owned());
        } else {
            if self.state.weapon != state.weapon || self.state.ammo_type != state.ammo_type {
                errors
                    .push("loadout changed and no supported weapon-restore path exists".to_owned());
            } else {
                self.state.ammo = state.ammo;
                if self.state.ammo != state.ammo {
                    errors.push("ammo readback differed".to_owned());
                }
            }
            if self.transform_failures > 0 {
                self.transform_failures -= 1;
                self.state.position.x += 50.0;
                errors.push("injected transform readback failure".to_owned());
            } else {
                self.state.position = state.position;
                self.state.heading = state.heading;
                if self.state.position.x != state.position.x
                    || self.state.position.y != state.position.y
                    || self.state.position.z != state.position.z
                    || self.state.heading != state.heading
                {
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
        self.calls.push("configure".to_owned());
        if self.state.player != expected.player
            || !self.existing.contains(&expected.player)
            || self.state.weapon != expected.weapon
            || self.state.ammo_type != expected.ammo_type
        {
            return Err("loadout changed before scenario configuration".to_owned());
        }
        if ammo < 0 {
            return Err("negative ammo is not restorable".to_owned());
        }
        self.state.enabled = enabled;
        self.state.preferred_clip = preferred_clip;
        self.state.overlay = overlay;
        self.state.slow_motion = slow_motion;
        self.state.ammo = ammo;
        Ok(())
    }

    fn set_ammo(&mut self, ammo: i32) -> Result<(), String> {
        if ammo < 0 {
            return Err("negative ammo".to_owned());
        }
        self.state.ammo = ammo;
        self.calls.push(format!("ammo:{ammo}"));
        Ok(())
    }

    fn tagged_dummies(&mut self) -> Vec<DummyIdentity> {
        self.tagged
            .iter()
            .copied()
            .filter(|identity| self.existing.contains(&identity.handle))
            .collect()
    }

    fn actor_exists(&mut self, actor: Handle) -> Option<bool> {
        if !actor.valid() || self.unknown_handles.contains(&actor) {
            None
        } else {
            Some(self.existing.contains(&actor))
        }
    }

    fn request_dummy(&mut self, facing_away: bool) -> Result<u32, String> {
        if self.pending_spawn.is_some() {
            return Err("a dummy spawn is already pending".to_owned());
        }
        self.dummy_serial = self
            .dummy_serial
            .checked_add(1)
            .expect("fake serial exhausted");
        let serial = self.dummy_serial;
        let handle = handle(100 + u64::from(serial));
        self.pending_spawn = Some(PendingSpawn {
            ticks: self.spawn_delay,
            serial,
            handle,
            facing_away,
        });
        self.worker_owned.push((serial, handle));
        self.calls.push(format!("spawn:{serial}"));
        Ok(serial)
    }

    fn request_delete_dummy(&mut self, serial: u32) -> Result<(), String> {
        self.calls.push(format!("delete:{serial}"));
        if serial == 0 {
            return Err("zero serial is not scopeable".to_owned());
        }
        if self.transport_delete_failures > 0 {
            self.transport_delete_failures -= 1;
            return Err("injected delete transport failure".to_owned());
        }
        let handle = self
            .worker_owned
            .iter()
            .find(|(owned_serial, handle)| {
                *owned_serial == serial && self.existing.contains(handle)
            })
            .map_or_else(Handle::default, |(_, handle)| *handle);
        self.pending_deletes.push(PendingDelete {
            ticks: self.delete_delay,
            serial,
            handle,
        });
        Ok(())
    }

    fn target_live(&mut self, target: Handle) -> bool {
        self.existing.contains(&target)
            && !self.dead
            && self.target_valid
            && self.player_valid
            && self.existing.contains(&self.state.player)
    }

    fn orientation(&mut self, target: Handle) -> i32 {
        if target == self.dummy {
            self.orientation
        } else {
            -1
        }
    }

    fn try_start(
        &mut self,
        expected: &ValidationStart,
        throw_mode: bool,
    ) -> Result<StartOutcome, String> {
        self.calls.push("try_start".to_owned());
        self.snapshot.target = expected.target;
        if !self.start_context_valid(expected) {
            return Err("start context changed before actor mutation".to_owned());
        }
        if expected.ammo <= 0 {
            self.snapshot.status = "No ammo. Gun Fu lets them go".to_owned();
            return Ok(StartOutcome::Refused);
        }
        let selected = if throw_mode {
            -1
        } else {
            self.selected_clip(self.orientation, expected.ammo)
        };
        if selected != expected.expected_clip {
            self.snapshot.status = format!("clip selection changed: {selected}");
            return Ok(StartOutcome::Refused);
        }
        if let Some(mutation) = self.mutate_on_start.take() {
            self.apply_mutation(mutation);
        }
        if !self.start_context_valid(expected) {
            return Err("start context changed during actor mutation".to_owned());
        }
        let selected = if throw_mode {
            -1
        } else {
            self.selected_clip(self.orientation, expected.ammo)
        };
        if selected != expected.expected_clip {
            return Err("clip selection changed during start".to_owned());
        }
        self.active_start = Some(*expected);
        self.snapshot.sequence_active = true;
        self.snapshot.mode = if throw_mode {
            Mode::Throw
        } else {
            Mode::Execution
        };
        self.snapshot.active_clip = selected;
        self.snapshot.waiting = false;
        self.snapshot.next_shot = 0;
        self.snapshot.shots_fired = 0;
        self.snapshot.ground = false;
        self.snapshot.paused = false;
        self.snapshot.lethal_pending = false;
        self.snapshot.target = expected.target;
        self.snapshot.status = "started".to_owned();
        self.snapshot.time_scale.active = true;
        self.snapshot.time_scale.baseline = Some(self.snapshot.time_scale.current.unwrap_or(1.0));
        self.snapshot.time_scale.last = self.snapshot.time_scale.baseline;
        self.snapshot.time_scale.result = Some(TimeScaleResult::Unchanged);
        self.lethal_stage = 0;
        self.lethal_timer = 0.0;
        self.phase_ticks = 0;
        self.dead = false;
        self.death_unknown = false;
        self.target_valid = true;
        self.target_health = 2000;
        self.health_unknown = false;
        Ok(StartOutcome::Started)
    }

    fn shot_guard(&mut self, expected: &ValidationStart, _delta: f32) -> ShotGuard {
        let gate = evaluate_shot_gate(&expected.shot_context(), self.observation());
        let (pending, next_lethal) = match self.snapshot.mode {
            Mode::Execution if self.snapshot.waiting => (
                self.snapshot.next_shot < self.shot_count(),
                self.next_lethal(),
            ),
            Mode::ExecuteS | Mode::ExecuteG => (
                self.phase_ticks >= 2 && self.snapshot.next_shot < 2,
                self.next_lethal(),
            ),
            _ => (false, false),
        };
        ShotGuard {
            gate,
            pending,
            next_lethal,
            fallback_pending: self.snapshot.lethal_pending,
        }
    }

    fn sequence_tick(&mut self, input: ValidationInput, delta: f32) -> Result<(), String> {
        self.inputs.push(input);
        self.refresh();
        if !self.snapshot.sequence_active {
            return Ok(());
        }
        if input.pause {
            self.snapshot.paused = !self.snapshot.paused;
            self.update_time_scale();
            return Ok(());
        }
        if self.snapshot.paused {
            self.update_time_scale();
            return Ok(());
        }
        if input.release {
            self.cleanup_impl("release: let go");
            return Ok(());
        }
        if input.fire && !(self.snapshot.mode == Mode::Execution && self.snapshot.waiting) {
            self.fire_while_not_waiting += 1;
        }
        match self.snapshot.mode {
            Mode::Idle => {}
            Mode::Throw => {
                self.snapshot.mode = Mode::Hold;
                self.phase_ticks = 0;
            }
            Mode::Hold => {
                if input.execute || input.accept {
                    if self.state.ammo <= 0 {
                        self.cleanup_impl("Out of ammo. Gun Fu lets them go");
                    } else {
                        self.snapshot.mode = if self.snapshot.ground {
                            Mode::ExecuteG
                        } else {
                            Mode::ExecuteS
                        };
                        self.snapshot.next_shot = 0;
                        self.snapshot.shots_fired = 0;
                        self.phase_ticks = 0;
                    }
                } else if input.down || input.throw_pressed {
                    self.snapshot.mode = if self.snapshot.ground {
                        Mode::Up
                    } else {
                        Mode::Down
                    };
                    self.snapshot.ground = true;
                    self.phase_ticks = 0;
                }
            }
            Mode::Down => {
                self.snapshot.mode = Mode::Hold;
                self.snapshot.ground = true;
                self.phase_ticks = 0;
            }
            Mode::Up => {
                self.snapshot.mode = Mode::Hold;
                self.snapshot.ground = false;
                self.phase_ticks = 0;
            }
            Mode::Execution => {
                if self.snapshot.waiting {
                    if input.fire {
                        self.fire_while_waiting += 1;
                        if self.state.ammo <= 0 {
                            self.cleanup_impl("Out of ammo. Gun Fu lets them go");
                        } else {
                            let lethal = self.next_lethal();
                            self.fire_one(lethal);
                            self.snapshot.waiting = false;
                            self.phase_ticks = 0;
                        }
                    }
                } else {
                    self.phase_ticks += 1;
                    if self.snapshot.next_shot >= self.shot_count() {
                        if !self.snapshot.lethal_pending && self.phase_ticks >= 3 {
                            self.cleanup_impl("over, they live");
                        }
                    } else if self.phase_ticks >= 2 {
                        self.snapshot.waiting = true;
                        self.phase_ticks = 0;
                    }
                }
            }
            Mode::ExecuteS | Mode::ExecuteG => {
                self.phase_ticks += 1;
                if self.snapshot.next_shot < 2 && self.phase_ticks >= 2 {
                    if self.state.ammo <= 0 {
                        self.cleanup_impl("Out of ammo. Gun Fu lets them go");
                    } else {
                        let lethal = self.next_lethal();
                        self.fire_one(lethal);
                        self.phase_ticks = 0;
                    }
                } else if self.snapshot.next_shot >= 2
                    && !self.snapshot.lethal_pending
                    && self.phase_ticks >= 3
                {
                    self.cleanup_impl("finish done");
                }
            }
        }
        if self.snapshot.sequence_active {
            self.update_time_scale();
            self.update_fallback(delta);
        }
        self.refresh();
        Ok(())
    }

    fn cleanup(&mut self, reason: &str) -> Result<(), String> {
        self.calls.push(format!("cleanup_call:{reason}"));
        if self.cleanup_failures > 0 {
            self.cleanup_failures -= 1;
            return Err("injected sequence cleanup failure".to_owned());
        }
        self.cleanup_impl(reason);
        Ok(())
    }

    fn restoration_limit(&mut self) -> Option<String> {
        self.restoration_limit
            .then(|| "fake native flag readback unavailable".to_owned())
    }
}

fn log_text(fake: &FakeDriver) -> String {
    fake.logs
        .iter()
        .map(|(level, text)| format!("{level:?}: {text}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn complete_fake_suite_drives_real_runner_without_claiming_native_success() {
    let mut fake = FakeDriver::new();
    let runner = fake.run_suite();
    assert!(!runner.active(), "runner stalled\n{}", log_text(&fake));
    assert_eq!(runner.passed, 5, "{}", log_text(&fake));
    assert_eq!(runner.unverified, 7, "{}", log_text(&fake));
    assert_eq!(runner.skipped, 4, "{}", log_text(&fake));
    assert_eq!(runner.failed, 0, "{}", log_text(&fake));
    assert_eq!(fake.total_shots, 10);
    assert_eq!(fake.dummy_serial, SCENARIOS.len() as u32);
    assert_eq!(fake.state.ammo, fake.initial.ammo);
    assert_eq!(fake.state.position.x, fake.initial.position.x);
    assert_eq!(fake.state.position.y, fake.initial.position.y);
    assert_eq!(fake.state.position.z, fake.initial.position.z);
    assert_eq!(fake.state.heading, fake.initial.heading);
    assert!(fake.existing.contains(&fake.initial.player));
    assert!(!fake.existing.contains(&fake.dummy));
    assert!(fake.tagged.is_empty());
    assert!(fake.pending_deletes.is_empty());
    assert!(!fake.logs.iter().any(|(_, text)| {
        text.contains("cleanup=restoration-readback+observed-removal")
            && (text.contains("scenario=execution") || text.contains("scenario=finish"))
            && text.contains("result=PASS")
    }));
}

#[test]
fn lethal_thresholds_and_death_are_explicit() {
    assert_eq!(
        lethal_stage_action(0, 0.0, 0.44, ShotGate::Allow),
        Ok(LethalAction::Wait)
    );
    assert_eq!(
        lethal_stage_action(0, 0.0, 0.45, ShotGate::Allow),
        Ok(LethalAction::ShootBullet)
    );
    assert_eq!(
        lethal_stage_action(1, 0.0, 0.35, ShotGate::Allow),
        Ok(LethalAction::Damage)
    );
    assert_eq!(
        lethal_stage_action(2, 0.0, 0.20, ShotGate::Allow),
        Ok(LethalAction::SetHealth)
    );
    assert_eq!(
        lethal_stage_action(3, 10.0, 10.0, ShotGate::Allow),
        Ok(LethalAction::Wait)
    );
    assert_eq!(
        lethal_stage_action(3, 0.0, 0.1, ShotGate::ActualDeath),
        Ok(LethalAction::Clear)
    );
    assert!(lethal_stage_action(0, 0.0, 1.0, ShotGate::Cancel("changed")).is_err());
    assert!(lethal_stage_action(4, 0.0, 1.0, ShotGate::Allow).is_err());
}

fn started_runner(fake: &mut FakeDriver) -> ValidationRunner {
    let mut runner = ValidationRunner::default();
    runner.start(fake);
    for _ in 0..100 {
        fake.worker_tick();
        runner.tick(fake, 1.0 / 30.0);
        if runner.step == Step::Run && fake.snapshot.sequence_active {
            return runner;
        }
        if !runner.active() {
            break;
        }
    }
    panic!("fake scenario did not start\n{}", log_text(fake));
}

fn drive_until_shot(fake: &mut FakeDriver, runner: &mut ValidationRunner) {
    for _ in 0..200 {
        if fake.total_shots > 0 || !runner.active() {
            return;
        }
        fake.worker_tick();
        runner.tick(fake, 1.0 / 30.0);
    }
    panic!("fake scenario did not shoot\n{}", log_text(fake));
}

fn drive_until_stage(fake: &mut FakeDriver, runner: &mut ValidationRunner, stage: i32) {
    drive_until_shot(fake, runner);
    for _ in 0..200 {
        if fake.lethal_stage == stage || !runner.active() {
            return;
        }
        fake.worker_tick();
        runner.tick(fake, 1.0 / 30.0);
    }
    panic!(
        "fake scenario did not reach lethal stage {stage}\n{}",
        log_text(fake)
    );
}

fn valid_observation(context: &ShotContext) -> ShotObservation {
    ShotObservation {
        player: context.player,
        player_valid: true,
        weapon: context.weapon,
        ammo_type: context.ammo_type,
        target: context.target,
        target_exists: Some(true),
        target_dead: Some(false),
        target_valid: true,
        target_tagged: true,
        target_serial: context.serial,
    }
}

#[test]
fn shot_gate_fail_closed_for_identity_loadout_and_observation_changes() {
    let context = ShotContext {
        player: handle(1),
        target: handle(2),
        weapon: 7,
        ammo_type: 9,
        serial: Some(44),
    };
    assert_eq!(
        evaluate_shot_gate(&context, valid_observation(&context)),
        ShotGate::Allow
    );
    let mut actual = valid_observation(&context);
    actual.player = handle(9);
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel("player identity/readiness changed")
    ));
    actual = valid_observation(&context);
    actual.player_valid = false;
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel("player identity/readiness changed")
    ));
    actual = valid_observation(&context);
    actual.weapon += 1;
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel("player loadout changed")
    ));
    actual = valid_observation(&context);
    actual.ammo_type += 1;
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel("player loadout changed")
    ));
    actual = valid_observation(&context);
    actual.target = handle(3);
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel("target handle changed")
    ));
    for exists in [Some(false), None] {
        actual = valid_observation(&context);
        actual.target_exists = exists;
        assert!(matches!(
            evaluate_shot_gate(&context, actual),
            ShotGate::Cancel(_)
        ));
    }
    actual = valid_observation(&context);
    actual.target_tagged = false;
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel(_)
    ));
    for serial in [None, Some(45)] {
        actual = valid_observation(&context);
        actual.target_serial = serial;
        assert!(matches!(
            evaluate_shot_gate(&context, actual),
            ShotGate::Cancel(_)
        ));
    }
    actual = valid_observation(&context);
    actual.target_dead = None;
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel("target death state is unknown")
    ));
    actual = valid_observation(&context);
    actual.target_valid = false;
    assert!(matches!(
        evaluate_shot_gate(&context, actual),
        ShotGate::Cancel("target is invalid but still alive")
    ));
    actual = valid_observation(&context);
    actual.target_dead = Some(true);
    actual.target_valid = false;
    assert_eq!(evaluate_shot_gate(&context, actual), ShotGate::ActualDeath);
}

#[test]
fn keyboard_chord_preserves_plain_t_and_consumes_through_release() {
    let shift_t = KeyChord::new(VALIDATION_KEY, MOD_SHIFT);
    let mut router = ChordRouter::default();
    let plain = ChordSample {
        t_down: true,
        modifiers: 0,
        buttons: 0,
    };
    let routing = router.update(plain, shift_t, PadChord::UNBOUND);
    assert!(routing.throw_pressed, "plain T must remain Throw");
    assert!(!routing.suppress_keyboard);
    router.update(ChordSample::default(), shift_t, PadChord::UNBOUND);
    router.update(
        ChordSample {
            t_down: false,
            modifiers: MOD_SHIFT,
            buttons: 0,
        },
        shift_t,
        PadChord::UNBOUND,
    );
    let routing = router.update(
        ChordSample {
            t_down: true,
            modifiers: MOD_SHIFT,
            buttons: 0,
        },
        shift_t,
        PadChord::UNBOUND,
    );
    assert!(!routing.throw_pressed);
    assert!(routing.suppress_keyboard);
    let routing = router.update(
        ChordSample {
            t_down: true,
            modifiers: MOD_SHIFT,
            buttons: 0,
        },
        shift_t,
        PadChord::UNBOUND,
    );
    assert!(routing.suppress_keyboard, "held chord stays consumed");
    assert!(!routing.throw_pressed);
    let routing = router.update(
        ChordSample {
            t_down: false,
            modifiers: MOD_SHIFT,
            buttons: 0,
        },
        shift_t,
        PadChord::UNBOUND,
    );
    assert!(
        routing.suppress_keyboard,
        "T release remains consumed while Shift is held"
    );
    let routing = router.update(ChordSample::default(), shift_t, PadChord::UNBOUND);
    assert!(
        routing.suppress_keyboard,
        "final modifier release tick is consumed"
    );
    let routing = router.update(ChordSample::default(), shift_t, PadChord::UNBOUND);
    assert!(!routing.suppress_keyboard);
    let routing = router.update(plain, shift_t, PadChord::UNBOUND);
    assert!(
        routing.throw_pressed,
        "plain T works again after chord release"
    );

    let mut router = ChordRouter::default();
    let routing = router.update(
        ChordSample {
            t_down: true,
            modifiers: MOD_SHIFT | MOD_CTRL,
            buttons: 0,
        },
        shift_t,
        PadChord::UNBOUND,
    );
    assert!(
        !routing.suppress_keyboard,
        "extra modifiers do not match the live chord"
    );
    assert!(!routing.throw_pressed);
}

#[test]
fn keyboard_rebind_and_unbind_clear_stale_latches() {
    let shift_t = KeyChord::new(VALIDATION_KEY, MOD_SHIFT);
    let ctrl_t = KeyChord::new(VALIDATION_KEY, MOD_CTRL);
    let held_shift_t = ChordSample {
        t_down: true,
        modifiers: MOD_SHIFT,
        buttons: 0,
    };
    let mut router = ChordRouter::default();
    assert!(
        router
            .update(held_shift_t, shift_t, PadChord::UNBOUND)
            .suppress_keyboard
    );
    let routing = router.update(held_shift_t, ctrl_t, PadChord::UNBOUND);
    assert!(
        !routing.suppress_keyboard,
        "a different live T chord inherited the old latch"
    );
    let routing = router.update(held_shift_t, KeyChord::UNBOUND, PadChord::UNBOUND);
    assert!(!routing.suppress_keyboard);
    let routing = router.update(held_shift_t, shift_t, PadChord::UNBOUND);
    assert!(
        routing.suppress_keyboard,
        "a newly selected held chord can latch cleanly"
    );
    let routing = router.update(held_shift_t, KeyChord::UNBOUND, PadChord::UNBOUND);
    assert!(!routing.suppress_keyboard, "unbind clears the active latch");
}

#[test]
fn pad_chord_requires_first_button_then_rest_and_consumes_release() {
    let pad = PadChord::new(VALIDATION_PAD_MASK);
    let lb = PAD_LEFT_SHOULDER;
    let rb = PAD_RIGHT_SHOULDER;
    let mut router = ChordRouter::default();
    router.update(ChordSample::default(), KeyChord::UNBOUND, pad);
    let routing = router.update(
        ChordSample {
            buttons: lb,
            ..ChordSample::default()
        },
        KeyChord::UNBOUND,
        pad,
    );
    assert!(!routing.ordered_pad_edge);
    assert!(!routing.suppress_pad);
    let routing = router.update(
        ChordSample {
            buttons: lb | rb,
            ..ChordSample::default()
        },
        KeyChord::UNBOUND,
        pad,
    );
    assert!(
        routing.ordered_pad_edge,
        "LB-first then RB is the host ordered edge"
    );
    assert!(routing.suppress_pad);
    assert!(
        router
            .update(
                ChordSample {
                    buttons: lb | rb,
                    ..ChordSample::default()
                },
                KeyChord::UNBOUND,
                pad
            )
            .suppress_pad
    );
    assert!(
        router
            .update(
                ChordSample {
                    buttons: lb,
                    ..ChordSample::default()
                },
                KeyChord::UNBOUND,
                pad
            )
            .suppress_pad
    );
    assert!(
        router
            .update(ChordSample::default(), KeyChord::UNBOUND, pad)
            .suppress_pad,
        "release tick remains consumed"
    );
    assert!(
        !router
            .update(ChordSample::default(), KeyChord::UNBOUND, pad)
            .suppress_pad
    );

    for first in [lb | rb, rb] {
        let mut router = ChordRouter::default();
        router.update(ChordSample::default(), KeyChord::UNBOUND, pad);
        let routing = router.update(
            ChordSample {
                buttons: first,
                ..ChordSample::default()
            },
            KeyChord::UNBOUND,
            pad,
        );
        assert!(!routing.ordered_pad_edge);
        let routing = router.update(
            ChordSample {
                buttons: lb | rb,
                ..ChordSample::default()
            },
            KeyChord::UNBOUND,
            pad,
        );
        assert!(
            !routing.ordered_pad_edge,
            "simultaneous/RB-first must not fire"
        );
        assert!(!routing.suppress_pad);
    }
}

#[test]
fn pad_rebind_unbind_and_menu_wrap_are_deterministic() {
    let pad = PadChord::new(VALIDATION_PAD_MASK);
    let other = PadChord::new(PAD_VIEW | PAD_RIGHT_THUMB);
    let mut router = ChordRouter::default();
    router.update(
        ChordSample {
            buttons: PAD_LEFT_SHOULDER,
            ..ChordSample::default()
        },
        KeyChord::UNBOUND,
        pad,
    );
    assert!(
        router
            .update(
                ChordSample {
                    buttons: VALIDATION_PAD_MASK,
                    ..ChordSample::default()
                },
                KeyChord::UNBOUND,
                pad,
            )
            .ordered_pad_edge
    );
    assert!(
        !router
            .update(
                ChordSample {
                    buttons: VALIDATION_PAD_MASK,
                    ..ChordSample::default()
                },
                KeyChord::UNBOUND,
                other,
            )
            .suppress_pad,
        "pad rebind clears the old latch"
    );
    assert!(
        !router
            .update(
                ChordSample {
                    buttons: VALIDATION_PAD_MASK,
                    ..ChordSample::default()
                },
                KeyChord::UNBOUND,
                PadChord::UNBOUND,
            )
            .suppress_pad,
        "pad unbind clears the old latch"
    );
    assert_eq!(MENU_ITEM_COUNT, 10);
    assert_eq!(MENU_VALIDATION_INDEX, 8);
    assert_eq!(MENU_CLOSE_INDEX, 9);
    assert_eq!(wrap_menu_index(0, -1), 9);
    assert_eq!(wrap_menu_index(9, 1), 0);
    assert_eq!(wrap_menu_index(8, 1), 9);
    assert_eq!(wrap_menu_index(9, -1), 8);
}

#[test]
fn outer_cancellation_routes_are_shared_and_prioritized() {
    assert_eq!(
        outer_cancellation_source(false, true, true, true, true),
        None
    );
    assert_eq!(
        outer_cancellation_source(true, false, false, false, false),
        None
    );
    assert_eq!(
        outer_cancellation_source(true, false, false, false, true),
        Some(CancellationSource::Pause)
    );
    assert_eq!(
        outer_cancellation_source(true, false, false, true, true),
        Some(CancellationSource::Menu)
    );
    assert_eq!(
        outer_cancellation_source(true, false, true, true, true),
        Some(CancellationSource::ActorLoss)
    );
    assert_eq!(
        outer_cancellation_source(true, true, true, true, true),
        Some(CancellationSource::Disable)
    );
    let player = handle(1);
    assert!(!actor_loss_detected(
        true,
        player,
        player,
        Some(true),
        false,
        None
    ));
    assert!(actor_loss_detected(
        false,
        player,
        player,
        Some(true),
        false,
        None
    ));
    assert!(actor_loss_detected(
        true,
        handle(2),
        player,
        Some(true),
        false,
        None
    ));
    assert!(actor_loss_detected(true, player, player, None, false, None));
    assert!(!actor_loss_detected(
        true,
        player,
        player,
        Some(true),
        false,
        Some(false)
    ));
    assert!(actor_loss_detected(
        true,
        player,
        player,
        Some(true),
        true,
        Some(false)
    ));
    assert!(actor_loss_detected(
        true,
        player,
        player,
        Some(true),
        true,
        None
    ));
}

#[test]
fn panic_returns_active_runner_so_outer_cancel_can_clean_up() {
    let mut fake = FakeDriver::new();
    let runner = started_runner(&mut fake);
    let expected = runner.saved.unwrap();
    let (mut runner, result) = catch_runner_unwind(runner, |runner| {
        assert!(runner.active());
        panic!("intentional runner panic");
    });
    assert!(result.is_err());
    assert!(runner.active());
    let actual = runner.saved.expect("panic retained saved state");
    assert_eq!(actual.player, expected.player);
    assert_eq!(actual.weapon, expected.weapon);
    assert_eq!(actual.ammo, expected.ammo);
    assert_eq!(actual.position.x, expected.position.x);
    assert_eq!(actual.heading, expected.heading);
    assert!(runner.owned_serials().contains(&1));
    runner.cancel(&mut fake, CancellationSource::External, "post-panic test");
    fake.drive_cleanup_to_end(&mut runner, 100);
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.cancelled, 1);
    assert_eq!(fake.state.position.x, fake.initial.position.x);
    assert_eq!(fake.state.heading, fake.initial.heading);
    assert!(!fake.existing.contains(&fake.dummy));
}

#[test]
fn restart_clears_stale_timeout_and_scenario_progress() {
    let mut fake = FakeDriver::new();
    let mut runner = started_runner(&mut fake);
    runner.begin_cleanup(&mut fake, Outcome::Fail, "stale".to_owned(), None);
    runner.ticks = MAX_SCENARIO_TICKS;
    runner.progress = 99;
    runner.scenario_index = 7;
    runner.active = false;
    runner.start(&mut fake);
    assert!(runner.active());
    assert_eq!(runner.scenario_index, 0);
    assert_eq!(runner.step, Step::Prepare);
    assert_eq!(runner.progress, 0);
    assert_eq!(runner.ticks, 0);
    assert!(runner.dummy.is_none());
    assert!(runner.dummy_requested.is_none());
    assert!(!runner.dummy_observed);
    assert!(runner.retired.is_empty());
    assert!(runner.cleanup.is_none());
    assert!(runner.shot_evidence.is_empty());
    assert!(runner.observed_waiting_shot.is_none());
    assert!(runner.forced_ammo.is_none());
    assert!(runner.last_ammo.is_none());
    assert_eq!(
        runner.passed + runner.failed + runner.skipped + runner.unverified,
        0
    );
}

fn assert_runner_failed(runner: &ValidationRunner, fake: &FakeDriver) {
    if let Some(cleanup) = &runner.cleanup {
        assert_eq!(cleanup.outcome, Outcome::Fail, "{}", log_text(fake));
    } else {
        assert_eq!(runner.failed, 1, "{}", log_text(fake));
    }
}

#[test]
fn start_recheck_rejects_mutations_before_any_shot() {
    let mutations = [
        Mutation::Weapon,
        Mutation::Ammo(15),
        Mutation::LoseTag,
        Mutation::LoseSerial,
        Mutation::DeleteTarget,
        Mutation::ReuseTarget,
        Mutation::Player,
        Mutation::InvalidAlive,
        Mutation::Dead,
        Mutation::UnknownDeath,
    ];
    for mutation in mutations {
        let mut fake = FakeDriver::new();
        fake.mutate_on_start = Some(mutation);
        let mut runner = ValidationRunner::default();
        runner.start(&mut fake);
        for _ in 0..30 {
            fake.worker_tick();
            runner.tick(&mut fake, 1.0 / 30.0);
            if fake.calls.iter().any(|call| call == "try_start") || !runner.active() {
                break;
            }
        }
        assert!(
            fake.calls.iter().any(|call| call == "try_start"),
            "{mutation:?}"
        );
        assert_eq!(fake.total_shots, 0, "{mutation:?}");
        assert!(!fake.snapshot.sequence_active, "{mutation:?}");
        assert!(
            !fake
                .logs
                .iter()
                .any(|(_, text)| text.contains("result=STARTED")),
            "{mutation:?}"
        );
        assert_runner_failed(&runner, &fake);
    }
}

#[test]
fn mutations_after_dummy_observation_before_start_are_rejected() {
    let mutations = [
        Mutation::Weapon,
        Mutation::Ammo(15),
        Mutation::LoseTag,
        Mutation::LoseSerial,
        Mutation::DeleteTarget,
        Mutation::ReuseTarget,
        Mutation::Player,
        Mutation::InvalidAlive,
        Mutation::Dead,
        Mutation::UnknownDeath,
    ];
    for mutation in mutations {
        let mut fake = FakeDriver::new();
        let mut runner = ValidationRunner::default();
        runner.start(&mut fake);
        for _ in 0..20 {
            fake.worker_tick();
            runner.tick(&mut fake, 1.0 / 30.0);
            if runner.step == Step::Start || !runner.active() {
                break;
            }
        }
        assert_eq!(runner.step, Step::Start, "{mutation:?}");
        fake.apply_mutation(mutation);
        runner.tick(&mut fake, 1.0 / 30.0);
        assert_eq!(fake.total_shots, 0, "{mutation:?}");
        assert!(
            !fake
                .logs
                .iter()
                .any(|(_, text)| text.contains("result=STARTED")),
            "{mutation:?}"
        );
        assert_runner_failed(&runner, &fake);
    }
}

#[test]
fn wait_dummy_rejects_loadout_target_and_stale_identity_mutations() {
    let mutations = [
        Mutation::Weapon,
        Mutation::Ammo(15),
        Mutation::LoseTag,
        Mutation::LoseSerial,
        Mutation::DeleteTarget,
        Mutation::ReuseTarget,
        Mutation::Player,
        Mutation::InvalidAlive,
        Mutation::Dead,
        Mutation::UnknownDeath,
    ];
    for mutation in mutations {
        let mut fake = FakeDriver::new();
        let mut runner = ValidationRunner::default();
        runner.start(&mut fake);
        runner.tick(&mut fake, 1.0 / 30.0); // Prepare: request the worker spawn.
        assert_eq!(runner.step, Step::WaitDummy);
        fake.worker_tick(); // Arrive without giving the runner an observation tick.
        assert!(fake.tagged_dummies().len() == 1, "{mutation:?}");
        fake.apply_mutation(mutation);
        for _ in 0..=MAX_SCENARIO_TICKS {
            runner.tick(&mut fake, 1.0 / 30.0);
            if runner.cleanup.is_some() || !runner.active() {
                break;
            }
        }
        assert_eq!(fake.total_shots, 0, "{mutation:?}");
        assert!(
            !fake
                .logs
                .iter()
                .any(|(_, text)| text.contains("result=STARTED")),
            "{mutation:?}"
        );
        assert_runner_failed(&runner, &fake);
    }
}

#[test]
fn mutations_after_start_cancel_before_further_native_writes() {
    let mutations = [
        Mutation::Weapon,
        Mutation::Ammo(15),
        Mutation::LoseTag,
        Mutation::LoseSerial,
        Mutation::DeleteTarget,
        Mutation::ReuseTarget,
        Mutation::Player,
        Mutation::InvalidAlive,
        Mutation::Dead,
        Mutation::UnknownDeath,
    ];
    for mutation in mutations {
        let mut fake = FakeDriver::new();
        let mut runner = started_runner(&mut fake);
        fake.apply_mutation(mutation);
        runner.tick(&mut fake, 1.0 / 30.0);
        assert_eq!(fake.total_shots, 0, "{mutation:?}");
        assert_eq!(fake.fallback_native_calls, 0, "{mutation:?}");
        assert_runner_failed(&runner, &fake);
    }
}

#[test]
fn mutation_between_shots_is_caught_on_the_two_shot_clip() {
    for mutation in [
        Mutation::Weapon,
        Mutation::Ammo(16),
        Mutation::LoseTag,
        Mutation::ReuseTarget,
    ] {
        let mut fake = FakeDriver::new();
        let mut runner = ValidationRunner::default();
        runner.start(&mut fake);
        runner.scenario_index = 2; // Leg And Head: first shot non-lethal, second lethal.
        for _ in 0..100 {
            fake.worker_tick();
            runner.tick(&mut fake, 1.0 / 30.0);
            if runner.step == Step::Run && fake.snapshot.sequence_active {
                break;
            }
        }
        assert_eq!(runner.scenario_index, 2);
        drive_until_shot(&mut fake, &mut runner);
        assert_eq!(fake.total_shots, 1);
        assert_eq!(fake.snapshot.next_shot, 1);
        fake.apply_mutation(mutation);
        runner.tick(&mut fake, 1.0 / 30.0);
        assert_eq!(fake.total_shots, 1, "{mutation:?}");
        assert_runner_failed(&runner, &fake);
    }
}

#[test]
fn delayed_lethal_stages_recheck_tag_serial_handle_and_liveness() {
    let mutations = [
        Mutation::LoseTag,
        Mutation::LoseSerial,
        Mutation::DeleteTarget,
        Mutation::ReuseTarget,
        Mutation::InvalidAlive,
        Mutation::UnknownDeath,
    ];
    for stage in 0..=2 {
        for mutation in mutations {
            let mut fake = FakeDriver::new();
            let mut runner = started_runner(&mut fake);
            drive_until_stage(&mut fake, &mut runner, stage);
            assert!(
                runner.active(),
                "stage {stage} {mutation:?}\n{}",
                log_text(&fake)
            );
            let shots = fake.total_shots;
            let fallback_calls = fake.fallback_native_calls;
            fake.apply_mutation(mutation);
            runner.tick(&mut fake, 1.0 / 30.0);
            assert_eq!(fake.total_shots, shots, "stage {stage} {mutation:?}");
            assert_eq!(
                fake.fallback_native_calls, fallback_calls,
                "stage {stage} {mutation:?}"
            );
            assert_runner_failed(&runner, &fake);
        }
    }
}

#[test]
fn native_shot_invocation_failure_is_fail_not_pass() {
    let mut fake = FakeDriver::new();
    fake.shot_behavior = ShotBehavior::InvocationFailure;
    let runner = fake.run_suite();
    assert!(!runner.active());
    assert_eq!(runner.failed, 1, "{}", log_text(&fake));
    assert_eq!(runner.passed, 0);
    assert_eq!(runner.unverified, 0);
    assert_eq!(
        fake.total_shots, 0,
        "failed invocation must not advance the accepted counter"
    );
    assert!(
        fake.logs
            .iter()
            .any(|(_, text)| text.contains("invocation failed") && text.contains("result=FAIL"))
    );
}

#[test]
fn delayed_fallback_invocation_failure_is_fail_and_not_counted_as_a_write() {
    let mut fake = FakeDriver::new();
    let mut runner = started_runner(&mut fake);
    drive_until_shot(&mut fake, &mut runner);
    assert_eq!(fake.total_shots, 1);
    fake.shot_behavior = ShotBehavior::InvocationFailure;
    for _ in 0..100 {
        if runner.cleanup.is_some() || !runner.active() {
            break;
        }
        runner.tick(&mut fake, 1.0 / 30.0);
    }
    assert_runner_failed(&runner, &fake);
    assert_eq!(fake.total_shots, 1);
    assert_eq!(fake.fallback_native_calls, 0);
    assert!(
        runner
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.actual.contains("invocation failed"))
            || fake.snapshot.status.contains("invocation failed")
            || fake
                .logs
                .iter()
                .any(|(_, text)| text.contains("invocation failed")),
        "status={} cleanup={:?}\n{}",
        fake.snapshot.status,
        runner
            .cleanup
            .as_ref()
            .map(|cleanup| (&cleanup.actual, &cleanup.errors)),
        log_text(&fake)
    );
}

#[test]
fn unconfirmed_native_shots_finish_unverified_without_fallback_or_pass() {
    let mut fake = FakeDriver::new();
    fake.shot_behavior = ShotBehavior::Unconfirmed;
    let runner = fake.run_suite();
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.passed, 5, "{}", log_text(&fake));
    assert_eq!(runner.unverified, 7, "{}", log_text(&fake));
    assert_eq!(runner.skipped, 4);
    assert_eq!(runner.failed, 0, "{}", log_text(&fake));
    assert_eq!(fake.total_shots, 10);
    assert_eq!(fake.fallback_native_calls, 0);
    assert!(fake.logs.iter().any(|(_, text)| {
        text.contains("independent_ammo_decreases=0")
            && text.contains("independent_damage_or_death=0/")
            && text.contains("native shot/lethal attribution=UNVERIFIED")
    }));
    assert!(!fake.logs.iter().any(|(_, text)| {
        text.contains("cleanup=restoration-readback+observed-removal")
            && (text.contains("scenario=execution") || text.contains("scenario=finish"))
            && text.contains("result=PASS")
    }));
}

#[test]
fn set_health_zero_without_observed_death_never_passes() {
    let mut fake = FakeDriver::new();
    fake.confirm_lethal = false;
    let runner = fake.run_suite();
    assert!(!runner.active());
    assert_eq!(runner.failed, 1, "{}", log_text(&fake));
    assert_eq!(runner.passed, 0);
    assert_eq!(runner.unverified, 0);
    assert_eq!(fake.total_shots, 1);
    assert_eq!(fake.fallback_native_calls, 3);
    assert_eq!(
        fake.lethal_stage, 0,
        "cleanup clears the unconfirmed pending stage"
    );
    assert!(!fake.dead);
    assert!(
        fake.logs
            .iter()
            .any(|(_, text)| text.contains("timeout") && text.contains("result=FAIL"))
    );
}

#[test]
fn observed_death_after_final_lethal_shot_allows_state_machine_completion_only_unverified() {
    let mut fake = FakeDriver::new();
    let mut runner = started_runner(&mut fake);
    for _ in 0..500 {
        fake.worker_tick();
        runner.tick(&mut fake, 1.0 / 30.0);
        if runner.scenario_index == 1 || !runner.active() {
            break;
        }
    }
    assert!(runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.scenario_index, 1);
    assert_eq!(runner.unverified, 1, "{}", log_text(&fake));
    assert_eq!(runner.failed, 0, "{}", log_text(&fake));
    assert_eq!(fake.total_shots, 1);
    assert_eq!(fake.fallback_native_calls, 3);
    assert!(fake.dead, "the fake independently observed actual death");
    assert!(!fake.snapshot.lethal_pending);
    assert!(fake.logs.iter().any(|(_, text)| {
        text.contains("scenario=execution[0]")
            && text.contains("result=UNVERIFIED")
            && text.contains("independent_damage_or_death=1/1")
    }));
}

#[test]
fn unexpected_death_before_the_final_shot_is_not_accepted_as_success() {
    let mut fake = FakeDriver::new();
    let mut runner = ValidationRunner::default();
    runner.start(&mut fake);
    runner.scenario_index = 2;
    for _ in 0..100 {
        fake.worker_tick();
        runner.tick(&mut fake, 1.0 / 30.0);
        if runner.step == Step::Run && fake.snapshot.sequence_active {
            break;
        }
    }
    drive_until_shot(&mut fake, &mut runner);
    assert_eq!(fake.snapshot.next_shot, 1);
    fake.apply_mutation(Mutation::Dead);
    runner.tick(&mut fake, 1.0 / 30.0);
    assert_eq!(fake.total_shots, 1);
    assert_runner_failed(&runner, &fake);
}

fn externally_cancelled_runner(fake: &mut FakeDriver) -> ValidationRunner {
    let mut runner = started_runner(fake);
    runner.cancel(fake, CancellationSource::External, "deterministic test");
    runner
}

#[test]
fn transient_cleanup_restore_transport_delete_and_transform_failures_retry() {
    let mut fake = FakeDriver::new();
    fake.spawn_delay = 2;
    fake.delete_delay = 2;
    fake.cleanup_failures = 2;
    fake.restore_failures = 2;
    fake.transport_delete_failures = 2;
    fake.delete_failures = 2;
    fake.transform_failures = 2;
    let runner = fake.run_suite();
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.passed, 5, "{}", log_text(&fake));
    assert_eq!(runner.unverified, 7, "{}", log_text(&fake));
    assert_eq!(runner.skipped, 4);
    assert_eq!(runner.failed, 0, "{}", log_text(&fake));
    assert_eq!(fake.cleanup_failures, 0);
    assert_eq!(fake.restore_failures, 0);
    assert_eq!(fake.transport_delete_failures, 0);
    assert_eq!(fake.delete_failures, 0);
    assert_eq!(fake.transform_failures, 0);
    assert!(fake.calls.iter().filter(|call| *call == "restore").count() > SCENARIOS.len());
    assert!(
        fake.calls
            .iter()
            .filter(|call| call.starts_with("delete:"))
            .count()
            > SCENARIOS.len()
    );
    assert!(
        fake.calls
            .iter()
            .filter(|call| call.starts_with("cleanup_call:"))
            .count()
            > SCENARIOS.len()
    );
    assert!(fake.tagged.is_empty());
    assert!(fake.pending_deletes.is_empty());
    assert!(!fake.existing.contains(&fake.dummy));
    assert_eq!(fake.state.ammo, fake.initial.ammo);
    assert_eq!(fake.state.position.x, fake.initial.position.x);
    assert_eq!(fake.state.heading, fake.initial.heading);
}

#[test]
fn cleanup_waits_for_observed_dummy_removal_not_only_delete_transport() {
    let mut fake = FakeDriver::new();
    fake.delete_delay = 5;
    let mut runner = externally_cancelled_runner(&mut fake);
    let dummy = fake.dummy;
    let cleanup = runner.cleanup.as_ref().unwrap();
    assert!(cleanup.sequence_cleanup_verified);
    assert!(cleanup.restore_verified);
    assert!(cleanup.delete_requested.contains(&1));
    assert!(!cleanup.pending_identities.is_empty());
    for _ in 0..2 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.1);
    }
    assert!(runner.active(), "transport success is not observed removal");
    assert!(fake.existing.contains(&fake.dummy));
    fake.drive_cleanup_to_end(&mut runner, 50);
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.skipped, 1);
    assert_eq!(runner.cancelled, 1);
    assert_eq!(runner.failed, 0);
    assert!(!fake.existing.contains(&fake.dummy));
    assert!(!fake.existing.contains(&dummy));
}

#[test]
fn transform_readback_failure_retries_and_restores_saved_transform() {
    let mut fake = FakeDriver::new();
    let mut runner = started_runner(&mut fake);
    fake.apply_mutation(Mutation::Transform);
    assert_ne!(fake.state.position.x, fake.initial.position.x);
    fake.transform_failures = 1;
    runner.cancel(&mut fake, CancellationSource::External, "transform test");
    assert!(!runner.cleanup.as_ref().unwrap().restore_verified);
    fake.worker_tick();
    runner.tick(&mut fake, 0.1);
    assert!(runner.active());
    assert!(runner.cleanup.as_ref().unwrap().restore_verified);
    fake.worker_tick();
    runner.tick(&mut fake, 0.1);
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.skipped, 1);
    assert_eq!(runner.failed, 0);
    assert_eq!(fake.state.position.x, fake.initial.position.x);
    assert_eq!(fake.state.position.y, fake.initial.position.y);
    assert_eq!(fake.state.position.z, fake.initial.position.z);
    assert_eq!(fake.state.heading, fake.initial.heading);
    assert_eq!(
        fake.calls.iter().filter(|call| *call == "restore").count(),
        2
    );
}

#[test]
fn persistent_delete_failure_retains_recovery_state_then_recovers() {
    let mut fake = FakeDriver::new();
    fake.delete_failures = usize::MAX;
    let mut runner = externally_cancelled_runner(&mut fake);
    for _ in 0..MAX_CLEANUP_TICKS + 3 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.1);
    }
    assert!(runner.active());
    assert!(runner.cleanup_pending());
    assert!(runner.saved.is_some());
    assert!(runner.owned_serials().contains(&1));
    let cleanup = runner.cleanup.as_ref().unwrap();
    assert!(cleanup.ticks > MAX_CLEANUP_TICKS);
    assert!(cleanup.terminal_logged);
    assert_eq!(cleanup.outcome, Outcome::Fail);
    assert!(fake.snapshot.status.contains("persistent retry"));
    fake.delete_failures = 0;
    fake.drive_cleanup_to_end(&mut runner, 20);
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.failed, 1);
    assert_eq!(runner.cancelled, 1);
    assert!(runner.saved.is_none());
    assert!(!fake.existing.contains(&fake.dummy));
    assert_eq!(fake.state.ammo, fake.initial.ammo);
}

#[test]
fn persistent_restore_failure_is_not_silently_dropped() {
    let mut fake = FakeDriver::new();
    fake.restore_failures = usize::MAX;
    let mut runner = externally_cancelled_runner(&mut fake);
    for _ in 0..MAX_CLEANUP_TICKS + 2 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.1);
    }
    assert!(runner.active());
    assert!(runner.saved.is_some());
    assert!(!runner.cleanup.as_ref().unwrap().restore_verified);
    assert!(runner.cleanup.as_ref().unwrap().terminal_logged);
    fake.restore_failures = 0;
    fake.drive_cleanup_to_end(&mut runner, 20);
    assert!(!runner.active());
    assert_eq!(runner.failed, 1);
    assert_eq!(runner.cancelled, 1);
    assert_eq!(fake.state.ammo, fake.initial.ammo);
    assert_eq!(fake.state.position.x, fake.initial.position.x);
}

#[test]
fn unobserved_spawn_cleanup_requires_worker_timeout_and_retains_worker_ownership() {
    let mut fake = FakeDriver::new();
    fake.spawn_delay = 10_000;
    let mut runner = ValidationRunner::default();
    runner.start(&mut fake);
    runner.tick(&mut fake, 0.1);
    assert_eq!(runner.step, Step::WaitDummy);
    assert!(!runner.dummy_observed);
    runner.cancel(
        &mut fake,
        CancellationSource::External,
        "pending spawn test",
    );
    for _ in 0..50 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.1);
    }
    assert!(runner.active(), "five seconds is below the worker timeout");
    let cleanup = runner.cleanup.as_ref().unwrap();
    assert!(cleanup.require_worker_timeout);
    assert!(cleanup.pending_identities.is_empty());
    assert!(cleanup.quiet_ticks >= CLEANUP_QUIESCENCE_TICKS);
    assert!(cleanup.quiet_seconds < WORKER_TIMEOUT_SECONDS);
    assert!(fake.pending_spawn.is_some());
    assert!(fake.worker_owned.iter().any(|(serial, _)| *serial == 1));
    for _ in 0..60 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.1);
    }
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.skipped, 1);
    assert_eq!(runner.cancelled, 1);
    assert!(
        fake.pending_spawn.is_some(),
        "worker still owns the cancelled late request"
    );
    assert!(fake.worker_owned.iter().any(|(serial, _)| *serial == 1));
}

#[test]
fn zero_delta_does_not_advance_cleanup_timeout() {
    let mut fake = FakeDriver::new();
    fake.spawn_delay = 10_000;
    let mut runner = ValidationRunner::default();
    runner.start(&mut fake);
    runner.tick(&mut fake, 0.0);
    runner.cancel(&mut fake, CancellationSource::External, "zero delta test");
    for _ in 0..30 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.0);
    }
    assert!(runner.active());
    let cleanup = runner.cleanup.as_ref().unwrap();
    assert!(cleanup.quiet_ticks >= CLEANUP_QUIESCENCE_TICKS);
    assert_eq!(cleanup.quiet_seconds, 0.0);
}

#[test]
fn stale_serial_delete_does_not_remove_the_active_worker_dummy() {
    let mut fake = FakeDriver::new();
    let _runner = started_runner(&mut fake);
    let active = fake.dummy;
    fake.request_delete_dummy(999).unwrap();
    fake.worker_tick();
    assert!(fake.existing.contains(&active));
    assert!(
        fake.worker_owned
            .iter()
            .any(|(serial, handle)| *serial == 1 && *handle == active)
    );
    fake.request_delete_dummy(1).unwrap();
    assert!(fake.existing.contains(&active), "transport is not removal");
    fake.worker_tick();
    assert!(!fake.existing.contains(&active));
    assert!(!fake.worker_owned.iter().any(|(serial, _)| *serial == 1));
}

#[test]
fn cancelled_late_spawn_is_observed_and_removed_by_the_worker() {
    let mut fake = FakeDriver::new();
    fake.spawn_delay = 3;
    fake.delete_delay = 2;
    let mut runner = ValidationRunner::default();
    runner.start(&mut fake);
    runner.tick(&mut fake, 0.1);
    runner.cancel(&mut fake, CancellationSource::External, "late arrival test");
    for _ in 0..3 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.1);
    }
    assert!(runner.active());
    assert!(fake.pending_spawn.is_none());
    let arrived = fake.dummy;
    assert!(fake.existing.contains(&arrived));
    assert!(
        runner
            .cleanup
            .as_ref()
            .unwrap()
            .pending_identities
            .iter()
            .any(|identity| identity.handle == arrived)
    );
    fake.drive_cleanup_to_end(&mut runner, 130);
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.skipped, 1);
    assert_eq!(runner.cancelled, 1);
    assert!(!fake.existing.contains(&arrived));
    assert!(!fake.worker_owned.iter().any(|(serial, _)| *serial == 1));
    assert!(fake.pending_deletes.is_empty());
}

#[test]
fn reused_handle_is_retained_until_worker_identity_is_restored() {
    let mut fake = FakeDriver::new();
    let mut runner = started_runner(&mut fake);
    let reused = fake.dummy;
    fake.apply_mutation(Mutation::ReuseTarget);
    runner.tick(&mut fake, 1.0 / 30.0);
    assert_runner_failed(&runner, &fake);
    for _ in 0..3 {
        fake.worker_tick();
        runner.tick(&mut fake, 0.1);
    }
    assert!(
        runner.active(),
        "identity-mismatched cleanup must remain pending"
    );
    assert!(
        fake.existing.contains(&reused),
        "a reused handle was deleted"
    );
    assert!(
        fake.pending_deletes
            .iter()
            .any(|pending| pending.serial == 1)
    );
    for identity in &mut fake.tagged {
        if identity.handle == reused {
            identity.serial = Some(1);
        }
    }
    fake.drive_cleanup_to_end(&mut runner, 20);
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.failed, 1);
    assert!(!fake.existing.contains(&reused));
    assert!(!fake.worker_owned.iter().any(|(serial, _)| *serial == 1));
}

#[test]
fn restoration_readback_limits_downgrade_pass_to_unverified() {
    let mut fake = FakeDriver::new();
    fake.restoration_limit = true;
    let runner = fake.run_suite();
    assert!(!runner.active(), "{}", log_text(&fake));
    assert_eq!(runner.passed, 0);
    assert_eq!(runner.unverified, 12, "{}", log_text(&fake));
    assert_eq!(runner.skipped, 4);
    assert_eq!(runner.failed, 0);
    assert!(
        fake.logs
            .iter()
            .filter(|(_, text)| text
                .contains("restoration readback limit=fake native flag readback unavailable"))
            .count()
            >= 5
    );
}

#[test]
fn external_time_scale_change_fails_check_without_cleanup_overwrite() {
    let mut fake = FakeDriver::new();
    fake.external_time_scale = true;
    let runner = fake.run_suite();
    assert!(!runner.active());
    assert_eq!(runner.failed, 1, "{}", log_text(&fake));
    assert_eq!(runner.passed, 0);
    assert_eq!(fake.snapshot.time_scale.current, Some(0.8));
    assert!(!fake.snapshot.time_scale.active);
    assert!(
        fake.logs
            .iter()
            .any(|(_, text)| text.contains("expected cooperative time scale")
                && text.contains("ExternalChange"))
    );
}

#[test]
fn synthetic_outer_routes_stay_skip_and_pause_edge_bars_release() {
    let mut fake = FakeDriver::new();
    let runner = fake.run_suite();
    assert!(!runner.active());
    assert_eq!(runner.skipped, 4);
    assert_eq!(runner.failed, 0);
    for source in ["menu", "pause", "disable", "actor-loss"] {
        assert!(
            fake.logs.iter().any(|(_, text)| {
                text.contains(&format!("scenario=cancel/{source}"))
                    && text.contains("result=SKIP")
                    && text.contains("not synthesized")
            }),
            "{source}\n{}",
            log_text(&fake)
        );
    }
    assert!(fake.inputs.iter().any(|input| input.pause && input.release));
}

#[test]
fn setup_rejects_unreadable_or_nonfinite_recovery_state_before_spawn() {
    for nonfinite in [false, true] {
        let mut fake = FakeDriver::new();
        if nonfinite {
            fake.state.heading = f32::NAN;
        } else {
            fake.state.ammo = -1;
        }
        let mut runner = ValidationRunner::default();
        runner.start(&mut fake);
        assert!(!runner.active());
        assert!(fake.pending_spawn.is_none());
        assert!(!fake.calls.iter().any(|call| call.starts_with("spawn:")));
        assert!(
            fake.logs
                .iter()
                .any(|(_, text)| text.contains("suite FAIL setup"))
        );
    }
}
