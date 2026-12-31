//! Cooperative ownership of the game's script time scale.
//!
//! Get/set callbacks correspond to the original `noexcept` callbacks and must
//! not panic.  A changed or unreadable current value makes the owner inactive
//! so cleanup cannot overwrite a newer value from the game or another mod.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeScaleResult {
    Inactive,
    Unchanged,
    Written,
    ExternalChange,
    Invalid,
    WriteFailed,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TimeScaleOwner {
    baseline: Option<f32>,
    last: Option<f32>,
    active: bool,
}

impl TimeScaleOwner {
    pub fn new() -> Self {
        Self::default()
    }

    /// Resets any previous ownership before sampling the new baseline.
    pub fn begin<Get>(&mut self, get: Get) -> bool
    where
        Get: FnOnce() -> Option<f32>,
    {
        self.reset();
        let current = get();
        if !Self::valid(current) {
            return false;
        }
        self.baseline = current;
        self.last = current;
        self.active = true;
        true
    }

    pub fn update<Get, Set>(&mut self, factor: f32, mut get: Get, mut set: Set) -> TimeScaleResult
    where
        Get: FnMut() -> Option<f32>,
        Set: FnMut(f32) -> bool,
    {
        if !self.active {
            return TimeScaleResult::Inactive;
        }
        let (Some(baseline), Some(last)) = (self.baseline, self.last) else {
            return TimeScaleResult::Inactive;
        };

        let current = get();
        if !Self::valid(current) {
            self.active = false;
            return TimeScaleResult::Invalid;
        }
        if current != Some(last) {
            self.active = false;
            return TimeScaleResult::ExternalChange;
        }

        let desired = baseline * factor;
        if !factor.is_finite() || factor < 0.0 || !desired.is_finite() || desired < 0.0 {
            self.active = false;
            return TimeScaleResult::Invalid;
        }
        if current == Some(desired) {
            return TimeScaleResult::Unchanged;
        }
        if !set(desired) {
            self.active = false;
            return TimeScaleResult::WriteFailed;
        }

        let verified = get();
        if !Self::valid(verified) || verified != Some(desired) {
            self.active = false;
            return TimeScaleResult::WriteFailed;
        }
        self.last = Some(desired);
        TimeScaleResult::Written
    }

    /// Attempts to restore the baseline, then releases ownership regardless of
    /// the result.  In particular, an external/newer value is never overwritten
    /// by a later cleanup call.
    pub fn restore<Get, Set>(&mut self, get: Get, set: Set) -> TimeScaleResult
    where
        Get: FnMut() -> Option<f32>,
        Set: FnMut(f32) -> bool,
    {
        let result = self.update(1.0, get, set);
        self.reset();
        result
    }

    pub fn reset(&mut self) {
        self.baseline = None;
        self.last = None;
        self.active = false;
    }

    pub fn active(&self) -> bool {
        self.active
    }

    pub fn baseline(&self) -> Option<f32> {
        self.baseline
    }

    pub fn last(&self) -> Option<f32> {
        self.last
    }

    fn valid(value: Option<f32>) -> bool {
        match value {
            Some(value) => value.is_finite() && value >= 0.0,
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct FakeTimeScale {
        current: Cell<Option<f32>>,
        get_ok: Cell<bool>,
        set_ok: Cell<bool>,
        verify_ok: Cell<bool>,
        failed_get_calls: RefCell<Vec<usize>>,
        gets: Cell<usize>,
        writes: RefCell<Vec<f32>>,
    }

    impl FakeTimeScale {
        fn new(current: f32) -> Self {
            Self {
                current: Cell::new(Some(current)),
                get_ok: Cell::new(true),
                set_ok: Cell::new(true),
                verify_ok: Cell::new(true),
                failed_get_calls: RefCell::new(Vec::new()),
                gets: Cell::new(0),
                writes: RefCell::new(Vec::new()),
            }
        }

        fn get(&self) -> Option<f32> {
            let call = self.gets.get();
            self.gets.set(call + 1);
            if !self.get_ok.get() || self.failed_get_calls.borrow().contains(&call) {
                None
            } else {
                self.current.get()
            }
        }

        fn set(&self, value: f32) -> bool {
            self.writes.borrow_mut().push(value);
            if self.set_ok.get() {
                self.current
                    .set(Some(if self.verify_ok.get() { value } else { 0.125 }));
            }
            self.set_ok.get()
        }

        fn writes(&self) -> Vec<f32> {
            self.writes.borrow().clone()
        }
    }

    fn update(owner: &mut TimeScaleOwner, fake: &FakeTimeScale, factor: f32) -> TimeScaleResult {
        owner.update(factor, || fake.get(), |value| fake.set(value))
    }

    fn restore(owner: &mut TimeScaleOwner, fake: &FakeTimeScale) -> TimeScaleResult {
        owner.restore(|| fake.get(), |value| fake.set(value))
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.00001
    }

    #[test]
    fn baseline_update_zero_and_restore_match_cpp() {
        let fake = FakeTimeScale::new(0.8);
        let mut owner = TimeScaleOwner::new();
        assert!(owner.begin(|| fake.get()));
        assert!(owner.active());
        assert!(near(owner.baseline().unwrap(), 0.8));
        assert!(near(owner.last().unwrap(), 0.8));

        assert_eq!(update(&mut owner, &fake, 1.0), TimeScaleResult::Unchanged);
        assert!(fake.writes().is_empty());
        assert_eq!(update(&mut owner, &fake, 0.35), TimeScaleResult::Written);
        assert_eq!(fake.writes().len(), 1);
        assert!(near(fake.writes()[0], 0.28));
        assert!(near(owner.baseline().unwrap(), 0.8));
        assert!(near(owner.last().unwrap(), 0.28));

        assert_eq!(update(&mut owner, &fake, 0.0), TimeScaleResult::Written);
        assert_eq!(fake.writes().len(), 2);
        assert_eq!(fake.writes()[1], 0.0);
        assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Written);
        assert_eq!(fake.writes().len(), 3);
        assert!(near(fake.writes()[2], 0.8));
        assert!(!owner.active());
        assert_eq!(owner.baseline(), None);
        assert_eq!(owner.last(), None);
    }

    #[test]
    fn external_change_is_never_overwritten() {
        let fake = FakeTimeScale::new(1.0);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(update(&mut owner, &fake, 0.35), TimeScaleResult::Written);
        assert_eq!(fake.writes().len(), 1);

        fake.current.set(Some(0.5));
        assert_eq!(
            update(&mut owner, &fake, 1.0),
            TimeScaleResult::ExternalChange
        );
        assert!(!owner.active());
        assert_eq!(fake.writes().len(), 1);
        assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Inactive);
        assert_eq!(fake.current.get(), Some(0.5));
        assert_eq!(fake.writes().len(), 1);
        assert_eq!(owner.baseline(), None);
        assert_eq!(owner.last(), None);
    }

    #[test]
    fn external_change_before_first_write_is_fail_closed() {
        let fake = FakeTimeScale::new(0.7);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        fake.current.set(Some(0.4));
        assert_eq!(
            update(&mut owner, &fake, 0.35),
            TimeScaleResult::ExternalChange
        );
        assert_eq!(fake.current.get(), Some(0.4));
        assert!(fake.writes().is_empty());
        assert!(!owner.active());
        assert_eq!(owner.baseline(), Some(0.7));
        assert_eq!(owner.last(), Some(0.7));
    }

    #[test]
    fn begin_rejects_unreadable_and_invalid_values_and_resets_old_state() {
        let fake = FakeTimeScale::new(0.8);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));

        for invalid in [
            None,
            Some(f32::NAN),
            Some(f32::INFINITY),
            Some(f32::NEG_INFINITY),
            Some(-0.01),
        ] {
            fake.current.set(invalid);
            assert!(!owner.begin(|| fake.get()), "accepted {invalid:?}");
            assert!(!owner.active());
            assert_eq!(owner.baseline(), None);
            assert_eq!(owner.last(), None);
        }

        fake.current.set(Some(1.0));
        fake.get_ok.set(false);
        assert!(!owner.begin(|| fake.get()));
        let gets_after_begin = fake.gets.get();
        assert_eq!(update(&mut owner, &fake, 0.35), TimeScaleResult::Inactive);
        assert_eq!(fake.gets.get(), gets_after_begin);
        assert!(fake.writes().is_empty());
    }

    #[test]
    fn negative_zero_baseline_is_valid_like_cpp_comparisons() {
        let fake = FakeTimeScale::new(-0.0);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert!(owner.baseline().unwrap().is_sign_negative());
        assert_eq!(update(&mut owner, &fake, 1.0), TimeScaleResult::Unchanged);
        assert!(owner.active());
        assert!(fake.writes().is_empty());
    }

    #[test]
    fn inactive_update_does_not_invoke_either_callback() {
        let mut owner = TimeScaleOwner::default();
        let result = owner.update(
            0.5,
            || -> Option<f32> { panic!("inactive get called") },
            |_: f32| -> bool { panic!("inactive set called") },
        );
        assert_eq!(result, TimeScaleResult::Inactive);
        assert_eq!(
            restore(&mut owner, &FakeTimeScale::new(1.0)),
            TimeScaleResult::Inactive
        );
    }

    #[test]
    fn unreadable_or_invalid_current_deactivates_without_losing_diagnostics() {
        for invalid in [None, Some(f32::NAN), Some(f32::INFINITY), Some(-1.0)] {
            let fake = FakeTimeScale::new(1.0);
            let mut owner = TimeScaleOwner::default();
            assert!(owner.begin(|| fake.get()));
            fake.current.set(invalid);
            assert_eq!(update(&mut owner, &fake, 0.35), TimeScaleResult::Invalid);
            assert!(!owner.active());
            assert_eq!(owner.baseline(), Some(1.0));
            assert_eq!(owner.last(), Some(1.0));
            assert!(fake.writes().is_empty());
            assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Inactive);
            assert_eq!(owner.baseline(), None);
            assert_eq!(owner.last(), None);
        }
    }

    #[test]
    fn external_change_check_precedes_factor_validation() {
        let fake = FakeTimeScale::new(1.0);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        fake.current.set(Some(0.5));
        assert_eq!(
            update(&mut owner, &fake, f32::NAN),
            TimeScaleResult::ExternalChange
        );
        assert!(fake.writes().is_empty());
        assert!(!owner.active());
    }

    #[test]
    fn invalid_factors_and_overflow_fail_without_writing() {
        for factor in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.01] {
            let fake = FakeTimeScale::new(1.0);
            let mut owner = TimeScaleOwner::default();
            assert!(owner.begin(|| fake.get()));
            assert_eq!(update(&mut owner, &fake, factor), TimeScaleResult::Invalid);
            assert!(fake.writes().is_empty());
            assert!(!owner.active());
            assert_eq!(owner.baseline(), Some(1.0));
            assert_eq!(owner.last(), Some(1.0));
        }

        let fake = FakeTimeScale::new(f32::MAX);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(update(&mut owner, &fake, 2.0), TimeScaleResult::Invalid);
        assert!(fake.writes().is_empty());
        assert!(!owner.active());
    }

    #[test]
    fn zero_baseline_is_unchanged_and_remains_active() {
        let fake = FakeTimeScale::new(0.0);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(update(&mut owner, &fake, 0.35), TimeScaleResult::Unchanged);
        assert!(fake.writes().is_empty());
        assert_eq!(fake.current.get(), Some(0.0));
        assert!(owner.active());
        assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Unchanged);
        assert!(!owner.active());
        assert_eq!(owner.baseline(), None);
    }

    #[test]
    fn unchanged_update_reads_once_and_never_writes_or_verifies() {
        let fake = FakeTimeScale::new(0.8);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(update(&mut owner, &fake, 1.0), TimeScaleResult::Unchanged);
        assert_eq!(fake.gets.get(), 2);
        assert!(fake.writes().is_empty());
        assert!(owner.active());
        assert_eq!(owner.last(), Some(0.8));
    }

    #[test]
    fn rejected_set_is_not_verified_and_cleanup_does_not_retry() {
        let fake = FakeTimeScale::new(1.0);
        fake.set_ok.set(false);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(
            update(&mut owner, &fake, 0.35),
            TimeScaleResult::WriteFailed
        );
        assert_eq!(fake.writes(), vec![0.35]);
        assert_eq!(fake.gets.get(), 2);
        assert!(!owner.active());
        assert_eq!(owner.last(), Some(1.0));
        assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Inactive);
        assert_eq!(fake.writes(), vec![0.35]);
        assert_eq!(fake.gets.get(), 2);
    }

    #[test]
    fn mismatched_verification_preserves_the_unverified_value() {
        let fake = FakeTimeScale::new(1.0);
        fake.verify_ok.set(false);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(
            update(&mut owner, &fake, 0.35),
            TimeScaleResult::WriteFailed
        );
        assert_eq!(fake.writes(), vec![0.35]);
        assert_eq!(fake.current.get(), Some(0.125));
        assert_eq!(fake.gets.get(), 3);
        assert!(!owner.active());
        assert_eq!(owner.last(), Some(1.0));
        assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Inactive);
        assert_eq!(fake.current.get(), Some(0.125));
        assert_eq!(fake.writes(), vec![0.35]);
    }

    #[test]
    fn unreadable_verification_also_fails_closed() {
        let fake = FakeTimeScale::new(1.0);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        // begin is get call 0; update's current read is 1 and verification is 2.
        fake.failed_get_calls.borrow_mut().push(2);
        assert_eq!(
            update(&mut owner, &fake, 0.35),
            TimeScaleResult::WriteFailed
        );
        assert_eq!(fake.gets.get(), 3);
        assert_eq!(fake.writes(), vec![0.35]);
        assert!(!owner.active());
        assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Inactive);
        assert_eq!(fake.writes(), vec![0.35]);
    }

    #[test]
    fn negative_zero_factor_is_accepted_and_verified() {
        let fake = FakeTimeScale::new(0.8);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(update(&mut owner, &fake, -0.0), TimeScaleResult::Written);
        assert_eq!(fake.writes().len(), 1);
        assert!(fake.writes()[0].is_sign_negative());
        assert!(owner.last().unwrap().is_sign_negative());
        assert!(owner.active());
    }

    #[test]
    fn restore_unmodified_baseline_still_releases_ownership() {
        let fake = FakeTimeScale::new(0.8);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        assert_eq!(restore(&mut owner, &fake), TimeScaleResult::Unchanged);
        assert!(fake.writes().is_empty());
        assert!(!owner.active());
        assert_eq!(owner.baseline(), None);
        assert_eq!(owner.last(), None);

        owner.reset();
        assert_eq!(update(&mut owner, &fake, 0.5), TimeScaleResult::Inactive);
    }

    #[test]
    fn a_new_begin_can_replace_released_ownership() {
        let fake = FakeTimeScale::new(1.0);
        let mut owner = TimeScaleOwner::default();
        assert!(owner.begin(|| fake.get()));
        fake.current.set(Some(0.4));
        assert_eq!(
            update(&mut owner, &fake, 0.5),
            TimeScaleResult::ExternalChange
        );
        assert!(owner.begin(|| fake.get()));
        assert_eq!(owner.baseline(), Some(0.4));
        assert_eq!(owner.last(), Some(0.4));
        assert!(owner.active());
    }
}
