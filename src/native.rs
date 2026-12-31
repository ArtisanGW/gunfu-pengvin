//! Script-native wrapper ported from `native.hpp`.
//!
//! Every method that invokes a title native is `unsafe`: the caller must be on
//! the title's script thread and must satisfy that native's pointer requirements.
//! The high-level methods keep all pointer-valued outputs alive and aligned for
//! the synchronous invocation, just as the C++ wrapper does.

use crate::resources::Vec3;
use pengvin_mod::Host;

/// A native entity handle stored as two 64-bit result/argument cells.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handle {
    pub lo: u64,
    pub hi: u64,
}

impl Handle {
    pub const fn valid(&self) -> bool {
        self.lo != 0 || self.hi != 0
    }
}

const _: () = assert!(
    std::mem::size_of::<Handle>() == 16,
    "native handles are two u64 cells"
);

/// Storage with the explicit alignment required by several native outputs.
#[repr(C, align(16))]
struct Aligned16<T>(T);

const _: () = assert!(std::mem::align_of::<Aligned16<[f32; 4]>>() == 16);
const _: () = assert!(std::mem::align_of::<Aligned16<[u64; 2]>>() == 16);
const _: () = assert!(std::mem::align_of::<Aligned16<[u64; 10]>>() == 16);
const _: () = assert!(std::mem::align_of::<Aligned16<Handle>>() == 16);

pub const fn f32_bits(value: f32) -> u64 {
    value.to_bits() as u64
}

pub const fn f32_value(value: u64) -> f32 {
    f32::from_bits(value as u32)
}

pub const fn pack_xy(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) | ((y.to_bits() as u64) << 32)
}

pub const fn pack_z(z: f32) -> u64 {
    z.to_bits() as u64
}

const fn finite_vec3(value: Vec3) -> bool {
    value.x.is_finite() && value.y.is_finite() && value.z.is_finite()
}

/// Unpacks x/y from the low and high halves of cell zero and z from the low
/// half of cell one. All other bits and result cells are ignored.
pub const fn unpack_vec3(results: &[u64]) -> Vec3 {
    Vec3 {
        x: f32_value(results[0]),
        y: f32_value(results[0] >> 32),
        z: f32_value(results[1]),
    }
}

/// Jenkins one-at-a-time hash over bytes, with ASCII-only case folding.
///
/// A byte slice preserves `std::string_view`'s arbitrary-byte behavior; string
/// callers can use `text.as_bytes()`.
pub const fn joaat(text: &[u8]) -> u32 {
    let mut hash = 0_u32;
    let mut index = 0_usize;
    while index < text.len() {
        let byte = text[index];
        let ch = if byte >= b'A' && byte <= b'Z' {
            byte + (b'a' - b'A')
        } else {
            byte
        };
        hash = hash.wrapping_add(ch as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
        index += 1;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash = hash.wrapping_add(hash << 15);
    hash
}

/// The Gun Fu script-native wrapper.
///
/// `Host` guarantees a live host table, but not the calling thread. The entry
/// point must still reject a host without the required native/memory services,
/// as the C++ entry point does.
#[derive(Clone, Copy)]
pub struct Natives {
    client: NativeClient,
}

#[derive(Clone, Copy)]
enum NativeClient {
    Host(Host),
    #[cfg(test)]
    Mock(MockClient),
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct MockClient {
    context: usize,
    invoke: unsafe extern "C" fn(
        context: usize,
        hash: u64,
        args: *const u64,
        arg_count: usize,
        results: *mut u64,
        result_cap: usize,
    ) -> bool,
    read: unsafe extern "C" fn(context: usize, address: usize, out: *mut u8, len: usize) -> bool,
}

#[derive(Clone, Copy)]
enum MemoryClient {
    Host(pengvin_mod::hooks::Memory),
    #[cfg(test)]
    Mock(MockClient),
}

impl NativeClient {
    /// # Safety
    /// The caller must satisfy the selected native's script-thread and pointer requirements.
    unsafe fn invoke(
        &self,
        hash: u64,
        args: *const u64,
        arg_count: usize,
        results: *mut u64,
        result_cap: usize,
    ) -> bool {
        match self {
            Self::Host(host) => {
                let api = host.raw().natives;
                // SAFETY: the caller guarantees the host invocation contract.
                unsafe { (api.invoke)(hash, args, arg_count, results, result_cap) }
            }
            #[cfg(test)]
            Self::Mock(mock) => {
                // SAFETY: the mock callback upholds the same synchronous buffer contract.
                unsafe { (mock.invoke)(mock.context, hash, args, arg_count, results, result_cap) }
            }
        }
    }

    fn memory(&self) -> MemoryClient {
        match self {
            Self::Host(host) => MemoryClient::Host(host.memory()),
            #[cfg(test)]
            Self::Mock(mock) => MemoryClient::Mock(*mock),
        }
    }
}

impl MemoryClient {
    fn read(&self, address: usize, out: &mut [u8]) -> bool {
        match self {
            Self::Host(memory) => memory.read(address, out),
            #[cfg(test)]
            Self::Mock(mock) => {
                // SAFETY: `out` is live for the synchronous guarded mock read.
                unsafe { (mock.read)(mock.context, address, out.as_mut_ptr(), out.len()) }
            }
        }
    }
}

impl Natives {
    pub const fn new(host: Host) -> Self {
        Self {
            client: NativeClient::Host(host),
        }
    }

    #[cfg(test)]
    const fn from_mock(mock: MockClient) -> Self {
        Self {
            client: NativeClient::Mock(mock),
        }
    }

    /// Invokes a native with at most 32 arguments and exactly four result cells.
    ///
    /// The argument storage is zero-filled to 32 cells, while the host receives
    /// the original argument count. `None` selects a zeroed discarded result
    /// array; a supplied result array is not cleared by this function.
    ///
    /// # Safety
    /// The caller must be on the title's script thread, and every pointer-valued
    /// argument must satisfy the selected native's requirements for this call.
    pub unsafe fn call(
        &self,
        hash: u64,
        arguments: &[u64],
        results: Option<&mut [u64; 4]>,
    ) -> bool {
        if arguments.len() > 32 {
            return false;
        }

        let mut args = [0_u64; 32];
        args[..arguments.len()].copy_from_slice(arguments);
        let mut discarded = [0_u64; 4];
        let results = results.unwrap_or(&mut discarded);

        // SAFETY: the caller guarantees the script thread and pointer arguments.
        // `args` has 32 cells, `results` has four, and both remain live for the
        // synchronous host call. The original argument count is passed separately.
        unsafe {
            self.client.invoke(
                hash,
                args.as_ptr(),
                arguments.len(),
                results.as_mut_ptr(),
                4,
            )
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn player_ped(&self) -> Handle {
        let mut r = [0_u64; 4];
        if unsafe { self.call(Self::K_PLAYER_PED_ID, &[], Some(&mut r)) } {
            Handle { lo: r[0], hi: r[1] }
        } else {
            Handle::default()
        }
    }

    /// Returns `None` when the existence query itself could not be invoked.
    /// Cleanup and shot guards must not mistake that uncertainty for removal.
    ///
    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn exists_checked(&self, entity: Handle) -> Option<bool> {
        if !entity.valid() {
            return Some(false);
        }
        let mut r = [0_u64; 4];
        unsafe {
            self.call(
                Self::K_DOES_ENTITY_EXIST,
                &[entity.lo, entity.hi],
                Some(&mut r),
            )
        }
        .then(|| r[0] != 0)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn exists(&self, entity: Handle) -> bool {
        unsafe { self.exists_checked(entity) }.unwrap_or(false)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn decor_int(&self, entity: Handle, name_hash: u32, value: &mut i32) -> bool {
        *value = 0;
        let mut r = [0_u64; 4];
        if !entity.valid()
            || !unsafe {
                self.call(
                    Self::K_DECOR_GET_INT,
                    &[entity.lo, entity.hi, u64::from(name_hash)],
                    Some(&mut r),
                )
            }
        {
            return false;
        }
        *value = r[0] as i32;
        true
    }

    /// Death is tri-state: an invocation failure is not evidence of life.
    ///
    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn dead_checked(&self, entity: Handle) -> Option<bool> {
        if !entity.valid() {
            return None;
        }
        let mut r = [0_u64; 4];
        unsafe {
            self.call(
                Self::K_IS_ENTITY_DEAD,
                &[entity.lo, entity.hi],
                Some(&mut r),
            )
        }
        .then(|| r[0] != 0)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn dead(&self, entity: Handle) -> bool {
        unsafe { self.dead_checked(entity) }.unwrap_or(false)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn health(&self, entity: Handle) -> Option<i32> {
        if !entity.valid() {
            return None;
        }
        let mut r = [0_u64; 4];
        unsafe {
            self.call(
                Self::K_GET_ENTITY_HEALTH,
                &[entity.lo, entity.hi],
                Some(&mut r),
            )
        }
        .then(|| r[0] as i32)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn max_health(&self, entity: Handle) -> Option<i32> {
        if !entity.valid() {
            return None;
        }
        let mut r = [0_u64; 4];
        unsafe {
            self.call(
                Self::K_GET_ENTITY_MAX_HEALTH,
                &[entity.lo, entity.hi],
                Some(&mut r),
            )
        }
        .then(|| r[0] as i32)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn human(&self, entity: Handle) -> bool {
        unsafe { self.flag(Self::K_IS_PED_HUMAN, entity) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn player(&self, entity: Handle) -> bool {
        unsafe { self.flag(Self::K_IS_PED_PLAYER, entity) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn ragdoll(&self, entity: Handle) -> bool {
        unsafe { self.flag(Self::K_IS_PED_RAGDOLL, entity) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn swimming(&self, entity: Handle) -> bool {
        unsafe { self.flag(Self::K_IS_PED_SWIMMING, entity) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn falling(&self, entity: Handle) -> bool {
        unsafe { self.flag(Self::K_IS_PED_FALLING, entity) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn in_vehicle(&self, entity: Handle) -> bool {
        let mut r = [0_u64; 4];
        let called = unsafe {
            self.call(
                Self::K_IS_PED_IN_ANY_VEHICLE,
                &[entity.lo, entity.hi, 0, 0, 0],
                Some(&mut r),
            )
        };
        called && r[0] != 0
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn story_character(&self, entity: Handle) -> bool {
        let mut r = [0_u64; 4];
        let called = unsafe {
            self.call(
                Self::K_GET_PERSCHAR_INDEX,
                &[entity.lo, entity.hi],
                Some(&mut r),
            )
        };
        called && (r[0] != 0 || r[1] != 0)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn coords_checked(&self, entity: Handle) -> Option<Vec3> {
        let mut r = [0_u64; 4];
        unsafe {
            self.call(
                Self::K_GET_ENTITY_COORDS,
                &[entity.lo, entity.hi, 0],
                Some(&mut r),
            )
        }
        .then(|| unpack_vec3(&r))
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn coords(&self, entity: Handle) -> Vec3 {
        unsafe { self.coords_checked(entity) }.unwrap_or_default()
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn heading_checked(&self, entity: Handle) -> Option<f32> {
        let mut r = [0_u64; 4];
        unsafe {
            self.call(
                Self::K_GET_ENTITY_HEADING,
                &[entity.lo, entity.hi],
                Some(&mut r),
            )
        }
        .then(|| f32_value(r[0]))
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn heading(&self, entity: Handle) -> f32 {
        unsafe { self.heading_checked(entity) }.unwrap_or(0.0)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn camera_rotation(&self) -> Vec3 {
        let mut r = [0_u64; 4];
        if unsafe { self.call(Self::K_GET_GAMEPLAY_CAM_ROT, &[2], Some(&mut r)) } {
            unpack_vec3(&r)
        } else {
            Vec3::default()
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn set_coords_heading(
        &self,
        entity: Handle,
        position: Vec3,
        heading_radians: f32,
    ) -> bool {
        if !entity.valid() || !finite_vec3(position) || !heading_radians.is_finite() {
            return false;
        }
        let coords_ok = unsafe {
            self.call(
                Self::K_SET_ENTITY_COORDS_NO_OFFSET,
                &[
                    entity.lo,
                    entity.hi,
                    pack_xy(position.x, position.y),
                    pack_z(position.z),
                    1,
                    0,
                    0,
                    f32_bits(-1.0),
                ],
                None,
            )
        };
        let heading_ok = unsafe {
            self.call(
                Self::K_SET_ENTITY_HEADING,
                &[entity.lo, entity.hi, f32_bits(heading_radians)],
                None,
            )
        };
        coords_ok && heading_ok
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn ground_z(&self, probe: Vec3, out_z: &mut f32) -> bool {
        let mut ground = 0.0_f32;
        let mut normal = Aligned16([0.0_f32; 4]);
        let mut r = [0_u64; 4];
        let ok = unsafe {
            self.call(
                Self::K_GET_GROUND_Z,
                &[
                    pack_xy(probe.x, probe.y),
                    pack_z(probe.z),
                    (&raw mut ground) as u64,
                    normal.0.as_mut_ptr() as u64,
                ],
                Some(&mut r),
            )
        };
        if ok && r[0] != 0 && ground.is_finite() {
            *out_z = ground;
            true
        } else {
            // In particular, do not overwrite out_z on a failed probe.
            false
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn bone_index(&self, entity: Handle, bone_hash: u32) -> i32 {
        let mut r = [0_u64; 4];
        if unsafe {
            self.call(
                Self::K_GET_BONE_INDEX,
                &[entity.lo, entity.hi, u64::from(bone_hash)],
                Some(&mut r),
            )
        } {
            r[0] as i32
        } else {
            -1
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn bone_coords(&self, ped: Handle, bone_hash: u32, ok: &mut bool) -> Vec3 {
        let mut r = [0_u64; 4];
        *ok = unsafe {
            self.call(
                Self::K_GET_BONE_COORDS,
                &[ped.lo, ped.hi, u64::from(bone_hash), 0, 0],
                Some(&mut r),
            )
        };
        if *ok {
            unpack_vec3(&r)
        } else {
            Vec3::default()
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn current_weapon(&self, ped: Handle) -> u32 {
        let mut weapon = Aligned16([0_u64; 2]);
        let mut r = [0_u64; 4];
        let ok = unsafe {
            self.call(
                Self::K_GET_CURRENT_WEAPON,
                &[ped.lo, ped.hi, weapon.0.as_mut_ptr() as u64, 0, 0],
                Some(&mut r),
            )
        };
        if ok && r[0] != 0 {
            weapon.0[0] as u32
        } else {
            0
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn weapon_group(&self, weapon: u32) -> i32 {
        let mut r = [0_u64; 4];
        if unsafe { self.call(Self::K_GET_WEAPON_GROUP, &[u64::from(weapon)], Some(&mut r)) } {
            r[0] as i32
        } else {
            0
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn ammo_type(&self, ped: Handle, weapon: u32) -> i32 {
        let mut r = [0_u64; 4];
        if unsafe {
            self.call(
                Self::K_GET_AMMO_TYPE,
                &[ped.lo, ped.hi, u64::from(weapon)],
                Some(&mut r),
            )
        } {
            r[0] as i32
        } else {
            0
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn ammo(&self, ped: Handle, type_: i32) -> Option<i32> {
        if type_ == 0 {
            return None;
        }
        let mut r = [0_u64; 4];
        if !unsafe {
            self.call(
                Self::K_GET_AMMO,
                &[ped.lo, ped.hi, u64::from(type_ as u32)],
                Some(&mut r),
            )
        } {
            return None;
        }
        Some(r[0] as i32)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn set_ammo(&self, ped: Handle, type_: i32, count: i32) -> bool {
        if type_ == 0 || count < 0 || !ped.valid() {
            return false;
        }
        unsafe {
            self.call(
                Self::K_SET_AMMO,
                &[
                    ped.lo,
                    ped.hi,
                    u64::from(type_ as u32),
                    u64::from(count as u32),
                    0,
                ],
                None,
            )
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn weapon_ready(&self, ped: Handle) -> bool {
        let mut r = [0_u64; 4];
        let called = unsafe { self.call(Self::K_WEAPON_READY, &[ped.lo, ped.hi], Some(&mut r)) };
        called && r[0] != 0
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn refill_current_weapon(&self, ped: Handle) -> bool {
        ped.valid() && unsafe { self.call(Self::K_REFILL_CURRENT_WEAPON, &[ped.lo, ped.hi], None) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn clear_los(&self, from: Handle, to: Handle) -> bool {
        let mut r = [0_u64; 4];
        let called = unsafe {
            self.call(
                Self::K_CLEAR_LOS,
                &[from.lo, from.hi, to.lo, to.hi, 1, 0],
                Some(&mut r),
            )
        };
        called && r[0] != 0
    }

    /// # Safety
    /// Must be called on the title's script thread. The title-owned nearby-ped
    /// list is read only through the host's guarded memory service.
    pub unsafe fn nearby_peds(&self, ped: Handle) -> Vec<Handle> {
        let mut out = Vec::new();
        let memory = self.client.memory();
        let mut result = Aligned16([0_u64; 10]);
        let mut r = [0_u64; 4];
        if !unsafe {
            self.call(
                Self::K_GET_NEARBY_PEDS,
                &[ped.lo, ped.hi, result.0.as_mut_ptr() as u64, u64::MAX],
                Some(&mut r),
            )
        } {
            return out;
        }

        let base = result.0[0] as usize;
        if base == 0 {
            return out;
        }
        let mut count = 0_u32;
        let count_read = {
            // SAFETY: the slice covers exactly one initialized u32, every bit
            // pattern is valid for u32, and the host writes within this slice.
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(
                    (&raw mut count).cast::<u8>(),
                    std::mem::size_of::<u32>(),
                )
            };
            memory.read(base.wrapping_add(0x10), bytes)
        };
        if !count_read || count == 0 || count > 512 {
            return out;
        }

        out.reserve(count as usize);
        for index in 0..count {
            let address = base
                .wrapping_add(0x28)
                .wrapping_add((index as usize).wrapping_mul(0x10));
            let mut handle = Handle::default();
            let handle_read = {
                // SAFETY: the slice covers exactly one zeroed Handle, every bit
                // pattern is valid for its two u64 cells, and the host writes
                // within this slice. This is the original 16-byte direct read.
                let bytes = unsafe {
                    std::slice::from_raw_parts_mut(
                        (&raw mut handle).cast::<u8>(),
                        std::mem::size_of::<Handle>(),
                    )
                };
                memory.read(address, bytes)
            };
            if handle_read && handle.valid() {
                out.push(handle);
            }
        }
        out
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn freeze(&self, entity: Handle, frozen: bool) -> bool {
        unsafe { self.void_handle(Self::K_FREEZE_ENTITY, entity, frozen) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn invincible(&self, entity: Handle, value: bool) -> bool {
        unsafe { self.void_handle(Self::K_SET_INVINCIBLE, entity, value) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn can_ragdoll(&self, entity: Handle, value: bool) -> bool {
        unsafe { self.void_handle(Self::K_SET_CAN_RAGDOLL, entity, value) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn visible(&self, entity: Handle, value: bool) {
        unsafe { self.void_handle(Self::K_SET_VISIBLE, entity, value) };
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn can_be_damaged(&self, entity: Handle) -> Option<bool> {
        unsafe { self.flag_checked(Self::K_GET_CAN_BE_DAMAGED, entity) }
    }

    /// Sets the damage flag. This is the C++ overloaded `can_be_damaged` setter.
    ///
    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn set_can_be_damaged(&self, entity: Handle, value: bool) -> bool {
        unsafe { self.void_handle(Self::K_SET_CAN_BE_DAMAGED, entity, value) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn no_collision(&self, entity: Handle, other: Handle, enabled: bool) -> bool {
        entity.valid()
            && other.valid()
            && unsafe {
                self.call(
                    Self::K_NO_COLLISION,
                    &[entity.lo, entity.hi, other.lo, other.hi, enabled as u64],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn set_max_health(&self, entity: Handle, value: i32) -> bool {
        entity.valid()
            && value >= 0
            && unsafe {
                self.call(
                    Self::K_SET_MAX_HEALTH,
                    &[entity.lo, entity.hi, u64::from(value as u32)],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn set_health(&self, entity: Handle, value: i32) -> bool {
        entity.valid()
            && value >= 0
            && unsafe {
                self.call(
                    Self::K_SET_HEALTH,
                    &[entity.lo, entity.hi, u64::from(value as u32), 0, 0, 0, 0],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn mission_entity(&self, entity: Handle) -> bool {
        entity.valid()
            && unsafe {
                self.call(
                    Self::K_SET_MISSION_ENTITY,
                    &[entity.lo, entity.hi, 1, 1],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn block_events(&self, entity: Handle, value: bool) -> bool {
        unsafe { self.void_handle(Self::K_BLOCK_EVENTS, entity, value) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn keep_task(&self, entity: Handle, value: bool) -> bool {
        unsafe { self.void_handle(Self::K_KEEP_TASK, entity, value) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn clear_tasks(&self, entity: Handle) -> bool {
        entity.valid()
            && unsafe { self.call(Self::K_CLEAR_TASKS, &[entity.lo, entity.hi, 1], None) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn stand_still(&self, entity: Handle, duration_ms: i32) -> bool {
        entity.valid()
            && duration_ms >= 0
            && unsafe {
                self.call(
                    Self::K_TASK_STAND_STILL,
                    &[entity.lo, entity.hi, u64::from(duration_ms as u32)],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn time_scale(&self) -> Option<f32> {
        let mut r = [0_u64; 4];
        if !unsafe { self.call(Self::K_GET_SCRIPT_TIME_SCALE, &[], Some(&mut r)) } {
            return None;
        }
        let value = f32_value(r[0]);
        if !value.is_finite() || value < 0.0 {
            return None;
        }
        // This also normalizes negative zero to positive zero.
        Some(if value == 0.0 { 0.0 } else { value })
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn set_time_scale(&self, scale: f32) -> bool {
        if !scale.is_finite() || scale < 0.0 {
            return false;
        }
        unsafe { self.call(Self::K_SET_TIME_SCALE, &[f32_bits(scale)], None) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn disable_control(&self, control_hash: u32) {
        let _ = unsafe {
            self.call(
                Self::K_DISABLE_CONTROL,
                &[0, u64::from(control_hash), 1],
                None,
            )
        };
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn disable_firing(&self) {
        let _ = unsafe { self.call(Self::K_DISABLE_PLAYER_FIRING, &[0, 1], None) };
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn shoot_trigger(&self, shooter: Handle, position: Vec3) -> bool {
        shooter.valid()
            && finite_vec3(position)
            && unsafe {
                self.call(
                    Self::K_SHOOT_TRIGGER,
                    &[
                        shooter.lo,
                        shooter.hi,
                        pack_xy(position.x, position.y),
                        pack_z(position.z),
                        1,
                        f32_bits(-1.0),
                        0,
                        f32_bits(-1.0),
                    ],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn shoot_bullet(
        &self,
        from: Vec3,
        to: Vec3,
        damage_amount: i32,
        weapon: u32,
        owner: Handle,
        audible: bool,
    ) -> bool {
        owner.valid()
            && weapon != 0
            && damage_amount >= 0
            && finite_vec3(from)
            && finite_vec3(to)
            && unsafe {
                self.call(
                    Self::K_SHOOT_BULLET,
                    &[
                        pack_xy(from.x, from.y),
                        pack_z(from.z),
                        pack_xy(to.x, to.y),
                        pack_z(to.z),
                        u64::from(damage_amount as u32),
                        1,
                        u64::from(weapon),
                        owner.lo,
                        owner.hi,
                        audible as u64,
                        f32_bits(-1.0),
                        1,
                    ],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn damage(&self, target: Handle, amount: i32, source: Handle, weapon: u32) -> bool {
        target.valid()
            && source.valid()
            && weapon != 0
            && amount >= 0
            && unsafe {
                self.call(
                    Self::K_APPLY_DAMAGE,
                    &[
                        target.lo,
                        target.hi,
                        u64::from(amount as u32),
                        0,
                        source.lo,
                        source.hi,
                        0,
                        u64::from(weapon),
                    ],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn clear_last_damage(&self, target: Handle) -> bool {
        target.valid()
            && unsafe { self.call(Self::K_CLEAR_LAST_DAMAGE, &[target.lo, target.hi], None) }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    pub unsafe fn play_pain(&self, target: Handle) -> bool {
        target.valid()
            && unsafe {
                self.call(
                    Self::K_PLAY_PAIN,
                    &[target.lo, target.hi, 1, 0, 0, 0, 0],
                    None,
                )
            }
    }

    /// # Safety
    /// Must be called on the title's script thread. DELETE_PED and the fallback
    /// DELETE_ENTITY receive distinct, aligned, writable handle copies.
    pub unsafe fn delete_ped(&self, entity: Handle) {
        if !entity.valid() {
            return;
        }
        let mut copy = Aligned16(entity);
        let _ = unsafe { self.call(Self::K_DELETE_PED, &[(&raw mut copy.0) as u64], None) };
        if unsafe { self.exists(entity) } {
            // DELETE_PED may zero its input; the fallback needs the original
            // entity value in a fresh aligned copy.
            let mut fallback = Aligned16(entity);
            let _ =
                unsafe { self.call(Self::K_DELETE_ENTITY, &[(&raw mut fallback.0) as u64], None) };
        }
    }

    /// # Safety
    /// Must be called on the title's script thread.
    unsafe fn flag_checked(&self, hash: u64, entity: Handle) -> Option<bool> {
        if !entity.valid() {
            return Some(false);
        }
        let mut r = [0_u64; 4];
        unsafe { self.call(hash, &[entity.lo, entity.hi], Some(&mut r)) }.then(|| r[0] != 0)
    }

    unsafe fn flag(&self, hash: u64, entity: Handle) -> bool {
        unsafe { self.flag_checked(hash, entity) }.unwrap_or(false)
    }

    /// # Safety
    /// Must be called on the title's script thread.
    unsafe fn void_handle(&self, hash: u64, entity: Handle, value: bool) -> bool {
        entity.valid() && unsafe { self.call(hash, &[entity.lo, entity.hi, value as u64], None) }
    }

    const K_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
    const K_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
    const K_DECOR_GET_INT: u64 = 0x889D_0264_BB24_9D8D;
    const K_IS_ENTITY_DEAD: u64 = 0x18AF_B445_82A4_E077;
    const K_GET_ENTITY_HEALTH: u64 = 0x158C_3F08_7DC9_7878;
    const K_GET_ENTITY_MAX_HEALTH: u64 = 0x92E8_F3C3_EA28_A89F;
    const K_IS_PED_HUMAN: u64 = 0x566D_8862_467F_F9E2;
    const K_IS_PED_PLAYER: u64 = 0x7393_4974_EDAC_B3CB;
    const K_IS_PED_RAGDOLL: u64 = 0xA7E3_A4AA_B81B_1688;
    const K_IS_PED_SWIMMING: u64 = 0xED6A_4B3D_621C_D89C;
    const K_IS_PED_FALLING: u64 = 0x0E3B_205C_046D_5EFD;
    const K_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;
    const K_GET_PERSCHAR_INDEX: u64 = 0xC2AF_EF69_CD5E_1C47;
    const K_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9;
    const K_GET_ENTITY_HEADING: u64 = 0x91D0_AAF8_3DCF_226A;
    const K_GET_GAMEPLAY_CAM_ROT: u64 = 0xA7D6_A859_FDAD_2D4A;
    const K_SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53E2_5C7A_DC65_CCAE;
    const K_SET_ENTITY_HEADING: u64 = 0xBA3B_9AE4_30D4_63F9;
    const K_GET_GROUND_Z: u64 = 0x9CE6_1954_D5D6_3565;
    // Preserve the current script-native behavior exactly; this is not the
    // later pose/bone-mapping fix.
    const K_GET_BONE_INDEX: u64 = 0x3893_EDB1_4535_7016;
    const K_GET_BONE_COORDS: u64 = 0xBF17_94B1_E83F_8039;
    const K_GET_CURRENT_WEAPON: u64 = 0x465F_E2AB_C578_1BB4;
    const K_GET_WEAPON_GROUP: u64 = 0xAE66_00DA_1235_EB35;
    const K_GET_AMMO_TYPE: u64 = 0xCD94_608B_8015_2C74;
    const K_GET_AMMO: u64 = 0xAA86_B93E_C62D_DFCE;
    const K_SET_AMMO: u64 = 0xEE18_9281_A02E_1E0F;
    const K_WEAPON_READY: u64 = 0x0D0D_98B6_47F3_5D6B;
    const K_REFILL_CURRENT_WEAPON: u64 = 0x543F_AA0B_F5D5_4848;
    const K_CLEAR_LOS: u64 = 0xD2DC_5E53_0320_0848;
    const K_GET_NEARBY_PEDS: u64 = 0x8173_B594_DC07_0A03;
    const K_FREEZE_ENTITY: u64 = 0x294E_68AB_8261_0485;
    const K_SET_INVINCIBLE: u64 = 0x3BD9_0347_5A3C_78C9;
    const K_SET_CAN_RAGDOLL: u64 = 0xA95A_B1D5_4ED7_C88F;
    const K_SET_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03;
    const K_GET_CAN_BE_DAMAGED: u64 = 0x0D0F_FA02_8A20_618C;
    const K_SET_CAN_BE_DAMAGED: u64 = 0x46F1_79E0_F2F9_2ADD;
    const K_NO_COLLISION: u64 = 0x7DDC_3C72_1FC8_40F9;
    const K_SET_MAX_HEALTH: u64 = 0x7A68_274A_E991_8309;
    const K_SET_HEALTH: u64 = 0x7420_54EA_53D8_9812;
    const K_SET_MISSION_ENTITY: u64 = 0xF7D1_A791_23E6_3D77;
    const K_BLOCK_EVENTS: u64 = 0x9268_240B_6075_56B2;
    const K_KEEP_TASK: u64 = 0xF043_FD10_68E2_C789;
    const K_CLEAR_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
    const K_TASK_STAND_STILL: u64 = 0x126C_E6A6_6E64_1EC1;
    const K_SET_TIME_SCALE: u64 = 0xAF7A_B7A9_697D_509F;
    // Statically verified for 1.0.2.1: this reads the same script-time-scale
    // global written by SET_TIME_SCALE (RVA 0x03E87A10 versus 0x03E91720).
    const K_GET_SCRIPT_TIME_SCALE: u64 = 0xAC6F_A543_38A2_1472;
    const K_DISABLE_CONTROL: u64 = 0xF863_0943_0166_4992;
    const K_DISABLE_PLAYER_FIRING: u64 = 0x2A06_0376_D68F_6D60;
    const K_SHOOT_TRIGGER: u64 = 0xEAAB_194F_B3A8_0D82;
    const K_SHOOT_BULLET: u64 = 0x389F_90D3_7989_AB34;
    const K_APPLY_DAMAGE: u64 = 0x29C0_E72B_968E_A831;
    const K_CLEAR_LAST_DAMAGE: u64 = 0xB231_02F0_44E6_5382;
    const K_PLAY_PAIN: u64 = 0xFC75_A313_4365_1E99;
    const K_DELETE_PED: u64 = 0x066C_9A3A_33F1_0EBF;
    const K_DELETE_ENTITY: u64 = 0x42E6_5B68_B32C_7387;
}

#[cfg(test)]
mod tests {
    use super::*;

    // Keep expected hashes independent of the associated constants under test.
    const DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914;
    const DECOR_GET_INT: u64 = 0x889D_0264_BB24_9D8D;
    const GET_ENTITY_MAX_HEALTH: u64 = 0x92E8_F3C3_EA28_A89F;
    const GET_AMMO: u64 = 0xAA86_B93E_C62D_DFCE;
    const GET_NEARBY_PEDS: u64 = 0x8173_B594_DC07_0A03;
    const CLEAR_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
    const SET_TIME_SCALE: u64 = 0xAF7A_B7A9_697D_509F;
    const GET_SCRIPT_TIME_SCALE: u64 = 0xAC6F_A543_38A2_1472;
    const DELETE_PED: u64 = 0x066C_9A3A_33F1_0EBF;
    const DELETE_ENTITY: u64 = 0x42E6_5B68_B32C_7387;
    const CALL_HASH: u64 = 0x0123_4567_89AB_CDEF;
    const NEARBY_BASE: usize = 0x1000_0000;

    #[derive(Debug)]
    struct Invocation {
        hash: u64,
        arg_count: usize,
        args: [u64; 32],
        result_cap: usize,
        results_before: [u64; 4],
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct ObservedHandle {
        address: usize,
        value: Handle,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct MemoryRead {
        address: usize,
        len: usize,
    }

    #[derive(Default)]
    struct MockState {
        calls: Vec<Invocation>,
        fail_hash: u64,
        custom_results: Option<[u64; 4]>,
        force_exists: bool,
        zero_delete_ped: bool,
        delete_ped_handles: Vec<ObservedHandle>,
        delete_entity_handles: Vec<ObservedHandle>,
        nearby_base: usize,
        memory_count: u32,
        memory_handles: Vec<Handle>,
        fail_count_read: bool,
        fail_handle_index: Option<usize>,
        memory_reads: Vec<MemoryRead>,
    }

    struct MockHarness {
        state: Box<MockState>,
    }

    impl MockHarness {
        fn new() -> Self {
            Self {
                state: Box::new(MockState::default()),
            }
        }

        fn natives(&mut self) -> Natives {
            let context = std::ptr::from_mut(&mut *self.state) as usize;
            Natives::from_mock(MockClient {
                context,
                invoke: mock_invoke,
                read: mock_read,
            })
        }

        fn last_call(&self) -> &Invocation {
            self.state.calls.last().expect("expected a native call")
        }
    }

    fn assert_call(call: &Invocation, hash: u64, args: &[u64]) {
        assert_eq!(call.hash, hash);
        assert_eq!(call.arg_count, args.len());
        assert_eq!(&call.args[..args.len()], args);
        assert!(
            call.args[args.len()..].iter().all(|&cell| cell == 0),
            "argument storage must be zero-filled through all 32 cells"
        );
        assert_eq!(call.result_cap, 4);
    }

    unsafe fn observe_handle(
        state: &mut MockState,
        args: &[u64; 32],
        arg_count: usize,
        delete_ped: bool,
    ) {
        if arg_count != 1 {
            return;
        }
        let address = args[0] as usize;
        if address == 0 || !address.is_multiple_of(std::mem::align_of::<Handle>()) {
            return;
        }

        // SAFETY: the wrapper supplies a live, writable, aligned Handle copy for
        // both deletion natives. The mock only accesses it during that call.
        let value = unsafe { *(address as *const Handle) };
        let observed = ObservedHandle { address, value };
        if delete_ped {
            state.delete_ped_handles.push(observed);
            if state.zero_delete_ped {
                // SAFETY: same live deletion buffer as the read above.
                unsafe { *(address as *mut Handle) = Handle::default() };
            }
        } else {
            state.delete_entity_handles.push(observed);
        }
    }

    unsafe extern "C" fn mock_invoke(
        context: usize,
        hash: u64,
        args: *const u64,
        arg_count: usize,
        results: *mut u64,
        result_cap: usize,
    ) -> bool {
        if context == 0 || args.is_null() || results.is_null() {
            return false;
        }
        // SAFETY: MockHarness keeps this state boxed and alive for every call.
        let state = unsafe { &mut *(context as *mut MockState) };
        let mut argument_cells = [0_u64; 32];
        let mut results_before = [0_u64; 4];
        // SAFETY: Natives::call always supplies 32 argument cells and four
        // result cells, including for discarded results.
        unsafe {
            std::ptr::copy_nonoverlapping(args, argument_cells.as_mut_ptr(), 32);
            std::ptr::copy_nonoverlapping(results, results_before.as_mut_ptr(), 4);
        }
        state.calls.push(Invocation {
            hash,
            arg_count,
            args: argument_cells,
            result_cap,
            results_before,
        });

        if hash == state.fail_hash {
            return false;
        }

        match hash {
            GET_ENTITY_MAX_HEALTH => unsafe { *results = 2000 },
            DECOR_GET_INT => unsafe { *results = 0x4755_4E31 },
            GET_AMMO => unsafe { *results = 7 },
            GET_SCRIPT_TIME_SCALE => unsafe { *results = f32_bits(0.75) },
            DOES_ENTITY_EXIST => unsafe { *results = u64::from(state.force_exists) },
            DELETE_PED => unsafe { observe_handle(state, &argument_cells, arg_count, true) },
            DELETE_ENTITY => unsafe { observe_handle(state, &argument_cells, arg_count, false) },
            GET_NEARBY_PEDS => {
                if arg_count == 4 {
                    let output = argument_cells[2] as usize;
                    if output != 0 && output.is_multiple_of(std::mem::align_of::<u64>()) {
                        // SAFETY: the nearby-ped wrapper supplies its live result array.
                        unsafe { *(output as *mut u64) = state.nearby_base as u64 };
                    }
                }
                unsafe { *results = u64::from(state.memory_count) };
            }
            _ => {}
        }

        if let Some(custom) = state.custom_results {
            // SAFETY: the synchronous result buffer has exactly four cells.
            unsafe { std::ptr::copy_nonoverlapping(custom.as_ptr(), results, 4) };
        }
        true
    }

    unsafe extern "C" fn mock_read(
        context: usize,
        address: usize,
        out: *mut u8,
        len: usize,
    ) -> bool {
        if context == 0 {
            return false;
        }
        // SAFETY: MockHarness keeps this state boxed and alive for every read.
        let state = unsafe { &mut *(context as *mut MockState) };
        state.memory_reads.push(MemoryRead { address, len });
        if out.is_null() {
            return false;
        }

        let base = state.nearby_base;
        if address == base.wrapping_add(0x10) && len == std::mem::size_of::<u32>() {
            if state.fail_count_read {
                return false;
            }
            let bytes = state.memory_count.to_ne_bytes();
            // SAFETY: the caller supplied a four-byte output slice.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
            return true;
        }

        let handle_base = base.wrapping_add(0x28);
        let Some(offset) = address.checked_sub(handle_base) else {
            return false;
        };
        if len != std::mem::size_of::<Handle>() || offset % 0x10 != 0 {
            return false;
        }
        let index = offset / 0x10;
        if state.fail_handle_index == Some(index) {
            return false;
        }
        let Some(handle) = state.memory_handles.get(index).copied() else {
            return false;
        };
        let mut bytes = [0_u8; 16];
        bytes[..8].copy_from_slice(&handle.lo.to_ne_bytes());
        bytes[8..].copy_from_slice(&handle.hi.to_ne_bytes());
        // SAFETY: the caller supplied a 16-byte Handle output slice.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len()) };
        true
    }

    #[test]
    fn exact_max_health_and_clear_task_arguments() {
        let mut mock = MockHarness::new();
        let natives = mock.natives();
        let ped = Handle {
            lo: 0x1111,
            hi: 0x2222,
        };

        assert_eq!(unsafe { natives.max_health(ped) }, Some(2000));
        assert_call(mock.last_call(), GET_ENTITY_MAX_HEALTH, &[ped.lo, ped.hi]);

        unsafe { natives.clear_tasks(ped) };
        assert_call(mock.last_call(), CLEAR_TASKS, &[ped.lo, ped.hi, 1]);
    }

    #[test]
    fn checked_queries_distinguish_invocation_failure_from_observed_values() {
        let mut mock = MockHarness::new();
        let natives = mock.natives();
        let ped = Handle {
            lo: 0x1111,
            hi: 0x2222,
        };

        assert_eq!(unsafe { natives.exists_checked(ped) }, Some(false));
        mock.state.force_exists = true;
        assert_eq!(unsafe { natives.exists_checked(ped) }, Some(true));
        mock.state.fail_hash = Natives::K_DOES_ENTITY_EXIST;
        assert_eq!(unsafe { natives.exists_checked(ped) }, None);
        mock.state.fail_hash = 0;

        assert_eq!(unsafe { natives.dead_checked(ped) }, Some(false));
        mock.state.custom_results = Some([1, 0, 0, 0]);
        assert_eq!(unsafe { natives.dead_checked(ped) }, Some(true));
        mock.state.fail_hash = Natives::K_IS_ENTITY_DEAD;
        assert_eq!(unsafe { natives.dead_checked(ped) }, None);
        mock.state.fail_hash = 0;
        mock.state.custom_results = None;

        assert_eq!(unsafe { natives.health(ped) }, Some(0));
        mock.state.fail_hash = Natives::K_GET_ENTITY_HEALTH;
        assert_eq!(unsafe { natives.health(ped) }, None);
        mock.state.fail_hash = Natives::K_GET_ENTITY_MAX_HEALTH;
        assert_eq!(unsafe { natives.max_health(ped) }, None);
        mock.state.fail_hash = 0;

        mock.state.custom_results = Some([1, 0, 0, 0]);
        assert_eq!(unsafe { natives.can_be_damaged(ped) }, Some(true));
        mock.state.fail_hash = Natives::K_GET_CAN_BE_DAMAGED;
        assert_eq!(unsafe { natives.can_be_damaged(ped) }, None);
        mock.state.fail_hash = 0;

        mock.state.custom_results = Some([pack_xy(1.25, -2.5), f32_bits(3.75), f32_bits(0.5), 0]);
        let coords = unsafe { natives.coords_checked(ped) }.unwrap();
        assert_eq!(coords.x, 1.25);
        assert_eq!(coords.y, -2.5);
        assert_eq!(coords.z, 3.75);
        mock.state.custom_results = Some([f32_bits(0.5), 0, 0, 0]);
        assert_eq!(unsafe { natives.heading_checked(ped) }, Some(0.5));
        mock.state.fail_hash = Natives::K_GET_ENTITY_COORDS;
        assert_eq!(unsafe { natives.coords_checked(ped) }, None);
        mock.state.fail_hash = Natives::K_GET_ENTITY_HEADING;
        assert_eq!(unsafe { natives.heading_checked(ped) }, None);
    }

    #[test]
    fn shot_and_restoration_mutations_propagate_invocation_failure() {
        let mut mock = MockHarness::new();
        let natives = mock.natives();
        let ped = Handle {
            lo: 0x1111,
            hi: 0x2222,
        };
        let other = Handle {
            lo: 0x3333,
            hi: 0x4444,
        };
        let position = Vec3 {
            x: 1.0,
            y: 2.0,
            z: 3.0,
        };

        assert!(unsafe { natives.shoot_trigger(ped, position) });
        mock.state.fail_hash = Natives::K_SHOOT_TRIGGER;
        assert!(!unsafe { natives.shoot_trigger(ped, position) });
        mock.state.fail_hash = Natives::K_SHOOT_BULLET;
        assert!(!unsafe { natives.shoot_bullet(position, position, 10, 7, ped, true) });
        mock.state.fail_hash = Natives::K_APPLY_DAMAGE;
        assert!(!unsafe { natives.damage(other, 10, ped, 7) });
        mock.state.fail_hash = Natives::K_SET_HEALTH;
        assert!(!unsafe { natives.set_health(other, 0) });
        mock.state.fail_hash = Natives::K_SET_MAX_HEALTH;
        assert!(!unsafe { natives.set_max_health(other, 2000) });
        mock.state.fail_hash = Natives::K_SET_AMMO;
        assert!(!unsafe { natives.set_ammo(ped, 9, 16) });
        mock.state.fail_hash = Natives::K_SET_ENTITY_COORDS_NO_OFFSET;
        assert!(!unsafe { natives.set_coords_heading(ped, position, 0.25) });
        mock.state.fail_hash = Natives::K_SET_ENTITY_HEADING;
        assert!(!unsafe { natives.set_coords_heading(ped, position, 0.25) });
        mock.state.fail_hash = 0;

        let call_count = mock.state.calls.len();
        assert!(!unsafe {
            natives.shoot_trigger(
                ped,
                Vec3 {
                    x: f32::NAN,
                    y: 0.0,
                    z: 0.0,
                },
            )
        });
        assert!(!unsafe { natives.set_health(ped, -1) });
        assert!(!unsafe { natives.set_ammo(ped, 9, -1) });
        assert_eq!(mock.state.calls.len(), call_count);
    }

    #[test]
    fn exact_decor_arguments() {
        let mut mock = MockHarness::new();
        let natives = mock.natives();
        let ped = Handle {
            lo: 0x1111,
            hi: 0x2222,
        };
        let mut value = -1;

        assert!(unsafe { natives.decor_int(ped, 0x1234_5678, &mut value) });
        assert_eq!(value, 0x4755_4E31);
        assert_call(
            mock.last_call(),
            DECOR_GET_INT,
            &[ped.lo, ped.hi, 0x1234_5678],
        );
    }

    #[test]
    fn delete_fallback_uses_a_fresh_aligned_handle() {
        let mut mock = MockHarness::new();
        mock.state.force_exists = true;
        mock.state.zero_delete_ped = true;
        let natives = mock.natives();
        let ped = Handle {
            lo: 0x0123_4567_89AB_CDEF,
            hi: 0xFEDC_BA98_7654_3210,
        };

        unsafe { natives.delete_ped(ped) };

        assert_eq!(mock.state.calls.len(), 3);
        assert_eq!(mock.state.delete_ped_handles.len(), 1);
        assert_eq!(mock.state.delete_entity_handles.len(), 1);
        let deleted = mock.state.delete_ped_handles[0];
        let fallback = mock.state.delete_entity_handles[0];
        assert_eq!(deleted.value, ped);
        assert_eq!(fallback.value, ped);
        assert!(fallback.value.valid());
        assert_ne!(deleted.address, fallback.address);
        assert_eq!(deleted.address & 0x0F, 0);
        assert_eq!(fallback.address & 0x0F, 0);
        assert_call(&mock.state.calls[0], DELETE_PED, &[deleted.address as u64]);
        assert_call(&mock.state.calls[1], DOES_ENTITY_EXIST, &[ped.lo, ped.hi]);
        assert_call(
            &mock.state.calls[2],
            DELETE_ENTITY,
            &[fallback.address as u64],
        );
    }

    #[test]
    fn ammo_failure_is_distinct_from_zero_and_invalid_type() {
        let mut mock = MockHarness::new();
        let natives = mock.natives();
        let ped = Handle {
            lo: 0x1111,
            hi: 0x2222,
        };

        assert_eq!(unsafe { natives.ammo(ped, 42) }, Some(7));
        assert_call(mock.last_call(), GET_AMMO, &[ped.lo, ped.hi, 42]);

        mock.state.custom_results = Some([0; 4]);
        mock.state.fail_hash = GET_AMMO;
        assert_eq!(unsafe { natives.ammo(ped, 42) }, None);
        assert_call(mock.last_call(), GET_AMMO, &[ped.lo, ped.hi, 42]);

        mock.state.fail_hash = 0;
        assert_eq!(unsafe { natives.ammo(ped, 42) }, Some(0));
        let call_count = mock.state.calls.len();
        assert_eq!(unsafe { natives.ammo(ped, 0) }, None);
        assert_eq!(mock.state.calls.len(), call_count);
    }

    #[test]
    fn time_scale_hashes_arguments_and_invalid_input_suppression() {
        let mut mock = MockHarness::new();
        let natives = mock.natives();

        assert_eq!(unsafe { natives.time_scale() }, Some(0.75));
        assert_call(mock.last_call(), GET_SCRIPT_TIME_SCALE, &[]);
        assert!(unsafe { natives.set_time_scale(0.35) });
        assert_call(mock.last_call(), SET_TIME_SCALE, &[f32_bits(0.35)]);

        let previous_hash = mock.last_call().hash;
        let call_count = mock.state.calls.len();
        for invalid in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!unsafe { natives.set_time_scale(invalid) });
            assert_eq!(mock.state.calls.len(), call_count);
            assert_eq!(mock.last_call().hash, previous_hash);
        }
    }

    #[test]
    fn time_scale_rejects_failed_or_invalid_results() {
        let mut mock = MockHarness::new();
        let natives = mock.natives();

        mock.state.fail_hash = GET_SCRIPT_TIME_SCALE;
        assert_eq!(unsafe { natives.time_scale() }, None);
        mock.state.fail_hash = 0;
        for invalid in [-0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            mock.state.custom_results = Some([f32_bits(invalid), 0, 0, 0]);
            assert_eq!(unsafe { natives.time_scale() }, None);
        }

        mock.state.custom_results = Some([f32_bits(-0.0), 0, 0, 0]);
        assert_eq!(
            unsafe { natives.time_scale() }.map(|value| value.to_bits()),
            Some(0.0_f32.to_bits())
        );
    }

    #[test]
    fn call_uses_four_result_cells_and_preserves_failure_inputs() {
        let mut mock = MockHarness::new();
        let expected = [0x11, 0x22, 0x33, 0x44];
        mock.state.custom_results = Some(expected);
        let natives = mock.natives();

        let mut results = [u64::MAX; 4];
        assert!(unsafe { natives.call(CALL_HASH, &[1, 2, 3], Some(&mut results)) });
        assert_eq!(results, expected);
        assert_call(mock.last_call(), CALL_HASH, &[1, 2, 3]);
        assert_eq!(mock.last_call().results_before, [u64::MAX; 4]);

        assert!(unsafe { natives.call(CALL_HASH, &[], None) });
        assert_call(mock.last_call(), CALL_HASH, &[]);
        assert_eq!(mock.last_call().results_before, [0; 4]);

        let call_count = mock.state.calls.len();
        assert!(!unsafe { natives.call(CALL_HASH, &[0_u64; 33], None) });
        assert_eq!(mock.state.calls.len(), call_count);

        mock.state.fail_hash = CALL_HASH;
        let sentinel = [0xDEAD_BEEF; 4];
        let mut results = sentinel;
        assert!(!unsafe { natives.call(CALL_HASH, &[9], Some(&mut results)) });
        assert_eq!(results, sentinel);
        assert_eq!(mock.last_call().results_before, sentinel);
    }

    #[test]
    fn nearby_peds_uses_guarded_reads_and_skips_failed_or_invalid_handles() {
        let mut mock = MockHarness::new();
        let handles = [
            Handle {
                lo: 0x1111,
                hi: 0x2222,
            },
            Handle {
                lo: 0x3333,
                hi: 0x4444,
            },
            Handle {
                lo: 0x5555,
                hi: 0x6666,
            },
            Handle {
                lo: 0x7777,
                hi: 0x8888,
            },
        ];
        mock.state.nearby_base = NEARBY_BASE;
        mock.state.memory_count = 4;
        mock.state.memory_handles = vec![handles[0], handles[1], Handle::default(), handles[3]];
        mock.state.fail_handle_index = Some(1);
        let natives = mock.natives();
        let ped = Handle {
            lo: 0xAAAA,
            hi: 0xBBBB,
        };

        let nearby = unsafe { natives.nearby_peds(ped) };

        assert_eq!(nearby, vec![handles[0], handles[3]]);
        assert_eq!(mock.state.calls.len(), 1);
        let result_address = mock.last_call().args[2] as usize;
        assert_eq!(result_address & 0x0F, 0);
        assert_call(
            mock.last_call(),
            GET_NEARBY_PEDS,
            &[ped.lo, ped.hi, result_address as u64, u64::MAX],
        );
        let mut expected_reads = vec![MemoryRead {
            address: NEARBY_BASE + 0x10,
            len: 4,
        }];
        for index in 0..4 {
            expected_reads.push(MemoryRead {
                address: NEARBY_BASE + 0x28 + index * 0x10,
                len: 16,
            });
        }
        assert_eq!(mock.state.memory_reads, expected_reads);
    }

    #[test]
    fn nearby_peds_stops_after_native_count_or_bounds_failure() {
        let mut mock = MockHarness::new();
        mock.state.nearby_base = NEARBY_BASE;
        mock.state.memory_count = 1;
        mock.state.memory_handles = vec![Handle { lo: 1, hi: 2 }];
        mock.state.fail_count_read = true;
        let natives = mock.natives();
        let ped = Handle { lo: 1, hi: 0 };

        assert!(unsafe { natives.nearby_peds(ped) }.is_empty());
        assert_eq!(
            mock.state.memory_reads,
            vec![MemoryRead {
                address: NEARBY_BASE + 0x10,
                len: 4,
            }]
        );

        mock.state.memory_reads.clear();
        mock.state.fail_hash = GET_NEARBY_PEDS;
        assert!(unsafe { natives.nearby_peds(ped) }.is_empty());
        assert!(mock.state.memory_reads.is_empty());

        mock.state.fail_hash = 0;
        mock.state.fail_count_read = false;
        mock.state.memory_count = 513;
        assert!(unsafe { natives.nearby_peds(ped) }.is_empty());
        assert_eq!(
            mock.state.memory_reads,
            vec![MemoryRead {
                address: NEARBY_BASE + 0x10,
                len: 4,
            }]
        );
    }

    #[test]
    fn float_cells_preserve_bits_and_ignore_high_halves() {
        for value in [0.0, -0.0, 1.25, -99.5, f32::INFINITY, f32::NAN] {
            let cell = f32_bits(value);
            assert_eq!(cell >> 32, 0);
            assert_eq!(f32_value(cell).to_bits(), value.to_bits());
            assert_eq!(
                f32_value(cell | 0xDEAD_BEEF_0000_0000).to_bits(),
                value.to_bits()
            );
        }
        assert_eq!(f32_bits(-1.0), 0xBF80_0000);
    }

    #[test]
    fn vector_packing_uses_the_original_result_cells() {
        let xy = pack_xy(1.25, -2.5);
        assert_eq!(xy, 0xC020_0000_3FA0_0000);
        assert_eq!(pack_z(-0.0), 0x8000_0000);
        assert_eq!(pack_z(3.75) >> 32, 0);

        let results = [
            xy,
            f32_bits(3.75) | 0xA5A5_A5A5_0000_0000,
            u64::MAX,
            0x0123_4567_89AB_CDEF,
        ];
        let value = unpack_vec3(&results);
        assert_eq!(value.x.to_bits(), 1.25_f32.to_bits());
        assert_eq!(value.y.to_bits(), (-2.5_f32).to_bits());
        assert_eq!(value.z.to_bits(), 3.75_f32.to_bits());
    }

    #[test]
    fn joaat_matches_known_hashes_and_ascii_case_folding() {
        const SKEL_HEAD: u32 = joaat(b"SKEL_Head");

        assert_eq!(joaat(b""), 0);
        assert_eq!(joaat(b"a"), 0xCA2E_9442);
        assert_eq!(joaat(b"A"), 0xCA2E_9442);
        assert_eq!(joaat(b"player"), 0x6F07_83F5);
        assert_eq!(joaat(b"PLAYER"), 0x6F07_83F5);
        assert_eq!(joaat(b"INPUT_ATTACK"), 0x07CE_1E61);
        assert_eq!(SKEL_HEAD, 0x34C5_3E77);
        assert_eq!(joaat(b"SKEL_R_Hand"), 0xB35A_BA83);
        assert_eq!(joaat(b"AbZ"), joaat(b"aBz"));
        assert_eq!(joaat(b"AbZ"), 0x5FD0_04DF);
    }

    #[test]
    fn joaat_hashes_arbitrary_bytes_and_wraps_like_u32() {
        assert_eq!(joaat(&[0x41, 0x5A, 0xC0, 0xFF]), 0xE923_B532);
        assert_ne!(joaat(&[0xC0]), joaat(&[0xE0]));
        assert_eq!(joaat(&[b'A'; 1024]), 0xF081_5B61);

        let all_bytes: Vec<u8> = (0_u8..=u8::MAX).collect();
        assert_eq!(joaat(&all_bytes), 0xA442_48DB);
    }
}
