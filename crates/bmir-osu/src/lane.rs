use thiserror::Error;

/// An invalid lane/key-count conversion.
#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum LaneError {
    #[error("key count must be nonzero")]
    ZeroKeyCount,
    #[error("lane {lane} is outside 0..{key_count}")]
    LaneOutOfRange { lane: u32, key_count: u32 },
}

/// Maps a zero-based BMIR lane to the center of its osu!mania column.
///
/// All intermediate arithmetic is widened so this helper remains correct for
/// every `u32` key count, not only the 1–10K playable profile.
///
/// # Errors
///
/// Returns [`LaneError::ZeroKeyCount`] for zero keys or
/// [`LaneError::LaneOutOfRange`] when `lane >= key_count`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the checked lane-center formula produces an integer in 0..512"
)]
pub fn lane_to_x(key_count: u32, lane: u32) -> Result<u16, LaneError> {
    if key_count == 0 {
        return Err(LaneError::ZeroKeyCount);
    }
    if lane >= key_count {
        return Err(LaneError::LaneOutOfRange { lane, key_count });
    }

    let numerator = (2_i128 * i128::from(lane) + 1) * 512;
    let denominator = 2_i128 * i128::from(key_count);
    let x = numerator / denominator;
    debug_assert!((0..512).contains(&x));
    Ok(x as u16)
}

/// Maps an osu!mania x coordinate back to a zero-based lane.
///
/// Values at and beyond the right-hand boundary are clamped as specified by
/// the osu parser rules. Writers should use [`lane_to_x`] instead of relying on
/// this clamp to repair an invalid lane.
///
/// # Errors
///
/// Returns [`LaneError::ZeroKeyCount`] when `key_count` is zero.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the nonnegative quotient is clamped to key_count - 1, which fits u32"
)]
pub fn x_to_lane(key_count: u32, x: u32) -> Result<u32, LaneError> {
    if key_count == 0 {
        return Err(LaneError::ZeroKeyCount);
    }
    let unclamped = i128::from(x) * i128::from(key_count) / 512;
    Ok(unclamped.min(i128::from(key_count) - 1) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_supported_lane_round_trips() {
        for key_count in 1..=10_u32 {
            for lane in 0..key_count {
                let x = lane_to_x(key_count, lane).unwrap();
                assert!(x < 512);
                assert_eq!(x_to_lane(key_count, u32::from(x)), Ok(lane));
            }
        }
    }

    #[test]
    fn extremes_are_widened_and_clamped() {
        for key_count in [1, 2, 3, 10, u32::MAX - 1, u32::MAX] {
            for lane in [0, key_count / 2, key_count - 1] {
                assert!(lane_to_x(key_count, lane).unwrap() < 512);
            }
            assert_eq!(x_to_lane(key_count, 512), Ok(key_count - 1));
            assert_eq!(x_to_lane(key_count, u32::MAX), Ok(key_count - 1));
        }
    }

    #[test]
    fn exact_center_formula() {
        assert_eq!(lane_to_x(4, 0), Ok(64));
        assert_eq!(lane_to_x(4, 1), Ok(192));
        assert_eq!(lane_to_x(4, 2), Ok(320));
        assert_eq!(lane_to_x(4, 3), Ok(448));
        assert_eq!(lane_to_x(1, 0), Ok(256));
        assert_eq!(lane_to_x(10, 9), Ok(486));
    }

    #[test]
    fn invalid_input_is_rejected() {
        assert_eq!(lane_to_x(0, 0), Err(LaneError::ZeroKeyCount));
        assert_eq!(x_to_lane(0, 0), Err(LaneError::ZeroKeyCount));
        assert_eq!(
            lane_to_x(4, 4),
            Err(LaneError::LaneOutOfRange {
                lane: 4,
                key_count: 4,
            })
        );
    }

    proptest::proptest! {
        #[test]
        fn inverse_property(key_count in 1_u32..=10, lane in 0_u32..10) {
            proptest::prop_assume!(lane < key_count);
            let x = lane_to_x(key_count, lane).unwrap();
            proptest::prop_assert_eq!(x_to_lane(key_count, u32::from(x)), Ok(lane));
        }
    }
}
