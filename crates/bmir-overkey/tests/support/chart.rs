#![allow(dead_code)]

use bmir_core::{
    AssetRef, Chart, ChartObject, Lane, Metadata, ObjectId, PositiveRational, Rational, ScrollMap,
    ScrollPoint, Time, TimingPoint,
};
use bmir_overkey::OverKeyTarget;
use bmir_target::{Diagnostic, Emission, EmitFailure, EmitOptions, LossPolicy, Target};

pub fn chart(key_count: u32) -> Chart {
    Chart {
        key_count: bmir_core::KeyCount::new(key_count).unwrap(),
        metadata: Metadata {
            title: "Normal title".to_owned(),
            artist: "Normal artist".to_owned(),
            creator: "Mapper".to_owned(),
            difficulty: "7K Test".to_owned(),
            source: "Source".to_owned(),
            ..Metadata::default()
        },
        objects: vec![ChartObject::tap(ObjectId(1), Lane(0), Time(1_000_000))],
        ..Chart::default()
    }
}

pub fn options() -> EmitOptions {
    OverKeyTarget::options()
}

pub fn lossy_options(
    categories: impl IntoIterator<Item = bmir_target::LossCategory>,
) -> EmitOptions {
    EmitOptions {
        loss_policy: LossPolicy {
            allowed: categories.into_iter().collect(),
        },
        ..options()
    }
}

pub fn emit(chart: &Chart) -> Emission {
    OverKeyTarget::new()
        .emit(chart, &options())
        .unwrap_or_else(|failure| panic!("emission failed: {:?}", failure.diagnostics))
}

pub fn emit_with(chart: &Chart, options: &EmitOptions) -> Emission {
    OverKeyTarget::new()
        .emit(chart, options)
        .unwrap_or_else(|failure| panic!("emission failed: {:?}", failure.diagnostics))
}

pub fn fail(chart: &Chart) -> EmitFailure {
    match OverKeyTarget::new().emit(chart, &options()) {
        Ok(emission) => panic!("unexpected emission: {emission:?}"),
        Err(failure) => failure,
    }
}

pub fn fail_with(chart: &Chart, options: &EmitOptions) -> EmitFailure {
    match OverKeyTarget::new().emit(chart, options) {
        Ok(emission) => panic!("unexpected emission: {emission:?}"),
        Err(failure) => failure,
    }
}

pub fn assert_has_code(diagnostics: &[Diagnostic], code: &str) {
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == code),
        "missing {code}; diagnostics were {diagnostics:#?}"
    );
}

pub fn osu_text(emission: &Emission) -> &str {
    assert_eq!(emission.files.len(), 1);
    assert_eq!(
        std::path::Path::new(emission.files[0].path.as_str())
            .extension()
            .and_then(std::ffi::OsStr::to_str),
        Some("osu")
    );
    std::str::from_utf8(&emission.files[0].bytes).unwrap()
}

pub fn positive(value: i128) -> PositiveRational {
    PositiveRational::new(Rational::from_i128(value)).unwrap()
}

pub fn rational(numerator: i128, denominator: i128) -> PositiveRational {
    PositiveRational::new(Rational::new(numerator, denominator).unwrap()).unwrap()
}

pub fn scroll_map(points: Vec<ScrollPoint>) -> ScrollMap {
    ScrollMap {
        reference_beat_length: positive(500_000),
        initial_multiplier: positive(1),
        points,
    }
}

pub fn set_unity_scroll(chart: &mut Chart, points: Vec<ScrollPoint>) {
    chart.scroll = Some(scroll_map(points));
}

pub fn timing(at: i64, beat_length_us: i128) -> TimingPoint {
    TimingPoint {
        at: Time(at),
        beat_length: positive(beat_length_us),
        meter: core::num::NonZeroU16::new(4).unwrap(),
    }
}

pub fn asset(path: &str) -> AssetRef {
    AssetRef::new(path)
}
