use bmir_core::*;
use num_bigint::BigInt;
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::num::{NonZeroU16, NonZeroU32};

fn positive(value: i128) -> PositiveRational {
    PositiveRational::new(Rational::from_i128(value)).unwrap()
}

fn chart_with_objects(objects: Vec<ChartObject>) -> Chart {
    Chart {
        objects,
        ..Chart::default()
    }
}

#[test]
fn arithmetic_range_is_decided_only_after_final_reduction() {
    let large = Rational::new(100_000_000_000_000_000_000_i128, 1).unwrap();
    let same = Rational::checked_mul_div(large, large, large).unwrap();
    assert_eq!(same, large);

    // The final numerator is exactly max even though both products are much wider.
    let max = BigInt::from(i128::MAX);
    let reduced = Rational::from_bigints(&max * &max * 2_i32, &max * 2_i32).unwrap();
    assert_eq!(reduced, Rational::from_i128(i128::MAX));

    let tiny = Rational::new(1, i128::MAX).unwrap();
    assert_eq!(tiny.checked_mul(tiny), Err(RationalError::Overflow));
    assert_eq!(
        Rational::from_bigints(BigInt::from(i128::MIN), -1),
        Err(RationalError::Overflow)
    );
    assert_eq!(
        Rational::from_i128(i128::MIN).checked_abs(),
        Err(RationalError::Overflow)
    );

    let three_halves = Rational::new(3, 2).unwrap();
    let four_thirds = Rational::new(4, 3).unwrap();
    assert!(three_halves > four_thirds);
    assert_eq!(three_halves.cmp(&four_thirds), std::cmp::Ordering::Greater);
    assert!(Rational::new(-3, 2).unwrap() < Rational::new(-4, 3).unwrap());
}

#[test]
fn sum_does_not_require_partial_sums_to_fit_core_storage() {
    // max + 1 - 1 = max. The first two values alone would overflow a core accumulator.
    let sum = Rational::sum_exact([
        Rational::from_i128(i128::MAX),
        Rational::from_i128(1),
        Rational::from_i128(-1),
    ])
    .unwrap();
    assert_eq!(sum, Rational::from_i128(i128::MAX));
}

#[test]
fn raw_extension_values_roundtrip_without_value_reinterpretation() {
    let mut nested = BTreeMap::new();
    nested.insert("z".to_owned(), ExtensionValue::from("last"));
    nested.insert(
        "a".to_owned(),
        ExtensionValue::Array(vec![
            JsonNumberToken::new("-0").unwrap().into(),
            JsonNumberToken::new("10.000e-000").unwrap().into(),
            JsonNumberToken::new("999999999999999999999999999999999999999E+999999999999999999")
                .unwrap()
                .into(),
        ]),
    );
    let mut chart = Chart::default();
    chart.extensions.insert(
        ExtensionKey::new("vendor_1:data.v1").unwrap(),
        ExtensionValue::Object(nested),
    );
    let encoded = to_string_canonical(&chart).unwrap();
    assert!(encoded.contains("10.000e-000"));
    assert!(encoded.contains("999999999999999999999999999999999999999E+999999999999999999"));
    assert!(encoded.find("\"a\"").unwrap() < encoded.find("\"z\"").unwrap());
    assert_eq!(read(Cursor::new(encoded.as_bytes())).unwrap(), chart);
}

#[test]
fn duplicate_keys_are_rejected_in_extension_objects_at_arbitrary_depth() {
    let json = r#"{
        "format":"bmir","version":"1.0",
        "metadata":{"title":"","artist":"","creator":"","difficulty":""},
        "key_count":4,"media":{},
        "timing":[{"at_us":"0","beat_length_us":"500000/1","meter":4}],
        "scroll":null,"objects":[],
        "extensions":{"test:x":[{"deep":{"same":1,"same":2}}]}
    }"#;
    assert_eq!(
        read_str(json).unwrap_err().kind,
        ReadErrorKind::DuplicateKey
    );
}

#[test]
fn invalid_utf8_is_not_lossily_decoded() {
    let error = read(Cursor::new(vec![0xff, b'{', b'}'])).unwrap_err();
    assert_eq!(error.kind, ReadErrorKind::Utf8);
    assert_eq!(error.diagnostic().source, DiagnosticSource::Codec);
}

#[test]
fn every_core_number_kind_rejects_json_number_or_float_substitution() {
    let canonical = to_string_canonical(&Chart::default()).unwrap();
    for (from, to) in [
        ("\"at_us\":\"0\"", "\"at_us\":0.0"),
        ("\"key_count\":4", "\"key_count\":\"4\""),
        ("\"key_count\":4", "\"key_count\":4e0"),
        ("\"meter\":4", "\"meter\":4.0"),
        (
            "\"beat_length_us\":\"500000/1\"",
            "\"beat_length_us\":500000",
        ),
    ] {
        let modified = canonical.replacen(from, to, 1);
        assert!(read_str(&modified).is_err(), "{from} -> {to}");
    }
}

#[test]
fn integer_string_boundaries_are_exact() {
    let canonical = to_string_canonical(&Chart::default()).unwrap();
    for valid in [i64::MIN.to_string(), i64::MAX.to_string()] {
        let modified = canonical.replace("\"at_us\":\"0\"", &format!("\"at_us\":\"{valid}\""));
        let chart = read_str(&modified).unwrap();
        assert_eq!(chart.timing[0].at.to_string(), valid);
    }
    for invalid in [
        "9223372036854775808".to_owned(),
        "-9223372036854775809".to_owned(),
        "+1".to_owned(),
        "-0".to_owned(),
        "00".to_owned(),
        "01".to_owned(),
        "-01".to_owned(),
        "1e0".to_owned(),
        "1.0".to_owned(),
        "1ms".to_owned(),
    ] {
        let modified = canonical.replace("\"at_us\":\"0\"", &format!("\"at_us\":\"{invalid}\""));
        assert!(read_str(&modified).is_err(), "{invalid}");
    }

    let mut chart =
        chart_with_objects(vec![ChartObject::tap(ObjectId(u64::MAX), Lane(0), Time(0))]);
    let encoded = to_string_canonical(&chart).unwrap();
    assert_eq!(
        read_str(&encoded).unwrap().objects[0].id,
        ObjectId(u64::MAX)
    );
    chart.objects[0].id = ObjectId(0);
    let zero_id = to_string_canonical(&chart).unwrap();
    assert_eq!(read_str(&zero_id).unwrap().objects[0].id, ObjectId(0));
    for invalid in ["00", "01", "+1", "-1", "1e0", "18446744073709551616"] {
        let modified = zero_id.replace("\"id\":\"0\"", &format!("\"id\":\"{invalid}\""));
        assert_eq!(
            read_str(&modified).unwrap_err().kind,
            ReadErrorKind::Numeric,
            "{invalid}"
        );
    }
}

#[test]
fn unknown_fields_are_not_treated_as_extensions() {
    let canonical = to_string_canonical(&Chart::default()).unwrap();
    let changes = [
        ("\"title\":\"\"", "\"title\":\"\",\"vendor:x\":null"),
        ("\"media\":{", "\"media\":{\"vendor:x\":null,"),
        (
            "\"beat_length_us\":\"500000/1\"",
            "\"beat_length_us\":\"500000/1\",\"vendor:x\":null",
        ),
    ];
    for (from, to) in changes {
        let modified = canonical.replacen(from, to, 1);
        assert_eq!(
            read_str(&modified).unwrap_err().kind,
            ReadErrorKind::UnknownField
        );
    }
}

#[test]
fn canonical_output_is_invariant_under_legal_array_permutation() {
    let mut chart = sample_chart();
    chart.objects = vec![
        ChartObject::tap(ObjectId(6), Lane(0), Time(2_000_000)),
        ChartObject::tap(ObjectId(5), Lane(2), Time(500_000)),
        chart.objects[2].clone(),
        chart.objects[0].clone(),
        chart.objects[1].clone(),
    ];
    chart.objects.reverse();
    chart.timing.reverse();
    chart.scroll.as_mut().unwrap().points.push(ScrollPoint {
        at: Time(1_000_000),
        multiplier: positive(2),
    });
    chart.scroll.as_mut().unwrap().points.reverse();
    let first = to_string_canonical(&chart).unwrap();
    chart.objects.rotate_left(2);
    chart.timing.reverse();
    chart.scroll.as_mut().unwrap().points.reverse();
    let second = to_string_canonical(&chart).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        first,
        to_string_canonical(&read_str(&first).unwrap()).unwrap()
    );
}

#[test]
fn codec_does_not_secretly_repair_semantic_errors() {
    let negative_hold = chart_with_objects(vec![ChartObject::hold(
        ObjectId(1),
        Lane(0),
        Time(10),
        Time(9),
    )]);
    // Invalid charts cannot be emitted, but a manually supplied valid JSON
    // shape with a negative hold is decoded and diagnosed by validation.
    let valid = to_string_canonical(&chart_with_objects(vec![ChartObject::hold(
        ObjectId(1),
        Lane(0),
        Time(0),
        Time(1),
    )]))
    .unwrap();
    let invalid = valid
        .replace("\"end_us\":\"1\"", "\"end_us\":\"-1\"")
        .replace("\"start_us\":\"0\"", "\"start_us\":\"10\"");
    let decoded = read_str(&invalid).unwrap();
    assert!(
        decoded
            .validate()
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code == codes::E_BMIR_HOLD_DURATION })
    );
    assert!(negative_hold.validate().has_errors());
}

#[test]
fn writer_validates_before_writing_any_bytes() {
    let chart = chart_with_objects(vec![ChartObject::tap(ObjectId(1), Lane(4), Time(0))]);
    let mut output = b"unchanged".to_vec();
    assert!(matches!(
        write_canonical(&chart, &mut output),
        Err(WriteError::Validation(_))
    ));
    assert_eq!(output, b"unchanged");
}

#[test]
fn asset_path_rules_cover_traversal_absolute_unc_and_segments() {
    for path in [
        "",
        "/audio.ogg",
        "../audio.ogg",
        "a/../b",
        "./a",
        "a//b",
        "a/",
        "a\\b",
        "\\\\server\\share",
        "//server/share",
        "C:audio.ogg",
        "z:/audio",
        "line\nfeed",
    ] {
        let mut chart = Chart::default();
        chart.media.audio = Some(AssetRef::new(path));
        assert!(
            chart
                .validate()
                .diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.code == codes::E_BMIR_ASSET_PATH }),
            "{path:?}"
        );
    }
    for path in [
        "audio.ogg",
        "dir/audio.ogg",
        "~audio",
        "dir:name/audio",
        ".hidden/audio",
    ] {
        let mut chart = Chart::default();
        chart.media.audio = Some(AssetRef::new(path));
        assert!(!chart.validate().has_errors(), "{path:?}");
    }
}

#[test]
fn sha256_accepts_only_exact_lowercase_ascii_hex() {
    for valid in ["0".repeat(64), "0123456789abcdef".repeat(4)] {
        let mut chart = Chart::default();
        chart.media.audio = Some(AssetRef::new("a").with_sha256(valid));
        assert!(!chart.validate().has_errors());
    }
    for invalid in [
        "a".repeat(63),
        "a".repeat(65),
        "A".repeat(64),
        "g".repeat(64),
        "０".repeat(64),
    ] {
        let mut chart = Chart::default();
        chart.media.audio = Some(AssetRef::new("a").with_sha256(invalid));
        assert!(
            chart
                .validate()
                .diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.code == codes::E_BMIR_ASSET_SHA256 })
        );
    }
}

#[test]
fn extension_key_and_all_metadata_fields_are_validated() {
    let encoded = to_string_canonical(&Chart::default()).unwrap().replacen(
        "\"extensions\":{}",
        "\"extensions\":{\"not-namespaced\":null}",
        1,
    );
    let mut chart = read_str(&encoded).unwrap();
    assert!(
        chart
            .validate()
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code == codes::E_BMIR_EXTENSION_KEY })
    );
    assert!(to_string_canonical(&chart).is_err());

    chart.extensions.clear();
    chart.metadata.title_unicode = Some("nul\0".to_owned());
    chart.metadata.artist = "cr\r".to_owned();
    chart.metadata.creator = "lf\n".to_owned();
    chart.metadata.difficulty = "tab\t".to_owned();
    chart.metadata.source = "cancel\u{18}".to_owned();
    chart
        .metadata
        .tags
        .insert("non-breaking\u{a0}space".to_owned());
    let report = chart.validate();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == codes::E_BMIR_METADATA_CONTROL)
            .count(),
        5
    );
    assert!(
        report
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == codes::E_BMIR_TAG)
    );
}

#[test]
fn timing_and_scroll_duplicate_and_coverage_errors_carry_locations() {
    let mut chart = chart_with_objects(vec![ChartObject::hold(
        ObjectId(7),
        Lane(0),
        Time(-5),
        Time(10),
    )]);
    chart.timing = vec![TimingPoint {
        at: Time(0),
        beat_length: positive(500_000),
        meter: NonZeroU16::new(4).unwrap(),
    }];
    chart.timing.push(TimingPoint {
        at: Time(0),
        beat_length: positive(400_000),
        meter: NonZeroU16::new(3).unwrap(),
    });
    chart.scroll = Some(ScrollMap {
        reference_beat_length: positive(500_000),
        initial_multiplier: positive(1),
        points: vec![
            ScrollPoint {
                at: Time(-1),
                multiplier: positive(1),
            },
            ScrollPoint {
                at: Time(-1),
                multiplier: positive(2),
            },
        ],
    });
    let report = chart.validate();
    for code in [
        codes::E_BMIR_FIRST_TIMING,
        codes::E_BMIR_TIMING_DUPLICATE,
        codes::E_BMIR_SCROLL_DUPLICATE,
    ] {
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code)
        );
    }
    let first = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == codes::E_BMIR_FIRST_TIMING)
        .unwrap();
    assert!(
        first
            .related
            .iter()
            .any(|location| location.object_id == Some(ObjectId(7)))
    );
    assert!(
        first
            .related
            .iter()
            .any(|location| location.time == Some(Time(-1)))
    );
}

#[test]
fn every_builtin_pass_rejects_extensions_before_its_main_operation() {
    let mut chart = Chart::default();
    chart.extensions.insert(
        ExtensionKey::new("source:lane-state").unwrap(),
        ExtensionValue::Null,
    );
    let original = chart.clone();
    let options = PassOptions::default();
    let reverse = [Lane(3), Lane(2), Lane(1), Lane(0)];
    let outcomes = [
        mirror(&chart, &options).unwrap_err(),
        remap_lanes(&chart, chart.key_count, &reverse, &options).unwrap_err(),
        drop_objects(&chart, |_| false, &options).unwrap_err(),
        drop_mines(&chart, &options).unwrap_err(),
        shift_time(&chart, 1, &options).unwrap_err(),
    ];
    for outcome in outcomes {
        assert_eq!(
            outcome.diagnostics[0].code,
            codes::E_BMIR_TRANSFORM_EXTENSIONS
        );
        assert!(outcome.diagnostics[0].message.contains("source:lane-state"));
    }
    assert_eq!(chart, original);
}

#[test]
fn every_builtin_pass_drop_all_policy_produces_auditable_warnings() {
    let mut chart = sample_chart();
    chart.extensions.insert(
        ExtensionKey::new("test:root").unwrap(),
        ExtensionValue::Bool(true),
    );
    chart.objects[0].extensions.insert(
        ExtensionKey::new("test:object").unwrap(),
        ExtensionValue::Bool(false),
    );
    let options = PassOptions {
        extensions: PassExtensionPolicy::DropAll,
    };
    let reverse = [Lane(3), Lane(2), Lane(1), Lane(0)];
    let outputs = [
        mirror(&chart, &options).unwrap(),
        remap_lanes(&chart, chart.key_count, &reverse, &options).unwrap(),
        drop_objects(&chart, |_| false, &options).unwrap(),
        shift_time(&chart, 0, &options).unwrap(),
    ];
    for output in outputs {
        assert!(output.chart.extensions.is_empty());
        assert!(
            output
                .chart
                .objects
                .iter()
                .all(|object| object.extensions.is_empty())
        );
        assert_eq!(
            output
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code == codes::W_PASS_DROP_EXTENSIONS)
                .count(),
            2
        );
        assert!(!output.chart.validate().has_errors());
    }
}

#[test]
fn drop_all_still_reports_extensions_on_an_object_being_dropped() {
    let chart = sample_chart();
    let mut chart = chart;
    chart.objects[2].extensions.insert(
        ExtensionKey::new("test:mine").unwrap(),
        ExtensionValue::Null,
    );
    let output = drop_mines(
        &chart,
        &PassOptions {
            extensions: PassExtensionPolicy::DropAll,
        },
    )
    .unwrap();
    assert!(output.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == codes::W_PASS_DROP_EXTENSIONS
            && diagnostic
                .location
                .as_ref()
                .and_then(|location| location.object_id)
                == Some(ObjectId(3))
    }));
    assert!(output.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == codes::W_PASS_DROP_OBJECTS
            && diagnostic
                .location
                .as_ref()
                .and_then(|location| location.object_id)
                == Some(ObjectId(3))
    }));
}

#[test]
fn time_shift_checks_both_i64_limits_and_all_temporal_fields() {
    let mut chart = Chart::default();
    chart.timing[0].at = Time(i64::MIN);
    chart.media.preview_time = Some(Time(i64::MAX));
    chart.objects = vec![ChartObject::hold(
        ObjectId(1),
        Lane(0),
        Time(i64::MIN),
        Time(i64::MIN + 1),
    )];
    let original = chart.clone();
    let failure = shift_time(&chart, -1, &PassOptions::default()).unwrap_err();
    assert!(failure.diagnostics.len() >= 2);
    assert_eq!(chart, original);

    let chart = chart_with_objects(vec![ChartObject::tap(ObjectId(1), Lane(0), Time(i64::MAX))]);
    let failure = shift_time(&chart, i64::MAX, &PassOptions::default()).unwrap_err();
    assert!(failure.diagnostics.iter().any(|diagnostic| {
        diagnostic
            .location
            .as_ref()
            .and_then(|location| location.object_id)
            == Some(ObjectId(1))
    }));
}

#[test]
fn remap_allows_noncolliding_chords_but_not_same_lane_heads() {
    let chart = chart_with_objects(vec![
        ChartObject::tap(ObjectId(1), Lane(0), Time(0)),
        ChartObject::tap(ObjectId(2), Lane(1), Time(0)),
        ChartObject::tap(ObjectId(3), Lane(1), Time(1)),
    ]);
    let output = remap_lanes(
        &chart,
        KeyCount::from(NonZeroU32::new(2).unwrap()),
        &[Lane(0), Lane(1), Lane(0), Lane(1)],
        &PassOptions::default(),
    )
    .unwrap();
    assert!(
        output
            .chart
            .objects
            .iter()
            .any(|object| object.id == ObjectId(1) && object.lane == Lane(0))
    );
    assert!(
        output
            .chart
            .objects
            .iter()
            .any(|object| object.id == ObjectId(2) && object.lane == Lane(1))
    );

    let failure = remap_lanes(
        &chart,
        KeyCount::new(1).unwrap(),
        &[Lane(0), Lane(0), Lane(0), Lane(0)],
        &PassOptions::default(),
    )
    .unwrap_err();
    assert!(
        failure
            .diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code == codes::E_BMIR_OBJECT_OVERLAP })
    );
}

proptest! {
    #[test]
    fn rational_roundtrip_and_invariants(numerator: i128, denominator: i128) {
        if let Ok(value) = Rational::new(numerator, denominator) {
            prop_assert!(value.denominator() > 0);
            if value.is_zero() {
                prop_assert_eq!(value, Rational::zero());
            }
            let text = value.to_string();
            prop_assert_eq!(text.parse::<Rational>().unwrap(), value);
        } else if denominator == 0 {
            prop_assert_eq!(
                Rational::new(numerator, denominator),
                Err(RationalError::ZeroDenominator)
            );
        } else {
            prop_assert_eq!(
                Rational::new(numerator, denominator),
                Err(RationalError::Overflow)
            );
        }
    }

    #[test]
    fn rational_order_is_exact(a: i128, b: i128, c: i128, d: i128) {
        if let (Ok(left), Ok(right)) = (Rational::new(a, b), Rational::new(c, d)) {
            let expected = (BigInt::from(left.numerator()) * BigInt::from(right.denominator()))
                .cmp(&(BigInt::from(right.numerator()) * BigInt::from(left.denominator())));
            prop_assert_eq!(left.cmp(&right), expected);
            prop_assert_eq!(left.partial_cmp(&right), Some(expected));
        }
    }

    #[test]
    fn strict_parser_never_panics_on_unicode_text(input: String) {
        let _ = read_str(&input);
    }
}
