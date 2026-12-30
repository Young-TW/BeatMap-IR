#![allow(
    clippy::result_large_err,
    reason = "internal helpers return the shared Diagnostic directly to its final diagnostic vector"
)]

use bmir_core::{Chart, Diagnostic, ObjectId, OutputPath, TargetId, Time};
use bmir_target::{
    ControlTimePrecision, Emission, EmitFailure, EmitOptions, Feature, KeyCountPredicate,
    LoweredNumber, LoweredObjectKind, LoweredTargetChart, LoweredTime, Lowering, LoweringReport,
    NumericPrecision, ObjectKindCapability, OutputFile, ScrollCapability, Target, TargetBackend,
    TargetDescriptor, TargetOptions, TargetScrollValueKind, TargetTempoKind, default_chart_output,
    feature_output_plan, flattened_asset_name, metadata_location, quantize_for, sort_diagnostics,
    target_error, target_error_at,
};

use crate::{
    GameMode, HitObject, HitObjectType, NormalizationReplay, QuaDocument, SliderVelocity,
    TimeSignature, TimingPoint, replay_normalization, serialize_qua_document,
};

pub const QUAVER_TARGET_NAME: &str = "quaver-v1";
pub const QUAVER_BACKEND_VERSION: &str = "2";

/// Fully lowered target model. `document` remains denormalized even though
/// `normalization.normalized` contains the successful runtime replay clone.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredQuaverChart {
    pub document: QuaDocument,
    pub normalization: NormalizationReplay,
    pub output_path: OutputPath,
    pub diagnostics: Vec<Diagnostic>,
    pub report: LoweringReport,
    /// Shared exact-rational/source view for cross-target verification.
    pub lowered: LoweredTargetChart,
}

/// BMIR's no-scratch, native Tap/Hold/Mine Quaver v1 backend.
#[derive(Clone, Debug)]
pub struct QuaverBackend {
    descriptor: TargetDescriptor,
}

impl Default for QuaverBackend {
    fn default() -> Self {
        let mut descriptor = TargetDescriptor::v1(
            TargetId::from(QUAVER_TARGET_NAME),
            TargetBackend::Quaver,
            "qua",
            KeyCountPredicate::range(1, 10),
            [
                ObjectKindCapability::Tap,
                ObjectKindCapability::Hold,
                ObjectKindCapability::Mine,
            ],
            ScrollCapability::Native,
            ControlTimePrecision::FiniteF32Milliseconds,
            NumericPrecision::FiniteF32,
        );
        QUAVER_BACKEND_VERSION.clone_into(&mut descriptor.backend_version);
        descriptor.scratch_is_extra_key = true;
        descriptor.features = [
            Feature::Genre,
            Feature::Description,
            Feature::OnlineIds,
            Feature::ScratchLast,
            Feature::Banner,
            Feature::HideBarlines,
            Feature::HitsoundFlags,
            Feature::KeySound,
            Feature::MultipleKeySounds,
            Feature::RateIndependentSamples,
            Feature::SoundEvents,
            Feature::Bookmarks,
            Feature::BookmarkDetails,
            Feature::EditorLayers,
            Feature::SignedScroll,
            Feature::SpeedFactors,
            Feature::ScrollGroups,
        ]
        .into();
        Self { descriptor }
    }
}

impl QuaverBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use the `.qua` lowering for a compatible game with its own limits.
    pub fn with_descriptor(descriptor: TargetDescriptor) -> Self {
        Self { descriptor }
    }

    /// Core validation → shared quantization → complete Quaver model → runtime
    /// guard. This method deliberately does not serialize the normalized clone.
    ///
    /// # Errors
    ///
    /// Returns every available diagnostic when validation, target quantization,
    /// output/asset validation, or the runtime normalization guard fails.
    pub fn lower(
        &self,
        chart: &Chart,
        options: &EmitOptions,
    ) -> Result<LoweredQuaverChart, EmitFailure> {
        lower_chart(self, chart, options)
    }

    fn emission(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        let lowered = self.lower(chart, options)?;
        let LoweredQuaverChart {
            document,
            normalization: _,
            output_path,
            diagnostics,
            report,
            lowered,
        } = lowered;
        let mut bytes = Vec::new();
        serialize_qua_document(&document, &mut bytes).map_err(|error| {
            EmitFailure::new(vec![target_error(
                self.descriptor.id.clone(),
                "E_TARGET_NUMERIC_RANGE",
                format!("validated Quaver model could not be encoded: {error}"),
            )])
        })?;
        let plan = feature_output_plan(
            self.descriptor.id.clone(),
            chart,
            &lowered.features,
            Vec::new(),
            vec![OutputFile {
                path: output_path,
                bytes,
            }],
        )?;
        Ok(plan.emission(diagnostics, report))
    }
}

impl Target for QuaverBackend {
    fn descriptor(&self) -> &TargetDescriptor {
        &self.descriptor
    }

    fn check(&self, chart: &Chart, options: &EmitOptions) -> Vec<Diagnostic> {
        // The complete pure pipeline ensures dry-run and emit cannot drift,
        // including output-name/asset collisions and runtime normalization.
        match self.emission(chart, options) {
            Ok(emission) => emission.diagnostics,
            Err(failure) => failure.diagnostics,
        }
    }

    fn emit(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        self.emission(chart, options)
    }
}

/// Stateless convenience lowering with [`QuaverBackend::default`].
///
/// # Errors
///
/// Returns the same diagnostics as [`QuaverBackend::lower`] when any stage of
/// lowering or runtime validation rejects the chart.
pub fn lower_quaver_chart(
    chart: &Chart,
    options: &EmitOptions,
) -> Result<LoweredQuaverChart, EmitFailure> {
    QuaverBackend::default().lower(chart, options)
}

#[allow(
    clippy::too_many_lines,
    reason = "the linear pipeline keeps every failure boundary explicit and auditable"
)]
fn lower_chart(
    backend: &QuaverBackend,
    chart: &Chart,
    options: &EmitOptions,
) -> Result<LoweredQuaverChart, EmitFailure> {
    let validation = bmir_core::validate(chart);
    let has_core_errors = validation.has_errors();
    let mut core_diagnostics = validation.diagnostics;
    if has_core_errors {
        return Err(EmitFailure::new(core_diagnostics));
    }

    let Lowering {
        chart: lowered,
        mut diagnostics,
        report,
    } = match quantize_for(&backend.descriptor, chart, options) {
        Ok(lowering) => lowering,
        Err(mut failure) => {
            core_diagnostics.append(&mut failure.diagnostics);
            return Err(EmitFailure::new(core_diagnostics));
        }
    };
    diagnostics.append(&mut core_diagnostics);

    if !matches!(options.target, TargetOptions::Quaver(_)) {
        diagnostics.push(target_error(
            backend.descriptor.id.clone(),
            "E_TARGET_OPTIONS",
            format!("{} requires TargetOptions::Quaver", backend.descriptor.id),
        ));
        return Err(EmitFailure::new(diagnostics));
    }

    for (index, point) in lowered.timing.iter().enumerate() {
        if !matches!(point.original.meter.get(), 3 | 4) {
            diagnostics.push(target_error_at(
                backend.descriptor.id.clone(),
                "E_TARGET_METER",
                format!(
                    "Quaver v1 supports only meter 3 or 4, not {}",
                    point.original.meter.get()
                ),
                metadata_location(
                    format!(".timing[{index}].meter"),
                    Some(point.event.original_time),
                ),
                Vec::new(),
            ));
        }
    }
    if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == bmir_core::Severity::Error)
    {
        return Err(EmitFailure::new(diagnostics));
    }

    let output_path =
        match default_chart_output(chart, &backend.descriptor, options.chart_stem.as_deref()) {
            Ok(path) => path,
            Err(error) => {
                diagnostics.push(target_error_at(
                    backend.descriptor.id.clone(),
                    "E_TARGET_OPTIONS",
                    format!("invalid chart stem/output filename: {error}"),
                    metadata_location(".chart_stem", None),
                    Vec::new(),
                ));
                return Err(EmitFailure::new(diagnostics));
            }
        };
    let audio_file = match flattened_media_name(
        &backend.descriptor.id,
        chart.media.audio.as_ref(),
        ".media.audio",
    ) {
        Ok(name) => name.unwrap_or_default(),
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            return Err(EmitFailure::new(diagnostics));
        }
    };
    let background_file = match flattened_media_name(
        &backend.descriptor.id,
        chart.media.background.as_ref(),
        ".media.background",
    ) {
        Ok(name) => name.unwrap_or_default(),
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            return Err(EmitFailure::new(diagnostics));
        }
    };

    let mut document = match build_document(&backend.descriptor.id, chart, &lowered) {
        Ok(document) => document,
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            return Err(EmitFailure::new(diagnostics));
        }
    };
    document.audio_file = audio_file;
    document.background_file = background_file;
    if let Err(diagnostic) =
        crate::features::apply(&mut document, chart, &lowered, &backend.descriptor)
    {
        diagnostics.push(diagnostic);
        return Err(EmitFailure::new(diagnostics));
    }

    // This is executed for explicit and null scroll alike. It is before byte
    // generation and bundle planning, so an error cannot return partial output.
    let normalization = match replay_normalization(&document) {
        Ok(replay) => replay,
        Err(error) => {
            diagnostics.push(target_error(
                backend.descriptor.id.clone(),
                "E_TARGET_NUMERIC_RANGE",
                format!("Quaver runtime normalization guard rejected the map: {error}"),
            ));
            return Err(EmitFailure::new(diagnostics));
        }
    };

    sort_diagnostics(&mut diagnostics);
    Ok(LoweredQuaverChart {
        document,
        normalization,
        output_path,
        diagnostics,
        report,
        lowered,
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "constructing the full target model keeps each field's conversion visible"
)]
fn build_document(
    target: &TargetId,
    chart: &Chart,
    lowered: &LoweredTargetChart,
) -> Result<QuaDocument, Diagnostic> {
    let has_scratch_key = lowered.features.layout.scratch_lane.is_some();
    let mode_keys = lowered.key_count.get() - u32::from(has_scratch_key);
    let mode = GameMode::from_key_count(mode_keys).ok_or_else(|| {
        target_error(
            target.clone(),
            "E_TARGET_KEY_COUNT",
            format!("{} keys has no Quaver GameMode", lowered.key_count.get()),
        )
    })?;

    let key_count = i32::try_from(lowered.key_count.get()).map_err(|_| {
        target_error(
            target.clone(),
            "E_TARGET_KEY_COUNT",
            "selected Quaver GameMode cannot be represented as an i32 key count",
        )
    })?;

    let mut has_mines = false;
    let mut hit_objects = Vec::with_capacity(lowered.objects.len());
    for object in &lowered.objects {
        let lane = i32::try_from(object.lane.get() + 1).map_err(|_| {
            object_error(
                target,
                object.id,
                object.original.start_time(),
                "lane does not fit Quaver i32",
            )
        })?;
        if lane < 1 || lane > key_count {
            return Err(object_error(
                target,
                object.id,
                object.original.start_time(),
                "lane is outside the selected GameMode",
            ));
        }
        let (start_time, end_time, object_type) = match &object.kind {
            LoweredObjectKind::Tap { event } => {
                (integer_time(event.lowered_time)?, 0, HitObjectType::Normal)
            }
            LoweredObjectKind::Hold { start, end } => (
                integer_time(start.lowered_time)?,
                integer_time(end.lowered_time)?,
                HitObjectType::Normal,
            ),
            LoweredObjectKind::Mine { event } => {
                has_mines = true;
                (integer_time(event.lowered_time)?, 0, HitObjectType::Mine)
            }
            LoweredObjectKind::MineHold { start, end } => {
                has_mines = true;
                (
                    integer_time(start.lowered_time)?,
                    integer_time(end.lowered_time)?,
                    HitObjectType::Mine,
                )
            }
        };
        hit_objects.push(HitObject {
            start_time,
            end_time,
            lane,
            object_type,
            ..crate::features::object_fields(object.id, &lowered.features)
        });
    }

    let mut timing_points = Vec::with_capacity(lowered.timing.len());
    for point in &lowered.timing {
        if point.tempo.kind != TargetTempoKind::BeatsPerMinute {
            return Err(target_error(
                target.clone(),
                "E_TARGET_NUMERIC_RANGE",
                "shared Quaver lowering did not produce BPM",
            ));
        }
        let signature = match point.original.meter.get() {
            3 => TimeSignature::Triple,
            4 => TimeSignature::Quadruple,
            meter => {
                return Err(target_error_at(
                    target.clone(),
                    "E_TARGET_METER",
                    format!("unsupported Quaver meter {meter}"),
                    metadata_location(".timing.meter", Some(point.event.original_time)),
                    Vec::new(),
                ));
            }
        };
        timing_points.push(TimingPoint {
            start_time: float_time(point.event.lowered_time)?,
            bpm: float_number(point.tempo.value.lowered)?,
            signature,
            // Never rely on the official zero-value/default restoration path.
            hidden: lowered
                .features
                .presentation
                .barlines
                .contains_key(&point.event.original_time),
        });
    }

    let mut slider_velocities = Vec::new();
    if let Some(scroll) = &lowered.scroll {
        slider_velocities.reserve(scroll.effective.len());
        for event in &scroll.effective {
            if event.target_value.kind != TargetScrollValueKind::ScrollMultiplier {
                return Err(target_error(
                    target.clone(),
                    "E_TARGET_NUMERIC_RANGE",
                    "shared Quaver lowering produced a non-Q scroll value",
                ));
            }
            slider_velocities.push(SliderVelocity {
                start_time: float_time(event.lowered_time)?,
                multiplier: float_number(event.target_value.lowered)?,
            });
        }
    }
    document_sort(&mut timing_points, &mut slider_velocities, &mut hit_objects);

    let song_preview_time = match &lowered.preview_time {
        Some(preview) => integer_time(preview.lowered_time)?,
        None => 0,
    };
    let metadata = &chart.metadata;
    Ok(QuaDocument {
        qua_version: i32::from(has_mines),
        mode,
        title: metadata.title.clone(),
        artist: metadata.artist.clone(),
        source: metadata.source.clone(),
        creator: metadata.creator.clone(),
        difficulty_name: metadata.difficulty.clone(),
        audio_file: String::new(),
        background_file: String::new(),
        song_preview_time,
        tags: chart.tag_line(),
        has_scratch_key,
        timing_points,
        bpm_does_not_affect_scroll_velocity: false,
        initial_scroll_velocity: 0.0,
        slider_velocities,
        hit_objects,
        ..QuaDocument::default()
    })
}

fn document_sort(
    timing: &mut [TimingPoint],
    sliders: &mut [SliderVelocity],
    objects: &mut [HitObject],
) {
    // Shared lowering is already original-time ordered. Sorting by actual final
    // fields here makes the model canonical even if a future view is permuted.
    timing.sort_by(|left, right| left.start_time.total_cmp(&right.start_time));
    sliders.sort_by(|left, right| left.start_time.total_cmp(&right.start_time));
    objects.sort_by_key(|object| object.start_time);
}

fn integer_time(time: LoweredTime) -> Result<i32, Diagnostic> {
    time.integer()
        .and_then(|value| i32::try_from(value).ok())
        .ok_or_else(|| {
            target_error(
                TargetId::from(QUAVER_TARGET_NAME),
                "E_TARGET_TIME_RANGE",
                "shared Quaver lowering produced an out-of-range integer object time",
            )
        })
}

fn float_time(time: LoweredTime) -> Result<f32, Diagnostic> {
    match time {
        LoweredTime::FiniteF32Milliseconds(value) if value.is_finite() => Ok(value),
        _ => Err(target_error(
            TargetId::from(QUAVER_TARGET_NAME),
            "E_TARGET_TIME_RANGE",
            "shared Quaver lowering produced a non-f32 control time",
        )),
    }
}

fn float_number(number: LoweredNumber) -> Result<f32, Diagnostic> {
    match number {
        LoweredNumber::F32(value) if value.is_finite() && value > 0.0 => Ok(value),
        _ => Err(target_error(
            TargetId::from(QUAVER_TARGET_NAME),
            "E_TARGET_NUMERIC_RANGE",
            "shared Quaver lowering produced a non-finite or non-positive f32 control value",
        )),
    }
}

fn object_error(target: &TargetId, id: ObjectId, time: Time, message: &str) -> Diagnostic {
    target_error_at(
        target.clone(),
        "E_TARGET_KEY_COUNT",
        message,
        bmir_core::Location::new()
            .with_object_id(id)
            .with_time(time)
            .with_json_path(format!(".objects[id={}]", id.get())),
        Vec::new(),
    )
}

pub(crate) fn flattened_media_name(
    target: &TargetId,
    asset: Option<&bmir_core::AssetRef>,
    path: &str,
) -> Result<Option<String>, Diagnostic> {
    let Some(asset) = asset else {
        return Ok(None);
    };
    flattened_asset_name(asset)
        .map(|name| Some(name.into_string()))
        .map_err(|error| {
            target_error_at(
                target.clone(),
                "E_TARGET_OUTPUT_PATH",
                format!("asset basename is not a legal output path: {error}"),
                metadata_location(path, None),
                Vec::new(),
            )
        })
}
