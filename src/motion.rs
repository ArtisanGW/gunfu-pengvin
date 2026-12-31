//! Root-motion math and placement state ported from `gunfu/motion.hpp`.
//!
//! The captured tracks use a nonstandard root-heading axis.  In particular,
//! [`root_heading`] and [`evaluate_motion`] intentionally preserve the current
//! execution path rather than substituting a more conventional yaw/pose fix.

use crate::resources::{PoseSample, Quat, Vec3};
use std::error::Error;
use std::fmt;

// Retain the original C++ spelling and exact f32 bits; rewrite neither this
// ported constant nor its value merely to satisfy lint style.
#[allow(clippy::approx_constant, clippy::excessive_precision)]
pub const MOTION_PI: f32 = 3.14159265358979323846_f32;
pub const MOTION_TWO_PI: f32 = 2.0 * MOTION_PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionError {
    EmptyPoseSample,
    NonFiniteRootMotionInput,
    InvalidRootQuaternion,
    NonFiniteRootMotion,
}

impl fmt::Display for MotionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::EmptyPoseSample => "empty pose sample",
            Self::NonFiniteRootMotionInput => "non-finite root motion input",
            Self::InvalidRootQuaternion => "cannot normalize a zero or non-finite root quaternion",
            Self::NonFiniteRootMotion => "non-finite root motion",
        })
    }
}

impl Error for MotionError {}

#[inline]
fn vec3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

#[inline]
fn quat(x: f32, y: f32, z: f32, w: f32) -> Quat {
    Quat { x, y, z, w }
}

/// Wraps to [-pi, pi), matching the original `fmod`-based implementation.
/// Non-finite inputs produce positive zero.
pub fn wrap_pi(value: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let mut result = (value + MOTION_PI) % MOTION_TWO_PI;
    if result < 0.0 {
        result += MOTION_TWO_PI;
    }
    result - MOTION_PI
}

pub fn forward(heading: f32) -> Vec3 {
    vec3(-heading.sin(), heading.cos(), 0.0)
}

pub fn right(heading: f32) -> Vec3 {
    vec3(heading.cos(), heading.sin(), 0.0)
}

/// Measures the root bone's local Y axis in world XY, as the captured-track
/// execution path does.  This is intentionally not the usual Z-yaw formula.
pub fn root_heading(q: &Quat) -> f32 {
    (2.0 * (q.w * q.z - q.x * q.y)).atan2(1.0 - 2.0 * (q.x * q.x + q.z * q.z))
}

pub fn multiply_quaternions(a: &Quat, b: &Quat) -> Quat {
    quat(
        a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
        a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
        a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
        a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
    )
}

/// Normalizes in double precision before converting back to `f32`, matching
/// the original's avoidance of intermediate `float` overflow/underflow.
pub fn normalize_quaternion(value: &Quat) -> Result<Quat, MotionError> {
    let x = value.x as f64;
    let y = value.y as f64;
    let z = value.z as f64;
    let w = value.w as f64;
    let norm = (x * x + y * y + z * z + w * w).sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return Err(MotionError::InvalidRootQuaternion);
    }
    Ok(quat(
        (x / norm) as f32,
        (y / norm) as f32,
        (z / norm) as f32,
        (w / norm) as f32,
    ))
}

/// Left-multiplies the root by yaw(-heading), cancelling the entity heading
/// instead of applying that rotation twice to the hierarchy.
pub fn remove_root_heading(value: &Quat, heading: f32) -> Result<Quat, MotionError> {
    let half = -heading * 0.5;
    let yaw = quat(0.0, 0.0, half.sin(), half.cos());
    normalize_quaternion(&multiply_quaternions(&yaw, value))
}

pub struct ActorPlacement {
    pub initial_position: Vec3,
    pub desired_position: Vec3,
    pub initial_heading: f32,
    pub desired_heading: f32,
}

impl Default for ActorPlacement {
    fn default() -> Self {
        Self {
            initial_position: vec3(0.0, 0.0, 0.0),
            desired_position: vec3(0.0, 0.0, 0.0),
            initial_heading: 0.0,
            desired_heading: 0.0,
        }
    }
}

pub struct SequencePlacement {
    pub player: ActorPlacement,
    pub target: ActorPlacement,
    pub direction_heading: f32,
}

impl Default for SequencePlacement {
    fn default() -> Self {
        Self {
            player: ActorPlacement::default(),
            target: ActorPlacement::default(),
            direction_heading: 0.0,
        }
    }
}

pub fn make_sequence_placement(
    player_position: Vec3,
    player_heading: f32,
    target_position: Vec3,
    target_heading: f32,
    placement: f32,
    throw_mode: bool,
    orientation_class: i32,
) -> SequencePlacement {
    let mut result = SequencePlacement::default();
    result.player.initial_position = vec3(player_position.x, player_position.y, player_position.z);
    result.player.initial_heading = player_heading;
    result.target.initial_position = vec3(target_position.x, target_position.y, target_position.z);
    result.target.initial_heading = target_heading;

    let dx = target_position.x - player_position.x;
    let dy = target_position.y - player_position.y;
    let distance = dx.hypot(dy);
    let direction = (-dx).atan2(dy);
    let f = forward(direction);
    result.direction_heading = direction;
    result.player.desired_heading = direction;
    result.target.desired_heading = wrap_pi(
        direction
            + if throw_mode || orientation_class == 0 {
                MOTION_PI
            } else {
                0.0
            },
    );

    // Both actors move when the starting distance exceeds the clip placement.
    // Keep std::max's NaN and signed-zero behavior rather than f32::max's.
    let distance_excess = distance - placement;
    let excess = (if distance_excess < 0.0 {
        0.0
    } else {
        distance_excess
    }) * 0.65;
    result.player.desired_position = vec3(
        player_position.x + f.x * excess,
        player_position.y + f.y * excess,
        player_position.z,
    );
    result.target.desired_position = vec3(
        result.player.desired_position.x + f.x * placement,
        result.player.desired_position.y + f.y * placement,
        player_position.z,
    );
    result
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct MotionHeading {
    pub have_previous: bool,
    pub previous_yaw: f32,
    pub unwrapped_yaw: f32,
}

/// Heading hints are absolute angles.  The first sample contributes its full
/// yaw because the original accumulator starts at zero.
pub fn advance_root_heading(state: &mut MotionHeading, yaw: f32) -> f32 {
    if !state.have_previous {
        state.have_previous = true;
        state.previous_yaw = 0.0;
        state.unwrapped_yaw = 0.0;
    }
    state.unwrapped_yaw += wrap_pi(yaw - state.previous_yaw);
    state.previous_yaw = yaw;
    state.unwrapped_yaw
}

pub struct MotionEvaluation {
    pub position: Vec3,
    pub heading: f32,
    pub root_rotation: Quat,
}

impl Default for MotionEvaluation {
    fn default() -> Self {
        Self {
            position: vec3(0.0, 0.0, 0.0),
            heading: 0.0,
            root_rotation: quat(0.0, 0.0, 0.0, 0.0),
        }
    }
}

pub fn evaluate_motion(
    placement: &ActorPlacement,
    sample: &PoseSample,
    absolute_heading: f32,
    weight: f32,
) -> Result<MotionEvaluation, MotionError> {
    if sample.rotations.is_empty() {
        return Err(MotionError::EmptyPoseSample);
    }
    if !weight.is_finite() || !absolute_heading.is_finite() {
        return Err(MotionError::NonFiniteRootMotionInput);
    }

    // Written as comparisons to preserve std::clamp's signed-zero behavior.
    // Keep this C++ comparison chain rather than substituting f32::clamp.
    #[allow(clippy::manual_clamp)]
    let w = if weight < 0.0 {
        0.0
    } else if weight > 1.0 {
        1.0
    } else {
        weight
    };
    let base = vec3(
        placement.initial_position.x
            + (placement.desired_position.x - placement.initial_position.x) * w,
        placement.initial_position.y
            + (placement.desired_position.y - placement.initial_position.y) * w,
        placement.initial_position.z
            + (placement.desired_position.z - placement.initial_position.z) * w,
    );
    let local = vec3(sample.root.x * w, sample.root.y * w, sample.root.z * w);
    let f = forward(placement.desired_heading);
    let r = right(placement.desired_heading);

    let position = vec3(
        base.x + r.x * local.x + f.x * local.y,
        base.y + r.y * local.x + f.y * local.y,
        base.z + local.z,
    );
    let heading = wrap_pi(
        placement.initial_heading
            + wrap_pi(placement.desired_heading - placement.initial_heading) * w
            + absolute_heading * w,
    );

    // Current behavior deliberately uses the first rotation in the sample.
    // Do not replace this with packed-bone lookup or a later pose correction.
    let root_rotation = remove_root_heading(&sample.rotations[0], absolute_heading * w)?;
    if !position.x.is_finite()
        || !position.y.is_finite()
        || !position.z.is_finite()
        || !heading.is_finite()
    {
        return Err(MotionError::NonFiniteRootMotion);
    }

    Ok(MotionEvaluation {
        position,
        heading,
        root_rotation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }

    fn q(x: f32, y: f32, z: f32, w: f32) -> Quat {
        Quat { x, y, z, w }
    }

    fn identity() -> Quat {
        q(0.0, 0.0, 0.0, 1.0)
    }

    fn pose(root: Vec3, rotations: Vec<Quat>) -> PoseSample {
        PoseSample { root, rotations }
    }

    fn near(a: f32, b: f32, epsilon: f32) -> bool {
        (a - b).abs() <= epsilon
    }

    fn assert_near(a: f32, b: f32) {
        assert!(near(a, b, 0.0001), "{a} != {b}");
    }

    fn assert_vec_near(actual: &Vec3, expected: &Vec3) {
        assert_near(actual.x, expected.x);
        assert_near(actual.y, expected.y);
        assert_near(actual.z, expected.z);
    }

    fn assert_quat_near(actual: &Quat, expected: &Quat) {
        assert_near(actual.x, expected.x);
        assert_near(actual.y, expected.y);
        assert_near(actual.z, expected.z);
        assert_near(actual.w, expected.w);
    }

    fn assert_motion_error<T>(result: Result<T, MotionError>, expected: MotionError) {
        match result {
            Ok(_) => panic!("expected {expected}, got success"),
            Err(actual) => assert_eq!(actual, expected),
        }
    }

    fn test_placement() -> ActorPlacement {
        ActorPlacement {
            initial_position: v(10.0, 20.0, 5.0),
            desired_position: v(12.0, 22.0, 6.0),
            initial_heading: 0.2,
            desired_heading: 1.0,
        }
    }

    #[test]
    fn wrap_pi_uses_the_original_fmod_convention() {
        assert_near(wrap_pi(0.0), 0.0);
        assert_near(wrap_pi(0.4), 0.4);
        assert_near(wrap_pi(-0.4), -0.4);
        assert_near(wrap_pi(MOTION_PI), -MOTION_PI);
        assert_near(wrap_pi(-MOTION_PI), -MOTION_PI);
        assert_near(wrap_pi(3.2), 3.2 - MOTION_TWO_PI);
        assert_near(wrap_pi(-3.2), -3.2 + MOTION_TWO_PI);
        assert_eq!(wrap_pi(f32::NAN), 0.0);
        assert_eq!(wrap_pi(f32::INFINITY), 0.0);
        assert_eq!(wrap_pi(f32::NEG_INFINITY), 0.0);
        assert!(wrap_pi(f32::NAN).is_sign_positive());
    }

    #[test]
    fn basis_vectors_match_entity_heading_convention() {
        assert_vec_near(&forward(0.0), &v(0.0, 1.0, 0.0));
        assert_vec_near(&right(0.0), &v(1.0, 0.0, 0.0));
        assert_vec_near(&forward(MOTION_PI * 0.5), &v(-1.0, 0.0, 0.0));
        assert_vec_near(&right(MOTION_PI * 0.5), &v(0.0, 1.0, 0.0));
    }

    #[test]
    fn original_root_heading_axis_is_preserved() {
        let head_off = normalize_quaternion(&q(-500.0, -549.0, -10433.0, 31053.0)).unwrap();
        assert!(near(root_heading(&head_off), -0.6486293, 0.00001));

        let fallen = normalize_quaternion(&q(0.0275, 0.5394, -0.7085, 0.4542)).unwrap();
        assert!(near(root_heading(&fallen), -1.5789333, 0.00001));
        let usual_z_yaw = (2.0 * (fallen.w * fallen.z + fallen.x * fallen.y))
            .atan2(1.0 - 2.0 * (fallen.y * fallen.y + fallen.z * fallen.z));
        assert!(near(usual_z_yaw, -2.3328086, 0.00001));
        assert!(!near(root_heading(&fallen), usual_z_yaw, 0.1));
    }

    #[test]
    fn quaternion_multiplication_preserves_order_and_signs() {
        let half = MOTION_PI * 0.25;
        let z90 = q(0.0, 0.0, half.sin(), half.cos());
        let x90 = q(half.sin(), 0.0, 0.0, half.cos());
        assert_quat_near(&multiply_quaternions(&z90, &x90), &q(0.5, 0.5, 0.5, 0.5));
        assert_quat_near(&multiply_quaternions(&x90, &z90), &q(0.5, -0.5, 0.5, 0.5));
        assert_quat_near(&multiply_quaternions(&identity(), &z90), &z90);
        assert_quat_near(&multiply_quaternions(&z90, &identity()), &z90);
    }

    #[test]
    fn normalization_uses_double_precision_and_rejects_invalid_norms() {
        let normalized = normalize_quaternion(&q(3.0, 4.0, 0.0, 0.0)).unwrap();
        assert_quat_near(&normalized, &q(0.6, 0.8, 0.0, 0.0));

        let huge = normalize_quaternion(&q(f32::MAX, 0.0, 0.0, 0.0)).unwrap();
        assert_quat_near(&huge, &q(1.0, 0.0, 0.0, 0.0));
        let tiny = normalize_quaternion(&q(f32::from_bits(1), 0.0, 0.0, 0.0)).unwrap();
        assert_quat_near(&tiny, &q(1.0, 0.0, 0.0, 0.0));

        assert_motion_error(
            normalize_quaternion(&q(0.0, -0.0, 0.0, -0.0)),
            MotionError::InvalidRootQuaternion,
        );
        assert_motion_error(
            normalize_quaternion(&q(f32::NAN, 0.0, 0.0, 1.0)),
            MotionError::InvalidRootQuaternion,
        );
        assert_motion_error(
            normalize_quaternion(&q(f32::INFINITY, 0.0, 0.0, 1.0)),
            MotionError::InvalidRootQuaternion,
        );
    }

    #[test]
    fn root_quaternion_cancels_entity_yaw_on_the_left() {
        let angle = 0.4_f32;
        let root = q(0.0, 0.0, (angle * 0.5).sin(), (angle * 0.5).cos());
        let result = remove_root_heading(&root, angle).unwrap();
        assert_quat_near(&result, &identity());

        let turned = remove_root_heading(&identity(), MOTION_PI * 0.5).unwrap();
        assert_quat_near(
            &turned,
            &q(
                0.0,
                0.0,
                -(MOTION_PI * 0.25).sin(),
                (MOTION_PI * 0.25).cos(),
            ),
        );
        assert_motion_error(
            remove_root_heading(&q(0.0, 0.0, 0.0, 0.0), 0.4),
            MotionError::InvalidRootQuaternion,
        );
    }

    #[test]
    fn absolute_heading_accumulator_starts_at_zero_and_unwraps() {
        let mut initial = MotionHeading::default();
        assert_near(advance_root_heading(&mut initial, -0.65), -0.65);
        assert!(initial.have_previous);
        assert_near(initial.previous_yaw, -0.65);

        let mut crossing = MotionHeading::default();
        assert_near(advance_root_heading(&mut crossing, 3.10), 3.10);
        assert_near(advance_root_heading(&mut crossing, -3.10), 3.1831853);
        assert!(crossing.unwrapped_yaw > MOTION_PI);
        assert_near(advance_root_heading(&mut crossing, -3.05), 3.2331853);

        let mut dirty_but_uninitialized = MotionHeading {
            have_previous: false,
            previous_yaw: 99.0,
            unwrapped_yaw: 99.0,
        };
        assert_near(
            advance_root_heading(&mut dirty_but_uninitialized, 0.25),
            0.25,
        );
    }

    #[test]
    fn sequence_placement_moves_both_actors() {
        let placement = make_sequence_placement(
            v(10.0, 20.0, 5.0),
            0.2,
            v(13.0, 24.0, 7.0),
            -0.4,
            2.0,
            false,
            0,
        );
        assert_near(placement.direction_heading, (-3.0_f32).atan2(4.0));
        assert_near(
            placement.player.desired_heading,
            placement.direction_heading,
        );
        assert_near(
            placement.target.desired_heading,
            wrap_pi(placement.direction_heading + MOTION_PI),
        );
        assert_vec_near(&placement.player.initial_position, &v(10.0, 20.0, 5.0));
        assert_vec_near(&placement.target.initial_position, &v(13.0, 24.0, 7.0));
        assert_near(placement.player.initial_heading, 0.2);
        assert_near(placement.target.initial_heading, -0.4);

        let dx = placement.target.desired_position.x - placement.player.desired_position.x;
        let dy = placement.target.desired_position.y - placement.player.desired_position.y;
        assert_near(dx.hypot(dy), 2.0);
        let player_dx = placement.player.desired_position.x - 10.0;
        let player_dy = placement.player.desired_position.y - 20.0;
        assert_near(player_dx.hypot(player_dy), (5.0 - 2.0) * 0.65);
        assert_near(placement.target.desired_position.z, 5.0);
    }

    #[test]
    fn sequence_placement_preserves_short_distance_orientation_and_z_quirks() {
        let placement =
            make_sequence_placement(v(0.0, 0.0, 2.0), 0.3, v(1.0, 0.0, 9.0), -0.2, 2.0, false, 1);
        assert_vec_near(&placement.player.desired_position, &v(0.0, 0.0, 2.0));
        assert_near(placement.target.desired_position.x, 2.0);
        assert_near(placement.target.desired_position.y, 0.0);
        assert_near(placement.target.desired_position.z, 2.0);
        assert_near(placement.target.initial_position.z, 9.0);
        assert_near(
            placement.target.desired_heading,
            placement.direction_heading,
        );

        let thrown =
            make_sequence_placement(v(0.0, 0.0, 2.0), 0.3, v(1.0, 0.0, 9.0), -0.2, 2.0, true, 1);
        assert_near(
            thrown.target.desired_heading,
            wrap_pi(thrown.direction_heading + MOTION_PI),
        );
    }

    #[test]
    fn motion_weight_position_heading_and_rotation_sign_match_cpp() {
        let placement = test_placement();
        let sample = pose(v(1.0, 2.0, -0.5), vec![identity()]);

        let initial = evaluate_motion(&placement, &sample, 0.4, 0.0).unwrap();
        assert_vec_near(&initial.position, &placement.initial_position);
        assert_near(initial.heading, placement.initial_heading);
        assert_near(initial.root_rotation.w, 1.0);

        let halfway = evaluate_motion(&placement, &sample, 0.4, 0.5).unwrap();
        let expected = v(
            11.0 + 1.0_f32.cos() * 0.5 - 1.0_f32.sin(),
            21.0 + 1.0_f32.sin() * 0.5 + 1.0_f32.cos(),
            5.25,
        );
        assert_vec_near(&halfway.position, &expected);
        assert_near(halfway.heading, 0.8);
        assert_near(halfway.root_rotation.z, -0.1_f32.sin());
        assert_near(halfway.root_rotation.w, 0.1_f32.cos());
    }

    #[test]
    fn motion_weight_is_clamped_and_placement_does_not_accumulate() {
        let placement = test_placement();
        let sample = pose(v(1.0, 2.0, -0.5), vec![identity()]);
        let low = evaluate_motion(&placement, &sample, 0.4, -10.0).unwrap();
        let zero = evaluate_motion(&placement, &sample, 0.4, 0.0).unwrap();
        assert_vec_near(&low.position, &zero.position);
        assert_near(low.heading, zero.heading);

        let high = evaluate_motion(&placement, &sample, 0.4, 10.0).unwrap();
        let one = evaluate_motion(&placement, &sample, 0.4, 1.0).unwrap();
        assert_vec_near(&high.position, &one.position);
        assert_near(high.heading, one.heading);

        let fixed = ActorPlacement {
            initial_position: v(1.0, 2.0, 3.0),
            desired_position: v(4.0, 6.0, 3.0),
            initial_heading: 0.0,
            desired_heading: MOTION_PI * 0.5,
        };
        let first =
            evaluate_motion(&fixed, &pose(v(1.0, 0.0, 0.0), vec![identity()]), 0.0, 1.0).unwrap();
        assert_vec_near(&first.position, &v(4.0, 7.0, 3.0));
        let second =
            evaluate_motion(&fixed, &pose(v(2.0, 0.0, 0.0), vec![identity()]), 0.0, 1.0).unwrap();
        assert_vec_near(&second.position, &v(4.0, 8.0, 3.0));
    }

    #[test]
    fn evaluation_uses_only_the_first_rotation_current_pose_behavior() {
        let placement = ActorPlacement::default();
        let valid_first = pose(v(0.0, 0.0, 0.0), vec![identity(), q(0.0, 0.0, 0.0, 0.0)]);
        assert!(evaluate_motion(&placement, &valid_first, 0.2, 1.0).is_ok());

        let invalid_first = pose(v(0.0, 0.0, 0.0), vec![q(0.0, 0.0, 0.0, 0.0), identity()]);
        assert_motion_error(
            evaluate_motion(&placement, &invalid_first, 0.2, 1.0),
            MotionError::InvalidRootQuaternion,
        );
    }

    #[test]
    fn evaluation_validation_order_and_errors_match_cpp() {
        let placement = ActorPlacement::default();
        let empty = pose(v(0.0, 0.0, 0.0), vec![]);
        assert_motion_error(
            evaluate_motion(&placement, &empty, f32::NAN, f32::NAN),
            MotionError::EmptyPoseSample,
        );

        let valid = pose(v(0.0, 0.0, 0.0), vec![identity()]);
        for (heading, weight) in [
            (f32::NAN, 1.0),
            (0.0, f32::NAN),
            (f32::INFINITY, 1.0),
            (0.0, f32::NEG_INFINITY),
        ] {
            assert_motion_error(
                evaluate_motion(&placement, &valid, heading, weight),
                MotionError::NonFiniteRootMotionInput,
            );
        }

        let zero_rotation = pose(v(0.0, 0.0, 0.0), vec![q(0.0, 0.0, 0.0, 0.0)]);
        assert_motion_error(
            evaluate_motion(&placement, &zero_rotation, f32::NAN, 1.0),
            MotionError::NonFiniteRootMotionInput,
        );
        assert_motion_error(
            evaluate_motion(&placement, &zero_rotation, 0.0, 1.0),
            MotionError::InvalidRootQuaternion,
        );

        let mut invalid_position = ActorPlacement::default();
        invalid_position.initial_position.x = f32::NAN;
        assert_motion_error(
            evaluate_motion(&invalid_position, &valid, 0.0, 0.0),
            MotionError::NonFiniteRootMotion,
        );
    }

    #[test]
    fn defaults_and_error_messages_match_aggregate_and_exception_behavior() {
        let actor = ActorPlacement::default();
        assert_vec_near(&actor.initial_position, &v(0.0, 0.0, 0.0));
        assert_vec_near(&actor.desired_position, &v(0.0, 0.0, 0.0));
        assert_eq!(actor.initial_heading, 0.0);
        assert_eq!(actor.desired_heading, 0.0);

        let evaluation = MotionEvaluation::default();
        assert_vec_near(&evaluation.position, &v(0.0, 0.0, 0.0));
        assert_quat_near(&evaluation.root_rotation, &q(0.0, 0.0, 0.0, 0.0));
        assert_eq!(evaluation.heading, 0.0);

        assert_eq!(
            MotionError::EmptyPoseSample.to_string(),
            "empty pose sample"
        );
        assert_eq!(
            MotionError::NonFiniteRootMotionInput.to_string(),
            "non-finite root motion input"
        );
        assert_eq!(
            MotionError::InvalidRootQuaternion.to_string(),
            "cannot normalize a zero or non-finite root quaternion"
        );
        assert_eq!(
            MotionError::NonFiniteRootMotion.to_string(),
            "non-finite root motion"
        );
    }
}
