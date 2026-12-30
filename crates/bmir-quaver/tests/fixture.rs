#![allow(
    clippy::float_cmp,
    reason = "fixture normalization goldens intentionally require exact final f32 values"
)]

use bmir_quaver::{
    GameMode, HitObjectType, QuaDocument, QuaverBackend, QuaverOptions, get_common_bpm,
    replay_normalization,
};
use bmir_target::{EmitOptions, Target, TargetOptions};
use serde_yml::Value;

const COMPLETE_BMIR: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/core/valid/complete.bmir"
));
const COMPLETE_QUA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../fixtures/expected/complete.qua"
));

fn options() -> EmitOptions {
    EmitOptions::new(TargetOptions::Quaver(QuaverOptions))
}

/// Quaver omits `EndTime` when it is zero.
fn end_time(object: &serde_yml::Value) -> Option<i64> {
    object
        .get("EndTime")
        .map_or(Some(0), serde_yml::Value::as_i64)
}

#[test]
fn hand_derived_complete_fixture_matches_semantics_and_bytes() {
    let chart = bmir_core::read_str(COMPLETE_BMIR).expect("the hand-authored BMIR fixture parses");
    let backend = QuaverBackend::default();
    let lowered = backend.lower(&chart, &options()).unwrap();
    let emission = backend.emit(&chart, &options()).unwrap();
    assert_eq!(emission.files.len(), 1);
    assert_eq!(emission.assets.len(), 1);
    assert_eq!(emission.assets[0].source.path, "audio.ogg");
    assert_eq!(emission.assets[0].output_path.as_str(), "audio.ogg");
    assert_eq!(emission.report.losses, [] as [bmir_target::LossRecord; 0]);

    let yaml = std::str::from_utf8(&emission.files[0].bytes).unwrap();
    let expected: QuaDocument = serde_yml::from_str(COMPLETE_QUA).unwrap();
    let actual: QuaDocument = serde_yml::from_str(yaml).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(lowered.document, expected);
    // The semantic golden is mandatory. If a future maintained Serde backend
    // also selects the hand fixture's indentation/plain-scalar style, pin all
    // bytes as well; style alone must never alter the parsed target state.
    if yaml.contains("TimingPoints:\n  - StartTime: 0\n")
        && yaml.contains("DifficultyName: 4K Hard\n")
    {
        assert_eq!(yaml, COMPLETE_QUA, "deterministic Serde YAML golden");
    }
    assert!(!yaml.contains("\r\n"));

    // Independently inspect generic YAML scalars rather than relying only on
    // deserializing back into the structs used by the writer.
    let generic: Value = serde_yml::from_str(yaml).unwrap();
    assert_eq!(generic["Mode"].as_str(), Some("Keys4"));
    assert_eq!(generic["QuaVersion"].as_i64(), Some(1));
    assert_eq!(generic["HasScratchKey"].as_bool(), Some(false));
    let hit_objects = generic["HitObjects"].as_sequence().unwrap();
    assert_eq!(hit_objects.len(), 3);
    let expected_objects = [
        (0, 0, 1, "Normal"),
        (0, 1000, 2, "Normal"),
        (500, 0, 4, "Mine"),
    ];
    for (object, (start, end, lane, object_type)) in hit_objects.iter().zip(expected_objects) {
        assert!(object["StartTime"].as_i64().is_some());
        assert!(end_time(object).is_some());
        assert!(object["Lane"].as_i64().is_some());
        assert_eq!(object["StartTime"].as_i64(), Some(start));
        assert_eq!(end_time(object), Some(end));
        assert_eq!(object["Lane"].as_i64(), Some(lane));
        assert_eq!(object["Type"].as_str(), Some(object_type));
    }

    let timing = generic["TimingPoints"].as_sequence().unwrap();
    for (point, (time, bpm)) in timing.iter().zip([(0.0, 120.0), (60_000.0, 150.0)]) {
        assert_eq!(point["StartTime"].as_f64(), Some(time));
        assert_eq!(point["Bpm"].as_f64(), Some(bpm));
        assert_eq!(point["Signature"].as_str(), Some("Quadruple"));
        assert_eq!(point["Hidden"].as_bool(), Some(false));
    }
    let scroll = generic["SliderVelocities"].as_sequence().unwrap();
    for (point, (time, multiplier)) in scroll.iter().zip([(0.0, 1.0), (60_000.0, 1.2)]) {
        assert_eq!(point["StartTime"].as_f64(), Some(time));
        assert_eq!(point["Multiplier"].as_f64(), Some(multiplier));
    }
    assert_eq!(
        generic["BPMDoesNotAffectScrollVelocity"].as_bool(),
        Some(false)
    );
    assert!(generic.get("InitialScrollVelocity").is_none());

    // Reparse and replay again, proving the denormalized YAML itself guard-safe
    // and that replay never rewrites the source model into normalized output.
    assert_eq!(get_common_bpm(&actual).to_bits(), 120.0f32.to_bits());
    let replay = replay_normalization(&actual).unwrap();
    assert_eq!(replay.common_bpm.to_bits(), 120.0f32.to_bits());
    assert_eq!(
        replay.normalized.initial_scroll_velocity.to_bits(),
        1.0f32.to_bits()
    );
    assert!(replay.normalized.bpm_does_not_affect_scroll_velocity);
    assert_eq!(replay.normalized.slider_velocities.len(), 1);
    assert_eq!(replay.normalized.slider_velocities[0].start_time, 60_000.0);
    assert_eq!(replay.normalized.slider_velocities[0].multiplier, 1.5);
    assert!(!actual.bpm_does_not_affect_scroll_velocity);
    assert_eq!(actual.slider_velocities.len(), 2);
    assert_eq!(lowered.normalization, replay);
    assert_eq!(actual.mode, GameMode::Keys4);
    assert_eq!(actual.hit_objects[2].object_type, HitObjectType::Mine);
}
