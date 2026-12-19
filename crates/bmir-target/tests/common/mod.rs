#![allow(dead_code)]

use std::num::NonZeroU16;

use bmir_core::{
    Chart, ChartObject, Lane, ObjectId, PositiveRational, Rational, ScrollMap, Time, TimingPoint,
};
use bmir_target::{
    ControlTimePrecision, KeyCountPredicate, NumericPrecision, ObjectKindCapability,
    ScrollCapability, TargetBackend, TargetDescriptor, TargetId,
};

pub fn rational(numerator: i128, denominator: i128) -> Rational {
    Rational::new(numerator, denominator).unwrap()
}

pub fn positive(numerator: i128, denominator: i128) -> PositiveRational {
    PositiveRational::new(rational(numerator, denominator)).unwrap()
}

pub fn timing(at: i64, beat_length: PositiveRational) -> TimingPoint {
    TimingPoint {
        at: Time(at),
        beat_length,
        meter: NonZeroU16::new(4).unwrap(),
    }
}

pub fn chart() -> Chart {
    Chart {
        objects: vec![ChartObject::tap(ObjectId(1), Lane(0), Time(0))],
        ..Chart::default()
    }
}

pub fn scroll() -> ScrollMap {
    ScrollMap {
        reference_beat_length: positive(500_000, 1),
        initial_multiplier: PositiveRational::new(Rational::one()).unwrap(),
        points: Vec::new(),
    }
}

pub fn descriptor(backend: TargetBackend) -> TargetDescriptor {
    let (id, extension, kinds, scroll, time, numeric, keys) = match backend {
        TargetBackend::Osu => (
            "test-osu",
            "osu",
            vec![ObjectKindCapability::Tap, ObjectKindCapability::Hold],
            ScrollCapability::Native,
            ControlTimePrecision::FiniteF64Milliseconds,
            NumericPrecision::FiniteF64,
            KeyCountPredicate::range(1, 10),
        ),
        TargetBackend::Quaver => (
            "test-quaver",
            "qua",
            vec![
                ObjectKindCapability::Tap,
                ObjectKindCapability::Hold,
                ObjectKindCapability::Mine,
            ],
            ScrollCapability::Native,
            ControlTimePrecision::FiniteF32Milliseconds,
            NumericPrecision::FiniteF32,
            KeyCountPredicate::range(1, 10),
        ),
        TargetBackend::OverKey => (
            "test-overkey",
            "osu",
            vec![ObjectKindCapability::Tap, ObjectKindCapability::Hold],
            ScrollCapability::Unsupported,
            ControlTimePrecision::FiniteF64Milliseconds,
            NumericPrecision::FiniteF64,
            KeyCountPredicate::range(4, 7),
        ),
    };
    TargetDescriptor::v1(
        TargetId::from(id),
        backend,
        extension,
        keys,
        kinds,
        scroll,
        time,
        numeric,
    )
}

pub fn codes(diagnostics: &[bmir_core::Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str().to_owned())
        .collect()
}
