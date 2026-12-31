use std::collections::BTreeMap;

use bmir_core::features::Features;
use bmir_core::{
    Chart, ChartObject, KeyCount, ObjectId, ObjectKind, PositiveRational, Rational, ScrollMap,
    ScrollPoint, Time, TimingPoint,
};

use crate::{
    ControlOrderIssueKind, ControlTimePrecision, Diagnostic, EmitFailure, EmitOptions,
    IntervalIssueKind, Location, LossCategory, LossPolicy, LoweredControlSample, LoweredNumber,
    LoweredScrollEvent, LoweredTime, LoweringReport, ObjectKindCapability, OutputPlan,
    PlayableInterval, QuantizeError, Severity, SourceRef, TargetBackend, TargetDescriptor,
    bpm_from_beat_length, count_object_time, lower_integer_time, lower_scroll_event_for_target,
    metadata_location, rational_div_i128, target_diagnostic, target_error, target_error_at,
    target_warning, validate_control_order, validate_playable_intervals,
};

/// One original event and its native target time. Float-containing target-local
/// models intentionally do not implement core-style `Eq` semantics.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredEvent {
    /// Stable identity in the original chart.
    pub source: SourceRef,
    /// Original core timestamp retained for auditing and collision checks.
    pub original_time: Time,
    /// Checked native timestamp in the target's own precision.
    pub lowered_time: LoweredTime,
}

/// Target-local object semantics with explicit events and no Hold-to-Tap fallback.
#[derive(Clone, Debug, PartialEq)]
pub enum LoweredObjectKind {
    /// Native tap with one lowered head event.
    Tap {
        /// Lowered tap head and its source identity.
        event: LoweredEvent,
    },
    /// Native hold retaining independent head and tail events.
    Hold {
        /// Lowered hold head.
        start: LoweredEvent,
        /// Lowered hold tail; it is never silently discarded.
        end: LoweredEvent,
    },
    /// Native mine retained when supported by the target.
    Mine {
        /// Lowered mine event and its source identity.
        event: LoweredEvent,
    },
    /// Native mine which stays active for a while.
    MineHold {
        /// Lowered start of the active period.
        start: LoweredEvent,
        /// Lowered end of the active period.
        end: LoweredEvent,
    },
}

impl LoweredObjectKind {
    /// Return the lowered head event for every object kind.
    pub fn start(&self) -> &LoweredEvent {
        match self {
            Self::Tap { event } | Self::Mine { event } => event,
            Self::Hold { start, .. } | Self::MineHold { start, .. } => start,
        }
    }

    /// Return a hold's tail event, or `None` for taps and mines.
    pub fn end(&self) -> Option<&LoweredEvent> {
        match self {
            Self::Hold { end, .. } | Self::MineHold { end, .. } => Some(end),
            Self::Tap { .. } | Self::Mine { .. } => None,
        }
    }
}

/// One retained object, including both its original model and lowered target events.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredObject {
    /// Stable source object identity.
    pub id: ObjectId,
    /// Original playable lane.
    pub lane: bmir_core::Lane,
    /// Source identity associated with this object.
    pub source: SourceRef,
    /// Target-local tap, hold, or mine semantics.
    pub kind: LoweredObjectKind,
    /// Complete original core object retained for loss and quantization auditing.
    pub original: ChartObject,
}

/// Selects the actual target-native field used for tempo.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetTempoKind {
    /// osu/OverKey positive beat length in milliseconds.
    BeatLengthMilliseconds,
    /// Quaver beats per minute.
    BeatsPerMinute,
}

/// Exact and native floating-point representations of one target numeric field.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredNumericValue {
    /// Canonical exact value in the units selected by the containing field.
    pub exact: Rational,
    /// Checked native value in the target's storage precision.
    pub lowered: LoweredNumber,
}

/// Backend-specific tempo field together with its exact and native values.
#[derive(Clone, Debug, PartialEq)]
pub struct TargetTempoValue {
    /// Beat-length milliseconds or beats per minute.
    pub kind: TargetTempoKind,
    /// Exact and lowered values in the units selected by `kind`.
    pub value: LoweredNumericValue,
}

/// One timing point with its native timestamp and target-specific tempo field.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredTimingPoint {
    /// Lowered timing event and original-time source identity.
    pub event: LoweredEvent,
    /// Original core timing point, including meter.
    pub original: TimingPoint,
    /// Actual target tempo field, not a precision-neutral shared float.
    pub tempo: TargetTempoValue,
}

/// One original scroll point and its separately lowered time.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredScrollPoint {
    /// Lowered scroll event and original-time source identity.
    pub event: LoweredEvent,
    /// Original core scroll point with its exact multiplier.
    pub original: ScrollPoint,
}

/// Target-local scroll data, including the exact effective timing-union event stream.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredScrollMap {
    /// Original reference beat length in microseconds.
    pub reference_beat_length_us: PositiveRational,
    /// Original initial scroll multiplier.
    pub initial_multiplier: PositiveRational,
    /// Canonically ordered original scroll points and lowered timestamps.
    pub points: Vec<LoweredScrollPoint>,
    /// The complete timing ∪ scroll union, always in original-time order.
    pub effective: Vec<LoweredScrollEvent>,
}

/// Validated target-local view. It is not a second canonical BMIR document.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredTargetChart {
    /// Original key count after descriptor validation.
    pub key_count: KeyCount,
    /// Retained objects in deterministic source order.
    pub objects: Vec<LoweredObject>,
    /// Retained timing points in original-time order.
    pub timing: Vec<LoweredTimingPoint>,
    /// Native scroll data, or `None` for a null or explicitly dropped scroll map.
    pub scroll: Option<LoweredScrollMap>,
    /// Lowered preview event when preview was present in source media.
    pub preview_time: Option<LoweredEvent>,
    /// Optional features retained by the target, still in core units. `scroll`
    /// is present only when it cannot be expressed as [`Self::scroll`].
    pub features: Features,
}

impl LoweredTargetChart {
    /// Project retained taps and holds to generic post-quantization intervals.
    ///
    /// # Panics
    ///
    /// Panics only if a caller manually constructs an invalid view whose playable events
    /// use control-float precision instead of the validated integer-object precision.
    pub fn playable_intervals(&self) -> Vec<PlayableInterval> {
        self.objects
            .iter()
            .filter_map(|object| match &object.kind {
                LoweredObjectKind::Tap { event } => Some(PlayableInterval::tap(
                    object.id,
                    object.lane,
                    event
                        .lowered_time
                        .integer()
                        .expect("playable time is integer"),
                    event.original_time,
                )),
                LoweredObjectKind::Hold { start, end } => Some(PlayableInterval::hold(
                    object.id,
                    object.lane,
                    start
                        .lowered_time
                        .integer()
                        .expect("playable time is integer"),
                    end.lowered_time
                        .integer()
                        .expect("playable time is integer"),
                    start.original_time,
                    end.original_time,
                )),
                LoweredObjectKind::Mine { .. } | LoweredObjectKind::MineHold { .. } => None,
            })
            .collect()
    }
}

/// Successful validated lowering before backend serialization and output packaging.
#[derive(Clone, Debug, PartialEq)]
pub struct Lowering {
    /// Target-local chart model containing original and lowered values.
    pub chart: LoweredTargetChart,
    /// Canonical warning/information diagnostics; success never contains an error.
    pub diagnostics: Vec<Diagnostic>,
    /// Applied semantic losses and checked quantization counters.
    pub report: LoweringReport,
}

impl Lowering {
    /// Package only after all lowering errors have been handled by the caller.
    pub fn into_emission(self, plan: OutputPlan) -> crate::Emission {
        plan.emission(self.diagnostics, self.report)
    }

    /// Combine successful lowering with a validated plan, propagating packaging failure.
    ///
    /// # Errors
    ///
    /// Returns the supplied [`EmitFailure`] without producing an emission.
    pub fn finish(
        self,
        plan: Result<OutputPlan, EmitFailure>,
    ) -> Result<crate::Emission, EmitFailure> {
        plan.map(|plan| self.into_emission(plan))
    }
}

/// Loss-aware lowering entry point that also verifies options/target agreement.
///
/// # Errors
///
/// Returns [`EmitFailure`] with canonical diagnostics and no partial target chart.
pub fn quantize_for(
    descriptor: &TargetDescriptor,
    chart: &Chart,
    options: &EmitOptions,
) -> Result<Lowering, EmitFailure> {
    let mut lowering = LoweringContext::new(descriptor, chart, &options.loss_policy);
    lowering
        .diagnostics
        .extend(options.check_target(descriptor));
    lowering.run()
}

/// Lowering entry point for callers that already resolved target options.
///
/// # Errors
///
/// Returns [`EmitFailure`] with canonical diagnostics and no partial target chart.
pub fn lower_chart(
    descriptor: &TargetDescriptor,
    chart: &Chart,
    loss_policy: &LossPolicy,
) -> Result<Lowering, EmitFailure> {
    LoweringContext::new(descriptor, chart, loss_policy).run()
}

/// Reusable state for one deterministic, loss-aware chart lowering pass.
#[derive(Debug)]
pub struct LoweringContext<'a> {
    descriptor: &'a TargetDescriptor,
    chart: &'a Chart,
    loss_policy: &'a LossPolicy,
    diagnostics: Vec<Diagnostic>,
    report: LoweringReport,
    canonical_objects: Vec<ChartObject>,
    canonical_timing: Vec<TimingPoint>,
    canonical_scroll: Vec<ScrollPoint>,
    scroll: Option<ScrollMap>,
    scroll_path: &'static str,
    object_indices: BTreeMap<u64, usize>,
    timing_indices: BTreeMap<i64, usize>,
    scroll_indices: BTreeMap<i64, usize>,
}

impl<'a> LoweringContext<'a> {
    /// Borrow a descriptor, core chart and loss policy, canonicalizing source arrays.
    pub fn new(
        descriptor: &'a TargetDescriptor,
        chart: &'a Chart,
        loss_policy: &'a LossPolicy,
    ) -> Self {
        let mut canonical_objects = chart.objects.clone();
        canonical_objects.sort_by(|left, right| {
            original_object_sort_key(left).cmp(&original_object_sort_key(right))
        });
        let object_indices = canonical_objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.get(), index))
            .collect();
        let mut canonical_timing = chart.timing.clone();
        canonical_timing.sort_by_key(|point| point.at);
        let timing_indices = canonical_timing
            .iter()
            .enumerate()
            .map(|(index, point)| (point.at.get(), index))
            .collect();
        let (scroll, scroll_path) = match &chart.features.scroll {
            Some(advanced) => (advanced.as_basic(), ".features.scroll.default"),
            None => (chart.scroll.clone(), ".scroll"),
        };
        let mut canonical_scroll = scroll
            .as_ref()
            .map_or_else(Vec::new, |scroll| scroll.points.clone());
        canonical_scroll.sort_by_key(|point| point.at);
        let scroll_indices = canonical_scroll
            .iter()
            .enumerate()
            .map(|(index, point)| (point.at.get(), index))
            .collect();
        Self {
            descriptor,
            chart,
            loss_policy,
            diagnostics: Vec::new(),
            report: LoweringReport::default(),
            canonical_objects,
            canonical_timing,
            canonical_scroll,
            scroll,
            scroll_path,
            object_indices,
            timing_indices,
            scroll_indices,
        }
    }

    /// Run all lowering and post-quantization checks, returning no partial chart on error.
    ///
    /// # Errors
    ///
    /// Returns [`EmitFailure`] containing every canonical target error diagnostic.
    pub fn run(mut self) -> Result<Lowering, EmitFailure> {
        if !self.descriptor.accepts_chart_keys(self.chart) {
            self.diagnostics.push(target_error(
                self.descriptor.id.clone(),
                "E_TARGET_KEY_COUNT",
                format!(
                    "target {} does not accept {} keys",
                    self.descriptor.id.as_str(),
                    self.chart.key_count.get()
                ),
            ));
        }

        let objects = self.lower_objects();
        let timing = self.lower_timing();
        let (mut features, losses) = crate::feature::retain_features(self.descriptor, self.chart);
        for loss in losses {
            self.record_loss(loss);
        }
        features.retain_objects(&objects.iter().map(|object| object.id).collect());
        features.scroll = self.resolve_advanced_scroll();
        if let Some(scroll) = &mut features.scroll {
            scroll
                .object_groups
                .retain(|id, _| objects.iter().any(|object| object.id == *id));
        }
        let scroll = self.lower_scroll();

        if objects.is_empty() && !self.descriptor.allow_empty {
            self.diagnostics.push(target_error(
                self.descriptor.id.clone(),
                "E_TARGET_EMPTY_CHART",
                "playable target profile requires at least one retained object",
            ));
        }
        self.validate_objects(&objects);
        self.validate_controls(&timing, scroll.as_ref());
        let preview_time = self.lower_preview();

        self.diagnostics.sort();
        crate::sort_diagnostics(&mut self.diagnostics);
        self.report.canonicalize();
        if let Some(summary) = self
            .report
            .quantization_diagnostic(self.descriptor.id.clone())
        {
            self.diagnostics.push(summary);
            crate::sort_diagnostics(&mut self.diagnostics);
        }
        let has_error = self
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error);
        if has_error {
            Err(EmitFailure::new(self.diagnostics))
        } else {
            Ok(Lowering {
                chart: LoweredTargetChart {
                    key_count: self.chart.key_count,
                    objects,
                    timing,
                    scroll,
                    preview_time,
                    features,
                },
                diagnostics: self.diagnostics,
                report: self.report,
            })
        }
    }

    // Keep loss attribution and each object's lowering together so no helper can drop its context.
    #[allow(clippy::too_many_lines)]
    fn lower_objects(&mut self) -> Vec<LoweredObject> {
        let drop_mines = !self.descriptor.supports_mines_natively()
            && self.loss_policy.permits(LossCategory::DropMines);
        if drop_mines {
            let mut ids = Vec::new();
            let mut locations = Vec::new();
            for (index, object) in self.canonical_objects.clone().iter().enumerate() {
                if object.kind.is_mine() {
                    ids.push(object.id);
                    locations.push(Self::object_location(
                        object,
                        index,
                        object.kind.start_time(),
                        ".kind.at_us",
                    ));
                }
            }
            if !ids.is_empty() {
                let loss = crate::LossRecord {
                    category: LossCategory::DropMines,
                    object_ids: ids,
                    locations: locations.clone(),
                };
                self.report.losses.push(loss.clone());
                let mut diagnostic = target_warning(
                    self.descriptor.id.clone(),
                    "W_DROP_MINES",
                    format!(
                        "dropped {} mine object(s) not supported by target",
                        loss.object_ids.len()
                    ),
                );
                diagnostic.related.clone_from(&loss.locations);
                self.diagnostics.push(diagnostic);
            }
        }

        let mut lowered = Vec::new();
        for (index, object) in self.canonical_objects.clone().iter().enumerate() {
            if object.kind.is_mine() && !self.descriptor.supports_mines_natively() {
                if drop_mines {
                    continue;
                }
                self.diagnostics.push(target_error_at(
                    self.descriptor.id.clone(),
                    "E_TARGET_OBJECT_KIND",
                    format!(
                        "mine object {} is not supported and DropMines was not allowed",
                        object.id.get()
                    ),
                    Self::object_location(object, index, object.kind.start_time(), ".kind.at_us"),
                    Vec::new(),
                ));
            }
            let capability = match object.kind {
                ObjectKind::Tap { .. } => ObjectKindCapability::Tap,
                ObjectKind::Hold { .. } => ObjectKindCapability::Hold,
                ObjectKind::Mine { .. } | ObjectKind::MineHold { .. } => ObjectKindCapability::Mine,
            };
            // An unsupported mine was already reported above.
            if !object.kind.is_mine() && !self.descriptor.object_kinds.contains(&capability) {
                self.diagnostics.push(target_error_at(
                    self.descriptor.id.clone(),
                    "E_TARGET_OBJECT_KIND",
                    format!("object kind {capability:?} is not supported"),
                    Self::object_location(object, index, object.kind.start_time(), ".kind"),
                    Vec::new(),
                ));
            }

            let kind = match &object.kind {
                ObjectKind::Tap { at: at_us } | ObjectKind::Mine { at: at_us } => {
                    let event = self.lower_object_event(
                        SourceRef::Object(object.id),
                        *at_us,
                        Self::object_location(object, index, *at_us, ".kind.at_us"),
                    );
                    event.map(|event| {
                        if matches!(object.kind, ObjectKind::Tap { .. }) {
                            LoweredObjectKind::Tap { event }
                        } else {
                            LoweredObjectKind::Mine { event }
                        }
                    })
                }
                ObjectKind::Hold {
                    start: start_us,
                    end: end_us,
                }
                | ObjectKind::MineHold {
                    start: start_us,
                    end: end_us,
                } => {
                    let start = self.lower_object_event(
                        SourceRef::Object(object.id),
                        *start_us,
                        Self::object_location(object, index, *start_us, ".kind.start_us"),
                    );
                    let end = self.lower_object_event(
                        SourceRef::Object(object.id),
                        *end_us,
                        Self::object_location(object, index, *end_us, ".kind.end_us"),
                    );
                    match (start, end) {
                        (Some(start), Some(end)) if object.kind.is_hold() => {
                            Some(LoweredObjectKind::Hold { start, end })
                        }
                        (Some(start), Some(end)) => {
                            if end.lowered_time.integer() <= start.lowered_time.integer() {
                                self.diagnostics.push(target_error_at(
                                    self.descriptor.id.clone(),
                                    "E_TARGET_HOLD_DURATION",
                                    format!(
                                        "mine {} has non-positive duration after lowering",
                                        object.id
                                    ),
                                    Self::object_location(object, index, *end_us, ".kind.end_us"),
                                    Vec::new(),
                                ));
                            }
                            Some(LoweredObjectKind::MineHold { start, end })
                        }
                        _ => None,
                    }
                }
            };
            if let Some(kind) = kind {
                lowered.push(LoweredObject {
                    id: object.id,
                    lane: object.lane,
                    source: SourceRef::Object(object.id),
                    kind,
                    original: object.clone(),
                });
            }
        }
        lowered
    }

    fn lower_object_event(
        &mut self,
        source: SourceRef,
        original: Time,
        location: Location,
    ) -> Option<LoweredEvent> {
        match lower_integer_time(original, self.descriptor.object_time_range) {
            Ok(milliseconds) => {
                self.count_object(original, milliseconds);
                Some(LoweredEvent {
                    source,
                    original_time: original,
                    lowered_time: LoweredTime::IntegerMilliseconds(milliseconds),
                })
            }
            Err(error) => {
                self.push_quantize_error(&error, true, location);
                None
            }
        }
    }

    fn lower_preview(&mut self) -> Option<LoweredEvent> {
        self.chart.media.preview_time.and_then(|time| {
            self.lower_object_event(
                SourceRef::Metadata(".media.preview_time_us".to_owned()),
                time,
                metadata_location(".media.preview_time_us", Some(time)),
            )
            .map(|event| {
                debug_assert!(matches!(event.source, SourceRef::Metadata(_)));
                event
            })
        })
    }

    fn lower_timing(&mut self) -> Vec<LoweredTimingPoint> {
        let mut result = Vec::new();
        for (index, point) in self.canonical_timing.clone().iter().enumerate() {
            let time_location =
                metadata_location(format!(".timing[{index}].at_us"), Some(point.at));
            let event =
                self.lower_control_event(SourceRef::TimingPoint(point.at), point.at, time_location);
            let tempo = self.lower_tempo(point, index);
            if let (Some(event), Some(tempo)) = (event, tempo) {
                result.push(LoweredTimingPoint {
                    event,
                    original: point.clone(),
                    tempo,
                });
            }
        }
        result
    }

    fn lower_tempo(&mut self, point: &TimingPoint, index: usize) -> Option<TargetTempoValue> {
        let (kind, exact) = match self.descriptor.backend {
            TargetBackend::Quaver => (
                TargetTempoKind::BeatsPerMinute,
                bpm_from_beat_length(point.beat_length.as_rational()),
            ),
            TargetBackend::Osu | TargetBackend::OverKey => (
                TargetTempoKind::BeatLengthMilliseconds,
                rational_div_i128(point.beat_length.as_rational(), 1000),
            ),
        };
        let exact = match exact {
            Ok(exact) => exact,
            Err(error) => {
                self.push_quantize_error(
                    &QuantizeError::Rational(error),
                    false,
                    metadata_location(format!(".timing[{index}].beat_length_us"), Some(point.at)),
                );
                return None;
            }
        };
        if let Some(range) = self.descriptor.beat_length_range {
            let beat_length_ms = rational_div_i128(point.beat_length.as_rational(), 1000);
            if !beat_length_ms.is_ok_and(|value| range.contains(value)) {
                self.diagnostics.push(target_error_at(
                    self.descriptor.id.clone(),
                    "E_TARGET_NUMERIC_RANGE",
                    format!(
                        "beat length {} us is outside {}..={} ms, which the game would silently limit",
                        point.beat_length, range.min, range.max
                    ),
                    metadata_location(format!(".timing[{index}].beat_length_us"), Some(point.at)),
                    Vec::new(),
                ));
            }
        }
        match LoweredNumber::lower_positive(
            &exact,
            self.descriptor.tempo_precision,
            self.descriptor.control_value_range,
        ) {
            Ok(lowered) => {
                self.count_numeric(&exact, lowered);
                Some(TargetTempoValue {
                    kind,
                    value: LoweredNumericValue { exact, lowered },
                })
            }
            Err(error) => {
                self.push_quantize_error(
                    &error,
                    false,
                    metadata_location(format!(".timing[{index}].beat_length_us"), Some(point.at)),
                );
                None
            }
        }
    }

    fn lower_control_event(
        &mut self,
        source: SourceRef,
        original: Time,
        location: Location,
    ) -> Option<LoweredEvent> {
        let range = self.descriptor.control_time_range;
        let lowered = match self.descriptor.control_time_precision {
            ControlTimePrecision::FiniteF32Milliseconds => {
                crate::lower_control_time_f32(original, range)
                    .map(LoweredTime::FiniteF32Milliseconds)
            }
            ControlTimePrecision::FiniteF64Milliseconds => {
                crate::lower_control_time_f64(original, range)
                    .map(LoweredTime::FiniteF64Milliseconds)
            }
        };
        match lowered {
            Ok(lowered_time) => {
                self.report
                    .quantization
                    .record_control_time(lowered_time.original_differs(original))
                    .unwrap_or_else(|overflow| self.counter_overflow(overflow));
                Some(LoweredEvent {
                    source,
                    original_time: original,
                    lowered_time,
                })
            }
            Err(error) => {
                self.push_quantize_error(&error, true, location);
                None
            }
        }
    }

    // Keep effective-event lowering, source attribution and retained points in one ordered pass.
    #[allow(clippy::too_many_lines)]
    fn lower_scroll(&mut self) -> Option<LoweredScrollMap> {
        let original = self.scroll.clone()?;
        if !self.descriptor.supports_scroll_natively() {
            let locations = self.scroll_loss_locations();
            if self.loss_policy.permits(LossCategory::DropScroll) {
                self.report.losses.push(crate::LossRecord {
                    category: LossCategory::DropScroll,
                    object_ids: Vec::new(),
                    locations: locations.clone(),
                });
                self.diagnostics.push(target_diagnostic(
                    self.descriptor.id.clone(),
                    Severity::Warning,
                    "W_DROP_SCROLL",
                    "dropped the explicit ScrollMap because the target has no native scroll semantics",
                    Some(metadata_location(self.scroll_path, None)),
                    locations,
                ));
            } else {
                self.diagnostics.push(target_diagnostic(
                    self.descriptor.id.clone(),
                    Severity::Error,
                    "E_TARGET_SCROLL",
                    "target rejects every explicit ScrollMap and DropScroll was not allowed",
                    Some(metadata_location(self.scroll_path, None)),
                    locations,
                ));
            }
            // In particular, no effective-scroll collision work is done here.
            return None;
        }

        let mut has_negative_scroll_time = false;
        if self.descriptor.control_time_range.reject_negative_original {
            for (index, point) in self.canonical_scroll.clone().iter().enumerate() {
                if let Err(error) = crate::reject_original_negative(point.at) {
                    has_negative_scroll_time = true;
                    self.push_quantize_error(
                        &error,
                        true,
                        metadata_location(
                            format!("{}.points[{index}].at_us", self.scroll_path),
                            Some(point.at),
                        ),
                    );
                }
            }
        }
        if has_negative_scroll_time {
            return None;
        }

        let exact = match crate::exact_effective_scroll(&self.chart.timing, &original) {
            Ok(events) => events,
            Err(error) => {
                self.diagnostics.push(target_error_at(
                    self.descriptor.id.clone(),
                    "E_TARGET_NUMERIC_RANGE",
                    error.to_string(),
                    metadata_location(self.scroll_path, None),
                    Vec::new(),
                ));
                return None;
            }
        };
        let exact = self.limit_scroll(exact);
        let mut effective = Vec::new();
        let mut points = Vec::new();
        for event in &exact {
            let location = self.source_location(&event.sources[0]);
            match lower_scroll_event_for_target(
                event,
                self.descriptor.backend,
                self.descriptor.control_time_precision,
                self.descriptor.control_time_range,
                self.descriptor.scroll_multiplier_precision,
                self.descriptor.control_value_range,
            ) {
                Ok(lowered) => {
                    self.report
                        .quantization
                        .record_control_time(
                            lowered.lowered_time.original_differs(event.original_time),
                        )
                        .unwrap_or_else(|overflow| self.counter_overflow(overflow));
                    self.count_numeric(&lowered.target_value.exact, lowered.target_value.lowered);
                    effective.push(lowered);
                }
                Err(error) => {
                    let is_time = matches!(
                        &error,
                        QuantizeError::NegativeOriginalTime { .. }
                            | QuantizeError::TimeOutOfRange { .. }
                    );
                    self.push_quantize_error(&error, is_time, location);
                }
            }
        }
        // Scroll points share the already-merged effective target timestamp;
        // they are not a second set of emitted target numeric values.
        let times: BTreeMap<_, _> = effective
            .iter()
            .map(|event| (event.original_time, event.lowered_time))
            .collect();
        for point in &self.canonical_scroll {
            if let Some(lowered_time) = times.get(&point.at).copied() {
                points.push(LoweredScrollPoint {
                    event: LoweredEvent {
                        source: SourceRef::ScrollPoint(point.at),
                        original_time: point.at,
                        lowered_time,
                    },
                    original: point.clone(),
                });
            }
        }
        Some(LoweredScrollMap {
            reference_beat_length_us: original.reference_beat_length,
            initial_multiplier: original.initial_multiplier,
            points,
            effective,
        })
    }

    fn record_loss(&mut self, loss: crate::LossRecord) {
        let mut diagnostic = target_warning(
            self.descriptor.id.clone(),
            loss.category.warning_code(),
            format!(
                "{} chart value(s) have no equivalent in this target ({})",
                loss.locations.len(),
                loss.category.as_str()
            ),
        );
        diagnostic.related.clone_from(&loss.locations);
        self.diagnostics.push(diagnostic);
        self.report.losses.push(loss);
    }

    /// Return v1.1 scroll the target supports. Unsupported scroll is reduced to
    /// a plain map, dropped, or rejected according to the loss policy.
    fn resolve_advanced_scroll(&mut self) -> Option<bmir_core::features::AdvancedScroll> {
        let advanced = self.chart.features.scroll.as_ref()?;
        if self.scroll.is_some() {
            return None;
        }
        let has = |feature| self.descriptor.features.contains(&feature);
        let grouped = advanced.has_groups() && !has(crate::Feature::ScrollGroups);
        let factors = advanced.has_speed_factors() && !has(crate::Feature::SpeedFactors);
        let signed = advanced.has_non_positive() && !has(crate::Feature::SignedScroll);
        if !grouped && !factors && !signed {
            return Some(advanced.clone());
        }
        if !grouped
            && !factors
            && self.descriptor.scroll_multiplier_range.is_some()
            && self.loss_policy.permits(LossCategory::ClampScroll)
        {
            // Far below every supported minimum, so limit_scroll reports it.
            let tiny = Rational::new(1, 1_000_000_000_000).expect("nonzero denominator");
            let mut positive = advanced.clone();
            let track = &mut positive.default;
            for value in std::iter::once(&mut track.initial_multiplier)
                .chain(track.points.iter_mut().map(|point| &mut point.multiplier))
            {
                if !value.is_positive() {
                    *value = tiny;
                }
            }
            self.scroll = positive.as_basic();
            self.canonical_scroll = self
                .scroll
                .as_ref()
                .map_or_else(Vec::new, |scroll| scroll.points.clone());
            self.canonical_scroll.sort_by_key(|point| point.at);
            self.scroll_indices = self
                .canonical_scroll
                .iter()
                .enumerate()
                .map(|(index, point)| (point.at.get(), index))
                .collect();
            return None;
        }
        let location = metadata_location(".features.scroll", None);
        if self.loss_policy.permits(LossCategory::DropScroll) {
            self.record_loss(crate::LossRecord {
                category: LossCategory::DropScroll,
                object_ids: Vec::new(),
                locations: vec![location],
            });
        } else {
            let mut missing = Vec::new();
            if grouped {
                missing.push("scroll groups");
            }
            if factors {
                missing.push("speed factors");
            }
            if signed {
                missing.push("zero or negative multipliers");
            }
            self.diagnostics.push(target_error_at(
                self.descriptor.id.clone(),
                "E_TARGET_SCROLL",
                format!("target does not support {}", missing.join(", ")),
                location,
                Vec::new(),
            ));
        }
        None
    }

    /// Reject, or with permission clamp, multipliers the game would limit.
    fn limit_scroll(
        &mut self,
        mut events: Vec<crate::EffectiveScrollEvent>,
    ) -> Vec<crate::EffectiveScrollEvent> {
        let Some(range) = self.descriptor.scroll_multiplier_range else {
            return events;
        };
        let clamp = self.loss_policy.permits(LossCategory::ClampScroll);
        let mut clamped = Vec::new();
        for event in &mut events {
            if range.contains(event.multiplier) {
                continue;
            }
            let location = self.source_location(&event.sources[0]);
            if clamp {
                event.multiplier = range.clamp(event.multiplier);
                clamped.push(location);
            } else {
                self.diagnostics.push(target_error_at(
                    self.descriptor.id.clone(),
                    "E_TARGET_NUMERIC_RANGE",
                    format!(
                        "effective scroll multiplier {} is outside {}..={}, which the game would silently limit; ClampScroll was not allowed",
                        event.multiplier, range.min, range.max
                    ),
                    location,
                    Vec::new(),
                ));
            }
        }
        if !clamped.is_empty() {
            self.record_loss(crate::LossRecord {
                category: LossCategory::ClampScroll,
                object_ids: Vec::new(),
                locations: clamped,
            });
        }
        events
    }

    fn validate_objects(&mut self, objects: &[LoweredObject]) {
        let intervals: Vec<_> = objects
            .iter()
            .filter_map(|object| match &object.kind {
                LoweredObjectKind::Tap { event } => event.lowered_time.integer().map(|time| {
                    PlayableInterval::tap(object.id, object.lane, time, event.original_time)
                }),
                LoweredObjectKind::Hold { start, end } => {
                    match (start.lowered_time.integer(), end.lowered_time.integer()) {
                        (Some(start_ms), Some(end_ms)) => Some(PlayableInterval::hold(
                            object.id,
                            object.lane,
                            start_ms,
                            end_ms,
                            start.original_time,
                            end.original_time,
                        )),
                        _ => None,
                    }
                }
                LoweredObjectKind::Mine { .. } | LoweredObjectKind::MineHold { .. } => None,
            })
            .collect();
        for issue in validate_playable_intervals(&intervals) {
            let (code, field, message) = match issue.kind {
                IntervalIssueKind::NonPositiveHoldDuration => (
                    "E_TARGET_HOLD_DURATION",
                    ".kind.end_us",
                    format!(
                        "hold {} has non-positive duration after lowering; no Hold-to-Tap conversion is allowed",
                        issue.left.id.get()
                    ),
                ),
                IntervalIssueKind::QuantizedHeadCollision => (
                    "E_TARGET_TIME_COLLISION",
                    ".kind.start_us",
                    format!(
                        "objects {} and {} collide at one lane/time after lowering",
                        issue.left.id.get(),
                        issue.right.id.get()
                    ),
                ),
                IntervalIssueKind::QuantizedTailCollision => (
                    "E_TARGET_TIME_COLLISION",
                    ".kind.end_us",
                    format!(
                        "hold {} tail crosses the next playable head {} after lowering",
                        issue.left.id.get(),
                        issue.right.id.get()
                    ),
                ),
            };
            let (left_time, right_time) = match issue.kind {
                IntervalIssueKind::QuantizedHeadCollision => {
                    (issue.left.original_start, issue.right.original_start)
                }
                _ => (
                    issue.left.original_end.unwrap_or(issue.left.original_start),
                    issue.right.original_start,
                ),
            };
            let left_object = self.object_by_id(issue.left.id);
            let right_object = self.object_by_id(issue.right.id);
            let primary = Self::object_location(
                left_object,
                self.object_indices[&issue.left.id.get()],
                left_time,
                field,
            );
            let related = vec![Self::object_location(
                right_object,
                self.object_indices[&issue.right.id.get()],
                right_time,
                ".kind.start_us",
            )];
            self.diagnostics.push(target_error_at(
                self.descriptor.id.clone(),
                code,
                message,
                primary,
                related,
            ));
        }
    }

    fn validate_controls(
        &mut self,
        timing: &[LoweredTimingPoint],
        scroll: Option<&LoweredScrollMap>,
    ) {
        let samples: Vec<_> = if let Some(scroll) = scroll {
            scroll
                .effective
                .iter()
                .map(LoweredScrollEvent::sample)
                .collect()
        } else {
            timing
                .iter()
                .map(|point| LoweredControlSample {
                    original_time: point.event.original_time,
                    lowered_time: point.event.lowered_time,
                    sources: vec![point.event.source.clone()],
                })
                .collect()
        };
        for issue in validate_control_order(&samples) {
            if issue.kind == ControlOrderIssueKind::MixedPrecision {
                continue; // A single descriptor makes this unreachable.
            }
            let mut earlier: Vec<_> = issue
                .earlier_sources
                .iter()
                .flat_map(|source| self.source_locations(source))
                .collect();
            let later: Vec<_> = issue
                .later_sources
                .iter()
                .flat_map(|source| self.source_locations(source))
                .collect();
            let primary = earlier
                .first()
                .cloned()
                .unwrap_or_else(|| metadata_location(".timing", Some(issue.earlier_original_time)));
            let mut related = earlier.split_off(1.min(earlier.len()));
            related.extend(later);
            let (code, message) = match issue.kind {
                ControlOrderIssueKind::QuantizedCollision
                | ControlOrderIssueKind::DuplicateOriginalTime => (
                    "E_TARGET_TIME_COLLISION",
                    format!(
                        "originally distinct control events at {} and {} us collide after target lowering",
                        issue.earlier_original_time.get(),
                        issue.later_original_time.get()
                    ),
                ),
                ControlOrderIssueKind::QuantizedOrderReversed => (
                    "E_TARGET_TIME_RANGE",
                    "control events lost their original strict order after target lowering"
                        .to_owned(),
                ),
                ControlOrderIssueKind::MixedPrecision => unreachable!(),
            };
            self.diagnostics.push(target_error_at(
                self.descriptor.id.clone(),
                code,
                message,
                primary,
                related,
            ));
        }
    }

    fn source_locations(&self, source: &SourceRef) -> Vec<Location> {
        match source {
            SourceRef::TimingPoint(time) => {
                vec![metadata_location(
                    format!(
                        ".timing[{}].at_us",
                        self.timing_indices.get(&time.get()).copied().unwrap_or(0)
                    ),
                    Some(*time),
                )]
            }
            SourceRef::ScrollPoint(time) => {
                vec![metadata_location(
                    format!(
                        "{}.points[{}].at_us",
                        self.scroll_path,
                        self.scroll_indices.get(&time.get()).copied().unwrap_or(0)
                    ),
                    Some(*time),
                )]
            }
            SourceRef::Object(id) => self
                .object_indices
                .get(&id.get())
                .map(|index| {
                    let object = &self.canonical_objects[*index];
                    vec![Self::object_location(
                        object,
                        *index,
                        object.kind.start_time(),
                        ".kind",
                    )]
                })
                .unwrap_or_default(),
            SourceRef::Metadata(path) => vec![metadata_location(path, None)],
        }
    }

    fn source_location(&self, source: &SourceRef) -> Location {
        self.source_locations(source)
            .into_iter()
            .next()
            .unwrap_or_else(|| metadata_location(".timing", None))
    }

    fn scroll_loss_locations(&self) -> Vec<Location> {
        let mut locations = vec![
            metadata_location(
                if self.scroll_path == ".scroll" {
                    ".scroll.reference_beat_length_us"
                } else {
                    ".features.scroll.reference_beat_length_us"
                },
                None,
            ),
            metadata_location(format!("{}.initial_multiplier", self.scroll_path), None),
        ];
        for (index, point) in self.canonical_scroll.clone().iter().enumerate() {
            locations.push(metadata_location(
                format!("{}.points[{index}]", self.scroll_path),
                Some(point.at),
            ));
        }
        crate::sort_locations(&mut locations);
        locations
    }

    fn object_by_id(&self, id: ObjectId) -> &ChartObject {
        &self.canonical_objects[self.object_indices[&id.get()]]
    }

    fn object_location(object: &ChartObject, index: usize, time: Time, suffix: &str) -> Location {
        crate::location(
            Some(object.id),
            Some(object.lane),
            Some(time),
            Some(format!(".objects[{index}]{suffix}")),
            None,
        )
    }

    fn push_quantize_error(&mut self, error: &QuantizeError, is_time: bool, primary: Location) {
        let code = if is_time {
            "E_TARGET_TIME_RANGE"
        } else {
            "E_TARGET_NUMERIC_RANGE"
        };
        self.diagnostics.push(target_error_at(
            self.descriptor.id.clone(),
            code,
            error.to_string(),
            primary,
            Vec::new(),
        ));
    }

    fn count_object(&mut self, original: Time, lowered: i64) {
        if let Err(overflow) = count_object_time(&mut self.report.quantization, original, lowered) {
            self.counter_overflow(overflow);
        }
    }

    fn count_numeric(&mut self, exact: &Rational, lowered: LoweredNumber) {
        if let Err(overflow) = crate::count_numeric(&mut self.report.quantization, exact, lowered) {
            self.counter_overflow(overflow);
        }
    }

    fn counter_overflow(&mut self, overflow: crate::CounterOverflow) {
        self.diagnostics.push(target_error(
            self.descriptor.id.clone(),
            "E_TARGET_NUMERIC_RANGE",
            overflow.to_string(),
        ));
    }
}

fn original_object_sort_key(object: &ChartObject) -> (i64, u32, u64) {
    (
        object.kind.start_time().get(),
        object.lane.get(),
        object.id.get(),
    )
}

/// Build source locations for an explicit error involving several source refs.
pub fn locations_for_sources(sources: &[SourceRef]) -> Vec<Location> {
    let mut locations: Vec<_> = sources
        .iter()
        .map(|source| match source {
            SourceRef::TimingPoint(time) => {
                metadata_location(format!(".timing[at_us={}]", time.get()), Some(*time))
            }
            SourceRef::ScrollPoint(time) => {
                metadata_location(format!(".scroll.points[at_us={}]", time.get()), Some(*time))
            }
            SourceRef::Object(id) => crate::location(
                Some(*id),
                None,
                None,
                Some(format!(".objects[id={}]", id.get())),
                None,
            ),
            SourceRef::Metadata(path) => metadata_location(path, None),
        })
        .collect();
    crate::sort_locations(&mut locations);
    locations
}
