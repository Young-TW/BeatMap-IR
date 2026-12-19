use bmir_core::{Chart, PositiveRational, Rational, ScrollMap, ScrollPoint, Time};
use bmir_target::{
    ExactRational, SourceRef, TargetBackend, effective_scroll, exact_effective_scroll,
    lower_scroll_event_for_target,
};

mod common;
use common::{chart, descriptor, positive, rational, scroll, timing};

#[test]
fn null_scroll_has_no_synthetic_effective_events() {
    assert_eq!(effective_scroll(&chart()).unwrap(), None);
}

#[test]
fn empty_scroll_map_still_emits_every_timing_point() {
    let mut chart = chart();
    chart.timing = vec![
        timing(0, positive(500_000, 1)),
        timing(1_000, positive(500_000, 1)),
        timing(2_000, positive(400_000, 1)),
    ];
    chart.timing[1].meter = std::num::NonZeroU16::new(3).unwrap(); // meter only
    chart.scroll = Some(scroll());
    let events = effective_scroll(&chart).unwrap().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].multiplier, Rational::one());
    assert_eq!(events[1].multiplier, Rational::one());
    assert_eq!(events[2].multiplier, rational(4, 5));
}

#[test]
fn same_original_time_applies_tempo_and_scroll_before_q_and_merges_sources() {
    let mut chart = chart();
    chart.timing = vec![
        timing(0, positive(500_000, 1)),
        timing(60_000_000, positive(400_000, 1)),
    ];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(500_000, 1),
        initial_multiplier: positive(1, 1),
        points: vec![
            ScrollPoint {
                at: Time(60_000_000),
                multiplier: positive(3, 2),
            },
            ScrollPoint {
                at: Time(30_000_000),
                multiplier: positive(2, 1),
            },
        ],
    });
    let events = effective_scroll(&chart).unwrap().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].multiplier, Rational::one());
    assert_eq!(events[1].original_time, Time(30_000_000));
    assert_eq!(events[1].multiplier, rational(2, 1));
    assert_eq!(events[2].original_time, Time(60_000_000));
    assert_eq!(events[2].multiplier, rational(6, 5));
    assert_eq!(
        events[2].sources,
        vec![
            SourceRef::TimingPoint(Time(60_000_000)),
            SourceRef::ScrollPoint(Time(60_000_000)),
        ]
    );
}

#[test]
fn scroll_only_repeated_multiplier_is_not_eliminated() {
    let mut chart = chart();
    chart.timing = vec![timing(0, positive(500_000, 1))];
    chart.scroll = Some(ScrollMap {
        points: vec![
            ScrollPoint {
                at: Time(1),
                multiplier: positive(1, 1),
            },
            ScrollPoint {
                at: Time(2),
                multiplier: positive(1, 1),
            },
        ],
        ..scroll()
    });
    let events = effective_scroll(&chart).unwrap().unwrap();
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|event| event.multiplier == Rational::one())
    );
}

#[test]
fn huge_cross_cancelled_q_succeeds_with_unbounded_intermediates() {
    let scale = 100_000_000_000_000_000_000_i128; // 10^20, product is 10^40 > i128
    let mut chart = chart();
    chart.timing = vec![timing(0, positive(scale, 1))];
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(scale, 1),
        initial_multiplier: positive(scale, 1),
        points: Vec::new(),
    });
    let events = effective_scroll(&chart).unwrap().unwrap();
    assert_eq!(events[0].multiplier, Rational::from_i128(scale));
}

#[test]
fn scaling_reference_and_all_multipliers_preserves_q() {
    let make = |scale: i128| {
        let chart = Chart {
            timing: vec![timing(0, positive(500_000, 1))],
            scroll: Some(ScrollMap {
                reference_beat_length: positive(250_000 * scale, 1),
                initial_multiplier: positive(2 * scale, 1),
                points: Vec::new(),
            }),
            ..Chart::default()
        };
        effective_scroll(&chart).unwrap().unwrap()[0].multiplier
    };
    assert_eq!(make(1), make(1000));
    assert_eq!(make(1), rational(4, 1));
}

#[test]
fn changing_only_reference_changes_q() {
    let make = |reference| {
        let chart = Chart {
            timing: vec![timing(0, positive(500_000, 1))],
            scroll: Some(ScrollMap {
                reference_beat_length: positive(reference, 1),
                initial_multiplier: positive(1, 1),
                points: Vec::new(),
            }),
            ..Chart::default()
        };
        effective_scroll(&chart).unwrap().unwrap()[0].multiplier
    };
    assert_eq!(make(500_000), Rational::one());
    assert_eq!(make(250_000), rational(2, 1));
}

#[test]
fn canonical_overflow_is_reported_at_the_offending_event() {
    let timing_points = vec![timing(99, positive(2, 1))];
    let map = ScrollMap {
        reference_beat_length: positive(1, 1),
        initial_multiplier: positive(i128::MAX, 1),
        points: Vec::new(),
    };
    let error = exact_effective_scroll(&timing_points, &map).unwrap_err();
    assert!(error.to_string().contains("99"), "{error}");
}

#[test]
fn duplicate_original_timing_or_scroll_is_never_silently_deduplicated() {
    let timing_points = vec![timing(0, positive(1, 1)), timing(0, positive(1, 1))];
    assert!(exact_effective_scroll(&timing_points, &scroll()).is_err());
    let map = ScrollMap {
        points: vec![
            ScrollPoint {
                at: Time(0),
                multiplier: positive(1, 1),
            },
            ScrollPoint {
                at: Time(0),
                multiplier: positive(2, 1),
            },
        ],
        ..scroll()
    };
    assert!(exact_effective_scroll(&[timing(0, positive(1, 1))], &map).is_err());
}

#[test]
fn osu_lowers_actual_inherited_field_instead_of_q() {
    let mut chart = chart();
    chart.scroll = Some(scroll());
    let exact = effective_scroll(&chart).unwrap().unwrap();
    let descriptor_osu = descriptor(TargetBackend::Osu);
    let event = lower_scroll_event_for_target(
        &exact[0],
        TargetBackend::Osu,
        descriptor_osu.control_time_precision,
        descriptor_osu.control_time_range,
        descriptor_osu.scroll_multiplier_precision,
        descriptor_osu.control_value_range,
    )
    .unwrap();
    assert_eq!(event.exact_multiplier, Rational::one());
    assert_eq!(event.target_value.exact, rational(-100, 1));
    assert_eq!(
        event.target_value.lowered.as_f64().to_bits(),
        (-100.0_f64).to_bits()
    );

    let descriptor_quaver = descriptor(TargetBackend::Quaver);
    let event = lower_scroll_event_for_target(
        &exact[0],
        TargetBackend::Quaver,
        descriptor_quaver.control_time_precision,
        descriptor_quaver.control_time_range,
        descriptor_quaver.scroll_multiplier_precision,
        descriptor_quaver.control_value_range,
    )
    .unwrap();
    assert_eq!(event.target_value.exact, Rational::one());
    assert_eq!(
        event.target_value.lowered.as_f64().to_bits(),
        1.0_f64.to_bits()
    );
}

#[test]
fn arbitrary_precision_formula_can_return_a_canonical_value_after_large_reduction() {
    let left = ExactRational::new(i128::MAX.into(), 1.into()).unwrap();
    let right = ExactRational::new(i128::MAX.into(), 1.into()).unwrap();
    let divisor = left.clone();
    let result = ExactRational::mul_div(&left, &right, &divisor).unwrap();
    assert_eq!(
        result.to_core().unwrap(),
        PositiveRational::from_i128(i128::MAX).unwrap().get()
    );
}
