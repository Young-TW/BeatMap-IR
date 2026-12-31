//! Pure BMIR to osu!mania v14 lowering and `.osu` format encoding.
#![forbid(unsafe_code)]

mod backend;
mod format;
mod lane;
mod storyboard;
#[cfg(test)]
mod test_parser;
#[cfg(test)]
mod tests;

pub use backend::{
    LoweredOsuChart, OSU_BACKEND_VERSION, OSU_DUAL_TARGET_NAME, OSU_TARGET_NAME, OsuBackend,
    lower_osu_chart,
};
pub use format::{
    DEFAULT_Y, HOLD_TYPE, OSU_FORMAT_HEADER, OsuBackground, OsuDifficulty, OsuEncodeError,
    OsuExtras, OsuFile, OsuGeneral, OsuHitObject, OsuHitObjectKind, OsuHitSample, OsuMetadata,
    OsuSoundEvent, OsuTimingPoint, TAP_TYPE, encode_osu_file, encode_osu_file_string, format_f64,
};
pub use lane::{LaneError, lane_to_x, x_to_lane};
pub use storyboard::{STORYBOARD_EXTENSION, storyboard_files};
