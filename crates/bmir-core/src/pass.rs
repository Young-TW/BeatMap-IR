//! Auditable, non-mutating BMIR semantic transform passes.

use crate::validation::{extension_location, object_path_location};
use crate::{
    Chart, ChartObject, Diagnostic, DiagnosticSource, KeyCount, Lane, Location, ObjectKind, PassId,
    Severity, Time, codes, sort_diagnostics,
};
use core::fmt;

/// Extension handling shared by every built-in semantic pass.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PassExtensionPolicy {
    /// Reject any chart/object extension, including one on an object which the
    /// pass would subsequently remove.
    #[default]
    RejectNonEmpty,
    /// Explicitly drop every chart/object extension and emit an audit warning
    /// for every map entry.
    DropAll,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PassOptions {
    pub extensions: PassExtensionPolicy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PassOutput {
    pub chart: Chart,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PassFailure {
    pub diagnostics: Vec<Diagnostic>,
}

impl PassFailure {
    fn new(mut diagnostics: Vec<Diagnostic>) -> Self {
        sort_diagnostics(&mut diagnostics);
        Self { diagnostics }
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
    }
}

impl fmt::Display for PassFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(first) = self
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.severity == Severity::Error)
        {
            write!(
                formatter,
                "BMIR pass failed: {}: {}",
                first.code, first.message
            )
        } else {
            formatter.write_str("BMIR pass failed")
        }
    }
}

impl std::error::Error for PassFailure {}

/// A stable, non-mutating semantic chart transformation.
pub trait ChartPass {
    fn id(&self) -> PassId;

    /// Applies the pass without modifying `chart`.
    ///
    /// # Errors
    ///
    /// Returns [`PassFailure`] if validation, extension policy, or a
    /// pass-specific invariant fails. No partial chart is returned.
    fn apply(&self, chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure>;
}

/// Mirrors every lane using `K - 1 - lane` while preserving all other core values.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mirror;

impl ChartPass for Mirror {
    fn id(&self) -> PassId {
        PassId::from("mirror")
    }

    fn apply(&self, chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure> {
        mirror(chart, options)
    }
}

/// A complete explicit old-lane to new-lane map and fixed output key count.
#[derive(Clone, Debug)]
pub struct RemapLanes {
    pub output_key_count: KeyCount,
    /// Entry `i` is the destination of source lane `i`. There must be exactly
    /// one entry for every source lane, including currently unused lanes.
    pub lanes: Vec<Lane>,
}

impl RemapLanes {
    pub fn new(output_key_count: KeyCount, lanes: Vec<Lane>) -> Self {
        Self {
            output_key_count,
            lanes,
        }
    }
}

impl ChartPass for RemapLanes {
    fn id(&self) -> PassId {
        PassId::from("remap-lanes")
    }

    fn apply(&self, chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure> {
        remap_lanes(chart, self.output_key_count, &self.lanes, options)
    }
}

/// Drops exactly the objects selected by a caller-provided predicate.
#[derive(Clone, Copy, Debug)]
pub struct DropObjects<P> {
    pub predicate: P,
}

impl<P> DropObjects<P> {
    pub const fn new(predicate: P) -> Self {
        Self { predicate }
    }
}

impl<P> ChartPass for DropObjects<P>
where
    P: Fn(&ChartObject) -> bool,
{
    fn id(&self) -> PassId {
        PassId::from("drop-objects")
    }

    fn apply(&self, chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure> {
        drop_with(chart, *options, &self.id(), |object| {
            (self.predicate)(object)
        })
    }
}

/// Drops all Mine objects through the explicit chart-pass audit path.
#[derive(Clone, Copy, Debug, Default)]
pub struct DropMines;

impl ChartPass for DropMines {
    fn id(&self) -> PassId {
        PassId::from("drop-mines")
    }

    fn apply(&self, chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure> {
        drop_mines(chart, options)
    }
}

/// Shifts every audio-timeline timestamp by a signed microsecond delta.
#[derive(Clone, Copy, Debug)]
pub struct ShiftTime {
    pub delta: i64,
}

impl ChartPass for ShiftTime {
    fn id(&self) -> PassId {
        PassId::from("shift-time")
    }

    fn apply(&self, chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure> {
        shift_time(chart, self.delta, options)
    }
}

/// Mirrors all object lanes while preserving times and object identities.
///
/// # Errors
///
/// Returns [`PassFailure`] for invalid input or nonempty extensions under the
/// default extension policy.
pub fn mirror(chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure> {
    let id = PassId::from("mirror");
    let prepared = prepare(chart, *options, &id)?;
    let mut output = prepared.chart;
    for object in &mut output.objects {
        object.lane = Lane(chart.key_count.get() - 1 - object.lane.get());
    }
    let layout = &mut output.features.layout;
    layout.stages.reverse();
    layout.scratch_lane = layout
        .scratch_lane
        .map(|lane| Lane(chart.key_count.get() - 1 - lane.get()));
    finish(output, prepared.extension_diagnostics, &id)
}

/// Applies a complete source-lane map and changes the output key count.
///
/// # Errors
///
/// Returns [`PassFailure`] for invalid input, rejected extensions, an
/// incomplete map, out-of-range destinations, or any playable collision caused
/// by a many-to-one map.
///
/// # Panics
///
/// Internal indexing and integer conversions are guarded by input validation
/// and the complete-map length check; malformed public charts fail before
/// those operations.
pub fn remap_lanes(
    chart: &Chart,
    output_key_count: KeyCount,
    lanes: &[Lane],
    options: &PassOptions,
) -> Result<PassOutput, PassFailure> {
    let id = PassId::from("remap-lanes");
    let prepared = prepare(chart, *options, &id)?;
    if lanes.len() as u64 != u64::from(chart.key_count.get()) {
        return Err(PassFailure::new(vec![
            Diagnostic::error(
                DiagnosticSource::Pass(id),
                codes::E_BMIR_LANE_MAP,
                format!(
                    "lane map must cover all {} source lanes, but contains {} entries",
                    chart.key_count,
                    lanes.len()
                ),
            )
            .with_location(Location::new().with_json_path("$.key_count")),
        ]));
    }
    let mut map_diagnostics = Vec::new();
    for (source, destination) in lanes.iter().copied().enumerate() {
        if destination.get() >= output_key_count.get() {
            map_diagnostics.push(
                Diagnostic::error(
                    DiagnosticSource::Pass(id.clone()),
                    codes::E_BMIR_LANE_RANGE,
                    format!(
                        "lane map entry {source} points to lane {destination}, outside output key count {output_key_count}"
                    ),
                )
                .with_location(Location::new().with_lane(Lane(
                    u32::try_from(source).expect("map length equals a u32 key count"),
                ))),
            );
        }
    }
    if !map_diagnostics.is_empty() {
        return Err(PassFailure::new(map_diagnostics));
    }

    let mut output = prepared.chart;
    output.key_count = output_key_count;
    for object in &mut output.objects {
        // Length and range checks above make this indexing valid for every
        // object in an already validated input chart.
        object.lane = lanes[usize::try_from(object.lane.get())
            .expect("u32 always fits usize on supported targets")];
    }
    let layout = &mut output.features.layout;
    if output_key_count != chart.key_count {
        layout.stages.clear();
    }
    if let Some(lane) = &mut layout.scratch_lane {
        *lane = lanes[lane.get() as usize];
    }
    // Post-transform core validation detects every many-to-one playable
    // collision and includes all related ObjectIds.
    finish(output, prepared.extension_diagnostics, &id)
}

/// Drops exactly the objects selected by `predicate`.
///
/// With [`PassExtensionPolicy::DropAll`], extension maps are removed before the
/// predicate runs, consistent with the shared pass pipeline.
///
/// # Errors
///
/// Returns [`PassFailure`] for invalid input or rejected extensions.
pub fn drop_objects<F>(
    chart: &Chart,
    predicate: F,
    options: &PassOptions,
) -> Result<PassOutput, PassFailure>
where
    F: FnMut(&ChartObject) -> bool,
{
    drop_with(chart, *options, &PassId::from("drop-objects"), predicate)
}

/// Drops every Mine object and records one warning per dropped `ObjectId`.
///
/// # Errors
///
/// Returns [`PassFailure`] for invalid input or rejected extensions.
pub fn drop_mines(chart: &Chart, options: &PassOptions) -> Result<PassOutput, PassFailure> {
    drop_with(chart, *options, &PassId::from("drop-mines"), |object| {
        object.kind.is_mine()
    })
}

fn drop_with<F>(
    chart: &Chart,
    options: PassOptions,
    id: &PassId,
    mut predicate: F,
) -> Result<PassOutput, PassFailure>
where
    F: FnMut(&ChartObject) -> bool,
{
    let prepared = prepare(chart, options, id)?;
    let original_objects = chart.canonical_objects();
    let mut dropped = Vec::new();
    let mut output = prepared.chart;
    output.objects.retain(|object| {
        let remove = predicate(object);
        if remove {
            dropped.push(object.id);
        }
        !remove
    });
    let retained = output.objects.iter().map(|object| object.id).collect();
    output.features.retain_objects(&retained);
    dropped.sort_unstable();
    dropped.dedup();
    let mut diagnostics = prepared.extension_diagnostics;
    for object_id in dropped {
        // Valid input IDs are unique, so this source lookup is total.
        let (index, object) = original_objects
            .iter()
            .copied()
            .enumerate()
            .find(|(_, object)| object.id == object_id)
            .expect("dropped object came from the original chart");
        diagnostics.push(
            Diagnostic::warning(
                DiagnosticSource::Pass(id.clone()),
                codes::W_PASS_DROP_OBJECTS,
                format!("dropped chart object {object_id}"),
            )
            .with_location(object_path_location(index, object)),
        );
    }
    finish(output, diagnostics, id)
}

/// Shifts preview, timing, scroll, object head, and hold-tail timestamps.
///
/// # Errors
///
/// Returns [`PassFailure`] for invalid input, rejected extensions, or any
/// signed-`i64` overflow. All timestamps are checked before constructing the
/// output, so failure cannot return a partially shifted chart.
///
/// # Panics
///
/// The checked assignments cannot fail after the complete preflight above;
/// input validation and overflow failures are returned instead.
pub fn shift_time(
    chart: &Chart,
    delta: i64,
    options: &PassOptions,
) -> Result<PassOutput, PassFailure> {
    let id = PassId::from("shift-time");
    let prepared = prepare(chart, *options, &id)?;
    let mut errors = Vec::new();
    let mut check = |time: Time, location: Location| {
        if time.get().checked_add(delta).is_none() {
            errors.push(
                Diagnostic::error(
                    DiagnosticSource::Pass(id.clone()),
                    codes::E_BMIR_NUMERIC_RANGE,
                    format!(
                        "shifting {time} by {delta} microseconds exceeds the signed i64 Time range"
                    ),
                )
                .with_location(location),
            );
        }
    };
    if let Some(preview) = chart.media.preview_time {
        check(
            preview,
            Location::new()
                .with_time(preview)
                .with_json_path("$.media.preview_time_us"),
        );
    }
    for (index, point) in chart.canonical_timing().into_iter().enumerate() {
        check(
            point.at,
            Location::new()
                .with_time(point.at)
                .with_json_path(format!("$.timing[{index}].at_us")),
        );
    }
    for (index, object) in chart.canonical_objects().into_iter().enumerate() {
        check(object.start_time(), object_path_location(index, object));
        if object.end_time() != object.start_time() {
            let mut location = object_path_location(index, object).with_time(object.end_time());
            location.json_path = Some(format!("$.objects[{index}].kind.end_us"));
            check(object.end_time(), location);
        }
    }
    if let Some(scroll) = &chart.scroll {
        for (index, point) in Chart::canonical_scroll_points(scroll)
            .into_iter()
            .enumerate()
        {
            check(
                point.at,
                Location::new()
                    .with_time(point.at)
                    .with_json_path(format!("$.scroll.points[{index}].at_us")),
            );
        }
    }
    if !errors.is_empty() {
        return Err(PassFailure::new(errors));
    }

    let mut output = prepared.chart;
    if let Err(time) = output.features.shift(delta) {
        return Err(PassFailure::new(vec![
            Diagnostic::error(
                DiagnosticSource::Pass(id),
                codes::E_BMIR_NUMERIC_RANGE,
                format!("shifting feature time {time} by {delta} microseconds exceeds the signed i64 Time range"),
            )
            .with_location(Location::new().with_time(time).with_json_path("$.features")),
        ]));
    }
    if let Some(preview) = &mut output.media.preview_time {
        *preview = preview.checked_add(delta).expect("range checked above");
    }
    for point in &mut output.timing {
        point.at = point.at.checked_add(delta).expect("range checked above");
    }
    if let Some(scroll) = &mut output.scroll {
        for point in &mut scroll.points {
            point.at = point.at.checked_add(delta).expect("range checked above");
        }
    }
    for object in &mut output.objects {
        match &mut object.kind {
            ObjectKind::Tap { at } | ObjectKind::Mine { at } => {
                *at = at.checked_add(delta).expect("range checked above");
            }
            ObjectKind::Hold { start, end } | ObjectKind::MineHold { start, end } => {
                *start = start.checked_add(delta).expect("range checked above");
                *end = end.checked_add(delta).expect("range checked above");
            }
        }
    }
    finish(output, prepared.extension_diagnostics, &id)
}

struct Prepared {
    chart: Chart,
    extension_diagnostics: Vec<Diagnostic>,
}

fn prepare(chart: &Chart, options: PassOptions, id: &PassId) -> Result<Prepared, PassFailure> {
    // Scan before dropping objects or altering anything, as required by the
    // common v1 extension policy.
    let entries = extension_entries(chart);
    match options.extensions {
        PassExtensionPolicy::RejectNonEmpty if !entries.is_empty() => {
            let mut locations: Vec<_> =
                entries.iter().map(|entry| entry.location.clone()).collect();
            let primary = locations.remove(0);
            let names = entries
                .iter()
                .map(|entry| entry.description.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(PassFailure::new(vec![
                Diagnostic::error(
                    DiagnosticSource::Pass(id.clone()),
                    codes::E_BMIR_TRANSFORM_EXTENSIONS,
                    format!(
                        "semantic passes reject non-empty extensions by default: {names}; explicitly select DropAll to remove them"
                    ),
                )
                .with_location(primary)
                .with_related(locations),
            ]));
        }
        _ => {}
    }

    // Transforming malformed input must not act as an implicit repair pass.
    let input_report = chart.validate();
    if input_report.has_errors() {
        return Err(PassFailure::new(
            input_report
                .diagnostics
                .into_iter()
                .map(|diagnostic| diagnostic.with_source(DiagnosticSource::Pass(id.clone())))
                .collect(),
        ));
    }

    let mut output = chart.clone();
    let extension_diagnostics = match options.extensions {
        PassExtensionPolicy::DropAll => {
            output.extensions.clear();
            for object in &mut output.objects {
                object.extensions.clear();
            }
            entries
                .into_iter()
                .map(|entry| {
                    Diagnostic::warning(
                        DiagnosticSource::Pass(id.clone()),
                        codes::W_PASS_DROP_EXTENSIONS,
                        format!("dropped {}", entry.description),
                    )
                    .with_location(entry.location)
                })
                .collect()
        }
        PassExtensionPolicy::RejectNonEmpty => Vec::new(),
    };
    Ok(Prepared {
        chart: output,
        extension_diagnostics,
    })
}

fn finish(
    chart: Chart,
    mut diagnostics: Vec<Diagnostic>,
    id: &PassId,
) -> Result<PassOutput, PassFailure> {
    let report = chart.validate();
    if report.has_errors() {
        return Err(PassFailure::new(
            report
                .diagnostics
                .into_iter()
                .map(|diagnostic| diagnostic.with_source(DiagnosticSource::Pass(id.clone())))
                .collect(),
        ));
    }
    diagnostics.extend(report.diagnostics);
    sort_diagnostics(&mut diagnostics);
    Ok(PassOutput { chart, diagnostics })
}

struct ExtensionEntry {
    location: Location,
    description: String,
}

fn extension_entries(chart: &Chart) -> Vec<ExtensionEntry> {
    fn entries_for<'a>(
        map: &'a crate::ExtensionMap,
        base: &str,
        object: Option<(usize, &'a ChartObject)>,
        output: &mut Vec<ExtensionEntry>,
    ) {
        for key in map.keys() {
            let description = match object {
                Some((_, object)) => format!("object {} extension {:?}", object.id, key.as_str()),
                None => format!("chart extension {:?}", key.as_str()),
            };
            output.push(ExtensionEntry {
                location: extension_location(key, base, object),
                description,
            });
        }
    }

    let mut output = Vec::new();
    entries_for(&chart.extensions, "$.extensions", None, &mut output);
    for (index, object) in chart.canonical_objects().into_iter().enumerate() {
        entries_for(
            &object.extensions,
            &format!("$.objects[{index}].extensions"),
            Some((index, object)),
            &mut output,
        );
    }
    // Diagnostics are sorted later. Sorting descriptors here also makes the
    // single RejectNonEmpty message independent of object input order.
    output.sort_by(|left, right| {
        left.location
            .cmp(&right.location)
            .then_with(|| left.description.cmp(&right.description))
    });
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ChartObject, ExtensionKey, ExtensionValue, Lane, ObjectId, PassOptions, sample_chart,
    };

    #[test]
    fn mirror_is_involutive_without_mutating_input() {
        let chart = sample_chart();
        let original = chart.clone();
        let first = mirror(&chart, &PassOptions::default()).unwrap();
        let second = mirror(&first.chart, &PassOptions::default()).unwrap();
        assert_eq!(chart, original);
        assert_eq!(second.chart, chart);
    }

    #[test]
    fn incomplete_and_out_of_range_maps_are_rejected() {
        let chart = sample_chart();
        assert_eq!(
            remap_lanes(
                &chart,
                KeyCount::new(4).unwrap(),
                &[Lane(0), Lane(1)],
                &PassOptions::default(),
            )
            .unwrap_err()
            .diagnostics[0]
                .code,
            codes::E_BMIR_LANE_MAP
        );
        let result = remap_lanes(
            &chart,
            KeyCount::new(1).unwrap(),
            &[Lane(0), Lane(1), Lane(2), Lane(3)],
            &PassOptions::default(),
        );
        assert!(result.is_err());
    }

    #[test]
    fn many_to_one_collision_fails_and_reports_both_ids() {
        let chart = Chart {
            objects: vec![
                ChartObject::tap(ObjectId(9), Lane(0), Time(0)),
                ChartObject::tap(ObjectId(3), Lane(1), Time(0)),
            ],
            ..Chart::default()
        };
        let failure = remap_lanes(
            &chart,
            KeyCount::new(1).unwrap(),
            &[Lane(0), Lane(0), Lane(0), Lane(0)],
            &PassOptions::default(),
        )
        .unwrap_err();
        let collision = failure
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.code == codes::E_BMIR_OBJECT_OVERLAP)
            .unwrap();
        assert_eq!(
            collision.source,
            DiagnosticSource::Pass(PassId::from("remap-lanes"))
        );
        assert_eq!(
            collision.location.as_ref().unwrap().object_id,
            Some(ObjectId(3))
        );
        assert!(
            collision
                .related
                .iter()
                .any(|location| location.object_id == Some(ObjectId(9)))
        );
        assert_eq!(chart.objects.len(), 2);
    }

    #[test]
    fn drop_mines_has_a_per_object_audit_warning() {
        let chart = sample_chart();
        let output = drop_mines(&chart, &PassOptions::default()).unwrap();
        assert_eq!(output.chart.objects.len(), 2);
        assert!(output.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == codes::W_PASS_DROP_OBJECTS
                && diagnostic.source == DiagnosticSource::Pass(PassId::from("drop-mines"))
                && diagnostic.location.as_ref().unwrap().object_id == Some(ObjectId(3))
        }));
        assert_eq!(chart.objects.len(), 3);
    }

    #[test]
    fn default_extension_policy_scans_even_deleted_objects() {
        let mut chart = sample_chart();
        chart.objects[2].extensions.insert(
            ExtensionKey::new("test:mine").unwrap(),
            ExtensionValue::Bool(true),
        );
        let original = chart.clone();
        let failure = drop_mines(&chart, &PassOptions::default()).unwrap_err();
        assert_eq!(
            failure.diagnostics[0].code,
            codes::E_BMIR_TRANSFORM_EXTENSIONS
        );
        assert!(failure.diagnostics[0].message.contains("test:mine"));
        assert_eq!(chart, original);
    }

    #[test]
    fn drop_all_reports_chart_and_object_entries_and_validates_output() {
        let mut chart = sample_chart();
        chart.extensions.insert(
            ExtensionKey::new("test:chart").unwrap(),
            ExtensionValue::Null,
        );
        for object in &mut chart.objects {
            object.extensions.insert(
                ExtensionKey::new("test:object").unwrap(),
                ExtensionValue::String("x".to_owned()),
            );
        }
        let options = PassOptions {
            extensions: PassExtensionPolicy::DropAll,
        };
        let output = mirror(&chart, &options).unwrap();
        assert!(output.chart.extensions.is_empty());
        assert!(
            output
                .chart
                .objects
                .iter()
                .all(|object| object.extensions.is_empty())
        );
        let warnings: Vec<_> = output
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == codes::W_PASS_DROP_EXTENSIONS)
            .collect();
        assert_eq!(warnings.len(), 4);
        assert_eq!(chart.objects[0].extensions.len(), 1);
    }

    #[test]
    fn shift_updates_preview_timing_scroll_heads_and_tails() {
        let chart = sample_chart();
        let output = shift_time(&chart, -10, &PassOptions::default()).unwrap();
        assert_eq!(output.chart.media.preview_time, Some(Time(29_999_990)));
        assert_eq!(output.chart.timing[0].at, Time(-10));
        assert_eq!(output.chart.objects[1].start_time(), Time(-10));
        assert_eq!(output.chart.objects[1].end_time(), Time(999_990));
        assert_eq!(
            output.chart.scroll.as_ref().unwrap().points[0].at,
            Time(59_999_990)
        );
        assert!(!output.chart.validate().has_errors());
        assert_eq!(chart.timing[0].at, Time(0));
    }

    #[test]
    fn shift_overflow_returns_no_partial_chart_and_collects_all_locations() {
        let mut chart = Chart::default();
        chart.media.preview_time = Some(Time(i64::MAX));
        chart.objects = vec![
            ChartObject::tap(ObjectId(1), Lane(0), Time(0)),
            ChartObject::hold(ObjectId(2), Lane(1), Time(0), Time(i64::MAX)),
        ];
        let original = chart.clone();
        let failure = shift_time(&chart, 1, &PassOptions::default()).unwrap_err();
        assert!(failure.diagnostics.len() >= 2);
        assert!(failure.diagnostics.iter().all(|diagnostic| {
            diagnostic.code == codes::E_BMIR_NUMERIC_RANGE
                && diagnostic.source == DiagnosticSource::Pass(PassId::from("shift-time"))
        }));
        assert_eq!(chart, original);
    }

    #[test]
    fn generic_drop_predicate_can_drop_multiple_ids() {
        let chart = sample_chart();
        let output = drop_objects(
            &chart,
            |object| object.lane.get() <= 1,
            &PassOptions::default(),
        )
        .unwrap();
        assert_eq!(output.chart.objects.len(), 1);
        assert_eq!(
            output
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code == codes::W_PASS_DROP_OBJECTS)
                .count(),
            2
        );
    }
}
