//! Chart-level semantic validation with deterministic, collect-all diagnostics.

use crate::{
    Chart, ChartObject, Diagnostic, DiagnosticSource, ExtensionKey, Lane, Location, Metadata, Time,
    ValidationErrors, ValidationReport, codes,
};
use std::collections::BTreeMap;

type IndexedObject<'a> = (usize, &'a ChartObject);
type ObjectGroups<'a> = (Vec<IndexedObject<'a>>, Vec<IndexedObject<'a>>);

/// Validates all independent BMIR core invariants.
///
/// Syntax and constructor-enforced invariants (for example nonzero key count
/// and positive-rational wrappers) are not weakened by the public fields.
/// Arrays need not be pre-sorted.
pub fn validate(chart: &Chart) -> ValidationReport {
    let mut diagnostics = Vec::new();

    if chart.format.as_str() != "bmir" {
        // FormatTag currently has one variant; retain this semantic check at
        // the boundary so adding another tag cannot silently bypass it.
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_FORMAT,
                "BMIR chart format must be 'bmir'",
            )
            .with_location(Location::new().with_json_path("$.format")),
        );
    }
    if !chart.version.is_supported() {
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_VERSION,
                format!("unsupported BMIR format version {}", chart.version),
            )
            .with_location(Location::new().with_json_path("$.version")),
        );
    }

    let objects = chart.canonical_objects();
    validate_objects(chart, &objects, &mut diagnostics);
    validate_timing_and_scroll(chart, &objects, &mut diagnostics);
    validate_metadata(&chart.metadata, &mut diagnostics);
    if let Some(asset) = &chart.media.audio {
        validate_asset(asset, "$.media.audio", &mut diagnostics);
    }
    if let Some(asset) = &chart.media.background {
        validate_asset(asset, "$.media.background", &mut diagnostics);
    }
    validate_extensions(&chart.extensions, None, "$.extensions", &mut diagnostics);
    for (index, object) in objects.iter().enumerate() {
        validate_extensions(
            &object.extensions,
            Some((index, object)),
            &format!("$.objects[{index}].extensions"),
            &mut diagnostics,
        );
    }

    crate::features_validation::validate_features(chart, &mut diagnostics);

    ValidationReport::from_diagnostics(diagnostics)
}

/// Validates a chart and returns only success/failure, retaining every error
/// and warning in the failure value. Core warnings do not block emission.
///
/// # Errors
///
/// Returns [`ValidationErrors`] containing every sorted diagnostic when at
/// least one core error is present.
pub fn validate_for_emit(chart: &Chart) -> Result<(), ValidationErrors> {
    let report = validate(chart);
    if report.has_errors() {
        Err(ValidationErrors {
            diagnostics: report.diagnostics,
        })
    } else {
        Ok(())
    }
}

impl Chart {
    pub fn validate(&self) -> ValidationReport {
        validate(self)
    }

    /// Checks whether this chart can be emitted without core errors.
    ///
    /// # Errors
    ///
    /// Returns [`ValidationErrors`] containing all diagnostics if validation
    /// finds any errors.
    pub fn validate_for_emit(&self) -> Result<(), ValidationErrors> {
        validate_for_emit(self)
    }
}

fn validate_objects(chart: &Chart, objects: &[&ChartObject], diagnostics: &mut Vec<Diagnostic>) {
    let mut by_id: BTreeMap<_, Vec<(usize, &ChartObject)>> = BTreeMap::new();
    let mut by_lane: BTreeMap<Lane, Vec<(usize, &ChartObject)>> = BTreeMap::new();

    for (index, object) in objects.iter().copied().enumerate() {
        validate_object_shape(chart, index, object, diagnostics);
        by_id.entry(object.id).or_default().push((index, object));
        by_lane
            .entry(object.lane)
            .or_default()
            .push((index, object));
    }

    for (id, entries) in by_id {
        if entries.len() > 1 {
            let (first_index, first) = entries[0];
            diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Core,
                    codes::E_BMIR_DUP_ID,
                    format!("ObjectId {id} occurs {} times", entries.len()),
                )
                .with_location(object_location(first_index, first))
                .with_related(
                    entries
                        .iter()
                        .skip(1)
                        .map(|(index, object)| object_location(*index, object)),
                ),
            );
        }
    }

    for entries in by_lane.values() {
        let playable: Vec<_> = entries
            .iter()
            .copied()
            .filter(|(_, object)| object.kind.is_playable())
            .collect();
        validate_playable_intervals(&playable, diagnostics);

        let mut at_time: BTreeMap<Time, ObjectGroups<'_>> = BTreeMap::new();
        for (index, object) in entries.iter().copied() {
            let pair = at_time.entry(object.start_time()).or_default();
            if object.kind.is_mine() {
                pair.0.push((index, object));
            } else if object.kind.is_playable() {
                pair.1.push((index, object));
            }
        }
        for (_, (mines, playables)) in at_time {
            if playables.is_empty() {
                continue;
            }
            for (mine_index, mine) in mines {
                diagnostics.push(
                    Diagnostic::warning(
                        DiagnosticSource::Core,
                        codes::W_BMIR_MINE_PLAYABLE,
                        format!(
                            "mine {} shares a lane and time with playable object(s) {}",
                            mine.id,
                            join_ids(playables.iter().map(|(_, object)| *object))
                        ),
                    )
                    .with_location(object_location(mine_index, mine))
                    .with_related(
                        playables
                            .iter()
                            .map(|(index, object)| object_location(*index, object)),
                    ),
                );
            }
        }
    }
}

fn validate_object_shape(
    chart: &Chart,
    index: usize,
    object: &ChartObject,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if object.lane.get() >= chart.key_count.get() {
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_LANE_RANGE,
                format!(
                    "object {} uses lane {}, but chart key count is {}",
                    object.id, object.lane, chart.key_count
                ),
            )
            .with_location(
                object_location(index, object).with_json_path(format!("$.objects[{index}].lane")),
            ),
        );
    }
    if let crate::ObjectKind::Hold { start, end } | crate::ObjectKind::MineHold { start, end } =
        object.kind
    {
        if end <= start {
            diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Core,
                    codes::E_BMIR_HOLD_DURATION,
                    format!(
                        "hold {} must have end_us > start_us ({} <= {})",
                        object.id, end, start
                    ),
                )
                .with_location(
                    object_location(index, object)
                        .with_json_path(format!("$.objects[{index}].kind.end_us")),
                ),
            );
        }
    }
}

fn validate_playable_intervals(objects: &[IndexedObject<'_>], diagnostics: &mut Vec<Diagnostic>) {
    let mut cursor = 0;
    while cursor < objects.len() {
        let start = objects[cursor].1.start_time();
        let mut end = cursor + 1;
        while end < objects.len() && objects[end].1.start_time() == start {
            end += 1;
        }
        if end - cursor > 1 {
            let (first_index, first) = objects[cursor];
            diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Core,
                    codes::E_BMIR_OBJECT_OVERLAP,
                    format!(
                        "same-lane playable heads collide at {start}: {}",
                        join_ids(objects[cursor..end].iter().map(|(_, object)| *object))
                    ),
                )
                .with_location(
                    object_location(first_index, first)
                        .with_json_path(format!("$.objects[{first_index}].kind")),
                )
                .with_related(
                    objects[cursor + 1..end]
                        .iter()
                        .map(|(index, object)| object_location(*index, object)),
                ),
            );
        }
        cursor = end;
    }

    // Tracking the longest active hold avoids quadratic behavior on dense
    // charts and also catches a long hold spanning an intervening tap.
    let mut active_hold: Option<(usize, &ChartObject)> = None;
    for &(index, object) in objects {
        let start = object.start_time();
        if let Some((hold_index, hold)) = active_hold {
            if hold.end_time() > start && hold.start_time() != start {
                diagnostics.push(
                    Diagnostic::error(
                        DiagnosticSource::Core,
                        codes::E_BMIR_OBJECT_OVERLAP,
                        format!(
                            "hold {} ends at {}, after object {} starts at {start}",
                            hold.id,
                            hold.end_time(),
                            object.id
                        ),
                    )
                    .with_location(object_location(index, object))
                    .with_related([object_location(hold_index, hold)]),
                );
            }
        }
        if object.kind.is_hold()
            && active_hold.is_none_or(|(_, current)| {
                (object.end_time(), object.id) > (current.end_time(), current.id)
            })
        {
            active_hold = Some((index, object));
        }
    }
}

fn validate_timing_and_scroll(
    chart: &Chart,
    objects: &[&ChartObject],
    diagnostics: &mut Vec<Diagnostic>,
) {
    if chart.timing.is_empty() {
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_TIMING_EMPTY,
                "a BMIR chart requires at least one timing point",
            )
            .with_location(Location::new().with_json_path("$.timing")),
        );
    }

    let timing = chart.canonical_timing();
    let mut cursor = 0;
    while cursor < timing.len() {
        let at = timing[cursor].at;
        let mut end = cursor + 1;
        while end < timing.len() && timing[end].at == at {
            end += 1;
        }
        if end - cursor > 1 {
            diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Core,
                    codes::E_BMIR_TIMING_DUPLICATE,
                    format!("{} timing points occur at {at}", end - cursor),
                )
                .with_location(
                    Location::new()
                        .with_time(at)
                        .with_json_path(format!("$.timing[{cursor}]")),
                )
                .with_related((cursor + 1..end).map(|index| {
                    Location::new()
                        .with_time(at)
                        .with_json_path(format!("$.timing[{index}]"))
                })),
            );
        }
        cursor = end;
    }

    if let Some(scroll) = &chart.scroll {
        let points = Chart::canonical_scroll_points(scroll);
        let mut cursor = 0;
        while cursor < points.len() {
            let at = points[cursor].at;
            let mut end = cursor + 1;
            while end < points.len() && points[end].at == at {
                end += 1;
            }
            if end - cursor > 1 {
                diagnostics.push(
                    Diagnostic::error(
                        DiagnosticSource::Core,
                        codes::E_BMIR_SCROLL_DUPLICATE,
                        format!("{} scroll points occur at {at}", end - cursor),
                    )
                    .with_location(
                        Location::new()
                            .with_time(at)
                            .with_json_path(format!("$.scroll.points[{cursor}]")),
                    )
                    .with_related((cursor + 1..end).map(|index| {
                        Location::new()
                            .with_time(at)
                            .with_json_path(format!("$.scroll.points[{index}]"))
                    })),
                );
            }
            cursor = end;
        }
    }

    if let Some(first_timing) = timing.first() {
        validate_timing_coverage(chart, objects, first_timing.at, diagnostics);
    }
}

fn validate_timing_coverage(
    chart: &Chart,
    objects: &[&ChartObject],
    first_at: Time,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut uncovered = Vec::new();
    for (index, object) in objects.iter().copied().enumerate() {
        if object.start_time() < first_at {
            uncovered.push(
                object_location(index, object).with_json_path(format!("$.objects[{index}].kind")),
            );
        }
        if object.end_time() != object.start_time() && object.end_time() < first_at {
            let mut location = object_location(index, object).with_time(object.end_time());
            location.json_path = Some(format!("$.objects[{index}].kind.end_us"));
            uncovered.push(location);
        }
    }
    if let Some(scroll) = &chart.scroll {
        for (index, point) in Chart::canonical_scroll_points(scroll)
            .into_iter()
            .enumerate()
        {
            if point.at < first_at {
                uncovered.push(
                    Location::new()
                        .with_time(point.at)
                        .with_json_path(format!("$.scroll.points[{index}].at_us")),
                );
            }
        }
    }
    if !uncovered.is_empty() {
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_FIRST_TIMING,
                format!(
                    "first timing point at {first_at} does not cover {} earlier event time(s)",
                    uncovered.len()
                ),
            )
            .with_location(
                Location::new()
                    .with_time(first_at)
                    .with_json_path("$.timing[0].at_us"),
            )
            .with_related(uncovered),
        );
    }
}

fn validate_metadata(metadata: &Metadata, diagnostics: &mut Vec<Diagnostic>) {
    for (name, value) in [
        ("title", &metadata.title),
        ("artist", &metadata.artist),
        ("creator", &metadata.creator),
        ("difficulty", &metadata.difficulty),
        ("source", &metadata.source),
    ] {
        validate_metadata_text(&format!("$.metadata.{name}"), value, diagnostics);
    }
    for (name, value) in [
        ("title_unicode", &metadata.title_unicode),
        ("artist_unicode", &metadata.artist_unicode),
    ] {
        if let Some(value) = value {
            validate_metadata_text(&format!("$.metadata.{name}"), value, diagnostics);
        }
    }
    for tag in &metadata.tags {
        let path = format!("$.metadata.tags[{}]", json_string(tag));
        validate_metadata_text(&path, tag, diagnostics);
        if tag.is_empty() || tag.chars().any(char::is_whitespace) {
            diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Core,
                    codes::E_BMIR_TAG,
                    format!(
                        "metadata tag {tag:?} must be nonempty and contain no Unicode whitespace"
                    ),
                )
                .with_location(Location::new().with_json_path(path)),
            );
        }
    }
}

pub(crate) fn validate_metadata_text(path: &str, value: &str, diagnostics: &mut Vec<Diagnostic>) {
    if let Some(character) = value.chars().find(|character| character.is_control()) {
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_METADATA_CONTROL,
                format!(
                    "metadata text contains Unicode control character U+{:04X}",
                    character as u32
                ),
            )
            .with_location(Location::new().with_json_path(path)),
        );
    }
}

pub(crate) fn validate_asset(
    asset: &crate::AssetRef,
    path: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let candidate = &asset.path;
    let mut reasons = Vec::new();
    if candidate.is_empty() {
        reasons.push("path is empty");
    }
    if candidate.starts_with('/') {
        reasons.push("path is absolute");
    }
    if candidate.chars().any(char::is_control) {
        reasons.push("path contains a Unicode control character");
    }
    if candidate.contains('\\') {
        reasons.push("path contains a backslash");
    }
    let bytes = candidate.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        reasons.push("path has a Windows drive prefix");
    }
    if candidate.split('/').any(str::is_empty) {
        reasons.push("path has an empty segment");
    }
    if candidate
        .split('/')
        .any(|segment| matches!(segment, "." | ".."))
    {
        reasons.push("path has a '.' or '..' segment");
    }
    if !reasons.is_empty() {
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_ASSET_PATH,
                format!("invalid asset path {candidate:?}: {}", reasons.join("; ")),
            )
            .with_location(Location::new().with_json_path(format!("{path}.path"))),
        );
    }
    if let Some(sha256) = &asset.sha256 {
        if sha256.len() != 64
            || !sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Core,
                    codes::E_BMIR_ASSET_SHA256,
                    "sha256 must contain exactly 64 lowercase hexadecimal characters",
                )
                .with_location(Location::new().with_json_path(format!("{path}.sha256"))),
            );
        }
    }
}

fn validate_extensions(
    extensions: &crate::ExtensionMap,
    object: Option<(usize, &ChartObject)>,
    base: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for key in extensions.keys() {
        if !key.is_valid() {
            let mut location =
                Location::new().with_json_path(format!("{base}[{}]", json_string(key.as_str())));
            if let Some((index, object)) = object {
                location = object_location(index, object);
                location.json_path = Some(format!("{base}[{}]", json_string(key.as_str())));
            }
            diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Core,
                    codes::E_BMIR_EXTENSION_KEY,
                    format!("invalid extension key {:?}", key.as_str()),
                )
                .with_location(location),
            );
        }
    }
}

fn object_location(index: usize, object: &ChartObject) -> Location {
    Location {
        object_id: Some(object.id),
        time: Some(object.start_time()),
        lane: Some(object.lane),
        json_path: Some(format!("$.objects[{index}].kind")),
        output_path: None,
    }
}

pub(crate) fn extension_location(
    key: &ExtensionKey,
    base: &str,
    object: Option<(usize, &ChartObject)>,
) -> Location {
    let mut location = object.map_or_else(Location::new, |(index, object)| {
        object_location(index, object)
    });
    location.json_path = Some(format!("{base}[{}]", json_string(key.as_str())));
    location
}

pub(crate) fn object_path_location(index: usize, object: &ChartObject) -> Location {
    object_location(index, object)
}

fn join_ids<'a>(objects: impl IntoIterator<Item = &'a ChartObject>) -> String {
    let mut ids: Vec<_> = objects.into_iter().map(|object| object.id).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn json_string(value: &str) -> String {
    serde_json::to_string(value).expect("serializing a string cannot fail")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetRef, ObjectId, Rational, TimingPoint, sample_chart};
    use core::num::NonZeroU16;

    fn positive(value: i128) -> crate::PositiveRational {
        crate::PositiveRational::new(Rational::from_i128(value)).unwrap()
    }

    fn codes_of(chart: &Chart) -> Vec<String> {
        validate(chart)
            .diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.code.into_string())
            .collect()
    }

    #[test]
    fn unsorted_arrays_are_not_an_error_and_diagnostics_are_sorted() {
        let mut chart = sample_chart();
        chart.objects.reverse();
        chart.timing.reverse();
        chart.scroll.as_mut().unwrap().points.reverse();
        assert!(!validate(&chart).has_errors());
        let copy = chart.clone();
        let first = validate(&chart).diagnostics;
        let second = validate(&copy).diagnostics;
        assert_eq!(first, second);
    }

    #[test]
    fn collisions_overlap_and_release_adjacency() {
        let mut chart = Chart {
            objects: vec![
                ChartObject::tap(ObjectId(2), Lane(0), Time(10)),
                ChartObject::tap(ObjectId(1), Lane(0), Time(10)),
            ],
            ..Chart::default()
        };
        assert!(codes_of(&chart).contains(&"E_BMIR_OBJECT_OVERLAP".to_owned()));

        chart.objects = vec![
            ChartObject::hold(ObjectId(1), Lane(0), Time(0), Time(10)),
            ChartObject::tap(ObjectId(2), Lane(0), Time(10)),
        ];
        assert!(!validate(&chart).has_errors());
        chart.objects[1] = ChartObject::tap(ObjectId(2), Lane(0), Time(9));
        assert!(codes_of(&chart).contains(&"E_BMIR_OBJECT_OVERLAP".to_owned()));
    }

    #[test]
    fn mine_overlap_is_warning_not_error() {
        let chart = Chart {
            objects: vec![
                ChartObject::tap(ObjectId(1), Lane(0), Time(0)),
                ChartObject::mine(ObjectId(2), Lane(0), Time(0)),
            ],
            ..Chart::default()
        };
        let report = validate(&chart);
        assert!(!report.has_errors());
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::W_BMIR_MINE_PLAYABLE)
        );
    }

    #[test]
    fn timing_covers_heads_tails_and_scroll_points() {
        let mut chart = Chart::default();
        chart.timing[0].at = Time(1);
        chart.objects = vec![ChartObject::hold(ObjectId(1), Lane(0), Time(-2), Time(-1))];
        let report = validate(&chart);
        assert!(report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == codes::E_BMIR_FIRST_TIMING && diagnostic.related.len() == 2
        }));
    }

    #[test]
    fn all_metadata_controls_tags_paths_and_hashes_are_checked() {
        let mut chart = Chart::default();
        chart.metadata.title = "bad\0".to_owned();
        chart.metadata.artist_unicode = Some("bad\r\n".to_owned());
        chart.metadata.source = "bad\u{7f}".to_owned();
        chart.metadata.tags.insert("two words".to_owned());
        chart.metadata.tags.insert(String::new());
        chart.media.audio = Some(AssetRef::new("../audio.ogg").with_sha256("ABC"));
        chart.media.background = Some(AssetRef::new("C:/secret"));
        let codes = codes_of(&chart);
        for expected in [
            "E_BMIR_METADATA_CONTROL",
            "E_BMIR_TAG",
            "E_BMIR_ASSET_PATH",
            "E_BMIR_ASSET_SHA256",
        ] {
            assert!(
                codes.contains(&expected.to_owned()),
                "{expected}: {codes:?}"
            );
        }
    }

    #[test]
    fn duplicate_timing_and_scroll_times_are_rejected_even_if_identical() {
        let mut chart = Chart::default();
        chart.timing.push(chart.timing[0].clone());
        chart.scroll = Some(crate::ScrollMap {
            reference_beat_length: positive(500_000),
            initial_multiplier: positive(1),
            points: vec![
                crate::ScrollPoint {
                    at: Time(0),
                    multiplier: positive(1),
                },
                crate::ScrollPoint {
                    at: Time(0),
                    multiplier: positive(1),
                },
            ],
        });
        let codes = codes_of(&chart);
        assert!(codes.contains(&"E_BMIR_TIMING_DUPLICATE".to_owned()));
        assert!(codes.contains(&"E_BMIR_SCROLL_DUPLICATE".to_owned()));
    }

    #[test]
    fn timing_duplicate_does_not_depend_on_input_order() {
        let point = TimingPoint {
            at: Time(0),
            beat_length: positive(500_000),
            meter: NonZeroU16::new(4).unwrap(),
        };
        let mut chart = Chart {
            timing: vec![point.clone(), point],
            ..Chart::default()
        };
        let forward = validate(&chart).diagnostics;
        chart.timing.reverse();
        assert_eq!(forward, validate(&chart).diagnostics);
    }
}
