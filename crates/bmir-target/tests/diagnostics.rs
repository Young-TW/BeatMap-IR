use bmir_core::{
    Diagnostic, DiagnosticSource, Lane, Location, ObjectId, OutputPath, PassId, Severity, TargetId,
    Time,
};
use bmir_target::{
    compare_diagnostics, compare_locations, sort_diagnostics, sort_locations, target_diagnostic,
};

fn object_location(id: u64, time: i64, lane: u32, path: &str) -> Location {
    Location::new()
        .with_object_id(ObjectId(id))
        .with_time(Time(time))
        .with_lane(Lane(lane))
        .with_json_path(path)
}

#[test]
fn location_key_uses_the_specified_tuple_not_insertion_order() {
    let mut locations = vec![
        object_location(2, 0, 0, "first-inserted"),
        object_location(1, 20, 0, "later-time"),
        object_location(1, 10, 1, "later-lane"),
        object_location(1, 10, 0, "z"),
        object_location(1, 10, 0, "a"),
        Location::new().with_json_path("none-is-first"),
    ];
    let expected = vec![
        Location::new().with_json_path("none-is-first"),
        object_location(1, 10, 0, "a"),
        object_location(1, 10, 0, "z"),
        object_location(1, 10, 1, "later-lane"),
        object_location(1, 20, 0, "later-time"),
        object_location(2, 0, 0, "first-inserted"),
    ];
    locations.push(locations[3].clone());
    sort_locations(&mut locations);
    assert_eq!(locations, expected);
}

#[test]
fn location_key_compares_output_paths_by_utf8_bytes() {
    let left = Location::new().with_output_path(OutputPath::new("a").unwrap());
    let right = Location::new().with_output_path(OutputPath::new("z").unwrap());
    assert!(compare_locations(&left, &right).is_lt());
    assert!(compare_locations(&Location::new(), &left).is_lt());
}

#[test]
fn diagnostics_sort_by_severity_source_code_locations_then_message() {
    let mut diagnostics = vec![
        Diagnostic::info(DiagnosticSource::Cli, "Z", "last"),
        Diagnostic::warning(DiagnosticSource::Core, "Z", "warning"),
        Diagnostic::error(DiagnosticSource::Core, "Z", "z-message"),
        Diagnostic::error(DiagnosticSource::Core, "A", "a-code"),
        Diagnostic::error(
            DiagnosticSource::Target(TargetId::from("a")),
            "A",
            "target-a",
        ),
        Diagnostic::error(DiagnosticSource::Pass(PassId::from("a")), "A", "pass-a"),
    ];
    let original = diagnostics.clone();
    diagnostics.extend(original.clone());
    diagnostics.reverse();
    sort_diagnostics(&mut diagnostics);
    assert_eq!(diagnostics.len(), original.len());
    let keys: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.severity,
                diagnostic.code.as_str(),
                diagnostic.message.as_str(),
            )
        })
        .collect();
    assert_eq!(keys[0], (Severity::Error, "A", "a-code"));
    assert_eq!(keys[1], (Severity::Error, "Z", "z-message"));
    assert_eq!(keys[2], (Severity::Error, "A", "target-a"));
    assert_eq!(keys[3], (Severity::Error, "A", "pass-a"));
    assert_eq!(keys[4].0, Severity::Warning);
    assert_eq!(keys[5].0, Severity::Info);
    assert!(compare_diagnostics(&diagnostics[0], &diagnostics[0]).is_eq());
}

#[test]
fn related_locations_are_sorted_deduplicated_before_deduping_diagnostics() {
    let b = object_location(2, 0, 0, "b");
    let a = object_location(1, 0, 0, "a");
    let target = TargetId::from("test");
    let first = target_diagnostic(
        target.clone(),
        Severity::Warning,
        "W_TEST",
        "message",
        None,
        vec![b.clone(), a.clone(), b.clone()],
    );
    let second = target_diagnostic(
        target,
        Severity::Warning,
        "W_TEST",
        "message",
        None,
        vec![a.clone(), b.clone()],
    );
    let mut diagnostics = vec![first, second];
    sort_diagnostics(&mut diagnostics);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].related, vec![a, b]);
}

#[test]
fn identical_code_and_primary_still_use_related_vector_and_message_tiebreakers() {
    let target = TargetId::from("test");
    let first = target_diagnostic(
        target.clone(),
        Severity::Error,
        "E_TEST",
        "a",
        None,
        Vec::new(),
    );
    let second = target_diagnostic(target, Severity::Error, "E_TEST", "b", None, Vec::new());
    assert!(compare_diagnostics(&first, &second).is_lt());
}
