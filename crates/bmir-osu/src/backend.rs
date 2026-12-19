use bmir_core::{Chart, Diagnostic, Location, ObjectId, OutputPath, TargetId, Time};
use bmir_target::{
    ControlTimePrecision, Emission, EmitFailure, EmitOptions, KeyCountPredicate, LoweredObjectKind,
    LoweredTargetChart, LoweredTime, Lowering, LoweringReport, NumericPrecision,
    ObjectKindCapability, OutputFile, ScrollCapability, Target, TargetBackend, TargetDescriptor,
    TargetOptions, TargetScrollValueKind, default_chart_output, flattened_asset_name,
    media_output_plan, metadata_location, quantize_for, sort_diagnostics, target_error,
    target_error_at,
};

use crate::{
    OsuBackground, OsuDifficulty, OsuFile, OsuGeneral, OsuHitObject, OsuHitObjectKind, OsuMetadata,
    OsuTimingPoint, encode_osu_file, lane_to_x,
};

pub const OSU_TARGET_NAME: &str = "osu-mania-v14";
pub const OSU_BACKEND_VERSION: &str = "1";

/// A validated target-local chart before final text encoding and bundle-level
/// collision planning. Compatibility backends can reuse this artifact after
/// applying their own stricter semantic checks.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredOsuChart {
    pub file: OsuFile,
    pub output_path: OutputPath,
    pub diagnostics: Vec<Diagnostic>,
    pub report: LoweringReport,
    /// Shared lowering view retained for integrations which need exact source
    /// identities and exact rational values beside their target floats.
    pub lowered: LoweredTargetChart,
}

/// BMIR's single-stage osu!mania version 14 backend.
#[derive(Clone, Debug)]
pub struct OsuBackend {
    descriptor: TargetDescriptor,
}

impl Default for OsuBackend {
    fn default() -> Self {
        let mut descriptor = TargetDescriptor::v1(
            TargetId::from(OSU_TARGET_NAME),
            TargetBackend::Osu,
            "osu",
            KeyCountPredicate::range(1, 10),
            [ObjectKindCapability::Tap, ObjectKindCapability::Hold],
            ScrollCapability::Native,
            ControlTimePrecision::FiniteF64Milliseconds,
            NumericPrecision::FiniteF64,
        );
        OSU_BACKEND_VERSION.clone_into(&mut descriptor.backend_version);
        Self { descriptor }
    }
}

impl OsuBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Run core validation, shared lowering, and target-local validation while
    /// retaining the format model instead of immediately serializing it.
    ///
    /// # Errors
    ///
    /// Returns all canonicalized core or target diagnostics when validation,
    /// lowering, quantization, or output-name planning rejects the chart.
    pub fn lower(
        &self,
        chart: &Chart,
        options: &EmitOptions,
    ) -> Result<LoweredOsuChart, EmitFailure> {
        lower_chart(self, chart, options)
    }

    fn emission(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        let lowered = self.lower(chart, options)?;
        let LoweredOsuChart {
            file,
            output_path,
            mut diagnostics,
            report,
            lowered: _,
        } = lowered;
        let bytes = match encode_osu_file(&file) {
            Ok(bytes) => bytes,
            Err(error) => {
                diagnostics.push(target_error(
                    self.descriptor.id.clone(),
                    "E_TARGET_NUMERIC_RANGE",
                    format!("validated osu format model could not be encoded: {error}"),
                ));
                return Err(emit_failure(diagnostics));
            }
        };
        let plan = match media_output_plan(
            self.descriptor.id.clone(),
            chart,
            vec![OutputFile {
                path: output_path,
                bytes,
            }],
        ) {
            Ok(plan) => plan,
            Err(mut failure) => {
                diagnostics.append(&mut failure.diagnostics);
                return Err(emit_failure(diagnostics));
            }
        };
        Ok(plan.emission(diagnostics, report))
    }
}

impl Target for OsuBackend {
    fn descriptor(&self) -> &TargetDescriptor {
        &self.descriptor
    }

    fn check(&self, chart: &Chart, options: &EmitOptions) -> Vec<Diagnostic> {
        // All operations are pure. Running the full pipeline gives dry-run
        // callers exactly the same core, target, and packaging checks as emit.
        match self.emission(chart, options) {
            Ok(emission) => emission.diagnostics,
            Err(failure) => failure.diagnostics,
        }
    }

    fn emit(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        self.emission(chart, options)
    }
}

/// Stateless convenience entry point using [`OsuBackend::default`].
///
/// # Errors
///
/// Returns the same canonicalized diagnostics as [`OsuBackend::lower`].
pub fn lower_osu_chart(
    chart: &Chart,
    options: &EmitOptions,
) -> Result<LoweredOsuChart, EmitFailure> {
    OsuBackend::default().lower(chart, options)
}

fn lower_chart(
    backend: &OsuBackend,
    chart: &Chart,
    options: &EmitOptions,
) -> Result<LoweredOsuChart, EmitFailure> {
    let validation = bmir_core::validate(chart);
    let has_core_errors = validation.has_errors();
    let mut core_diagnostics = validation.diagnostics;
    if has_core_errors {
        return Err(emit_failure(core_diagnostics));
    }

    let Lowering {
        chart: lowered,
        mut diagnostics,
        report,
    } = match quantize_for(&backend.descriptor, chart, options) {
        Ok(lowering) => lowering,
        Err(mut failure) => {
            core_diagnostics.append(&mut failure.diagnostics);
            return Err(emit_failure(core_diagnostics));
        }
    };
    diagnostics.append(&mut core_diagnostics);

    let TargetOptions::Osu(osu_options) = options.target else {
        diagnostics.push(target_error(
            backend.descriptor.id.clone(),
            "E_TARGET_OPTIONS",
            format!("{OSU_TARGET_NAME} requires TargetOptions::Osu"),
        ));
        return Err(emit_failure(diagnostics));
    };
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
                return Err(emit_failure(diagnostics));
            }
        };

    let audio_filename = match flattened_media_name(
        &backend.descriptor.id,
        chart.media.audio.as_ref(),
        ".media.audio",
    ) {
        Ok(value) => value,
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            return Err(emit_failure(diagnostics));
        }
    };
    let background_filename = match flattened_media_name(
        &backend.descriptor.id,
        chart.media.background.as_ref(),
        ".media.background",
    ) {
        Ok(value) => value,
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            return Err(emit_failure(diagnostics));
        }
    };

    let file = match build_file(
        &backend.descriptor.id,
        chart,
        &lowered,
        osu_options,
        audio_filename,
        background_filename,
    ) {
        Ok(file) => file,
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            return Err(emit_failure(diagnostics));
        }
    };
    sort_diagnostics(&mut diagnostics);
    Ok(LoweredOsuChart {
        file,
        output_path,
        diagnostics,
        report,
        lowered,
    })
}

fn emit_failure(mut diagnostics: Vec<Diagnostic>) -> EmitFailure {
    sort_diagnostics(&mut diagnostics);
    EmitFailure::new(diagnostics)
}

#[allow(clippy::too_many_lines, clippy::result_large_err)]
fn build_file(
    target: &TargetId,
    chart: &Chart,
    lowered: &LoweredTargetChart,
    options: bmir_target::OsuOptions,
    audio_filename: Option<String>,
    background_filename: Option<String>,
) -> Result<OsuFile, Diagnostic> {
    let mut objects = Vec::with_capacity(lowered.objects.len());
    for object in &lowered.objects {
        let (start, kind, original_start) = match &object.kind {
            LoweredObjectKind::Tap { event } => (
                integer_time(event.lowered_time),
                OsuHitObjectKind::Tap,
                event.original_time,
            ),
            LoweredObjectKind::Hold { start, end } => (
                integer_time(start.lowered_time),
                OsuHitObjectKind::Hold {
                    end_time_ms: time_i32(
                        target,
                        integer_time(end.lowered_time),
                        object_location(object.id, object.lane.get(), end.original_time),
                    )?,
                },
                start.original_time,
            ),
            LoweredObjectKind::Mine { event } => {
                return Err(target_error_at(
                    target.clone(),
                    "E_TARGET_OBJECT_KIND",
                    format!(
                        "mine {} survived shared loss-policy lowering",
                        object.id.get()
                    ),
                    object_location(object.id, object.lane.get(), event.original_time),
                    Vec::new(),
                ));
            }
        };
        let x = lane_to_x(lowered.key_count.get(), object.lane.get()).map_err(|error| {
            target_error_at(
                target.clone(),
                "E_TARGET_KEY_COUNT",
                format!("cannot map object {} to an osu column: {error}", object.id),
                object_location(object.id, object.lane.get(), original_start),
                Vec::new(),
            )
        })?;
        let start_time_ms = time_i32(
            target,
            start,
            object_location(object.id, object.lane.get(), original_start),
        )?;
        objects.push(SortedObject {
            id: object.id.get(),
            lane: object.lane.get(),
            original_start,
            object: OsuHitObject {
                x,
                start_time_ms,
                kind,
            },
        });
    }
    objects.sort_by(|left, right| {
        left.original_start
            .cmp(&right.original_start)
            .then_with(|| left.lane.cmp(&right.lane))
            .then_with(|| left.id.cmp(&right.id))
    });

    let mut timing = Vec::new();
    for point in &lowered.timing {
        timing.push(TimedLine {
            original_time: point.event.original_time,
            point: OsuTimingPoint {
                time_ms: float_time(point.event.lowered_time),
                beat_length_ms: point.tempo.value.lowered.as_f64(),
                meter: point.original.meter.get(),
                uninherited: true,
            },
        });
    }
    if let Some(scroll) = &lowered.scroll {
        for event in &scroll.effective {
            if event.target_value.kind != TargetScrollValueKind::InheritedBeatLength {
                return Err(target_error(
                    target.clone(),
                    "E_TARGET_NUMERIC_RANGE",
                    "shared osu lowering produced a non-inherited scroll value",
                ));
            }
            timing.push(TimedLine {
                original_time: event.original_time,
                point: OsuTimingPoint {
                    time_ms: float_time(event.lowered_time),
                    beat_length_ms: event.target_value.lowered.as_f64(),
                    // Inherited meter does not alter SV; use the conventional value.
                    meter: 4,
                    uninherited: false,
                },
            });
        }
    }
    timing.sort_by(|left, right| {
        left.point
            .time_ms
            .total_cmp(&right.point.time_ms)
            .then_with(|| right.point.uninherited.cmp(&left.point.uninherited))
            .then_with(|| left.original_time.cmp(&right.original_time))
    });

    let preview_time_ms = match lowered.preview_time.as_ref() {
        Some(preview) => time_i32(
            target,
            integer_time(preview.lowered_time),
            metadata_location(".media.preview_time_us", Some(preview.original_time)),
        )?,
        None => -1,
    };
    let metadata = &chart.metadata;
    Ok(OsuFile {
        general: OsuGeneral {
            audio_filename: audio_filename.unwrap_or_default(),
            preview_time_ms,
        },
        metadata: OsuMetadata {
            title: metadata.title.clone(),
            title_unicode: metadata
                .title_unicode
                .clone()
                .unwrap_or_else(|| metadata.title.clone()),
            artist: metadata.artist.clone(),
            artist_unicode: metadata
                .artist_unicode
                .clone()
                .unwrap_or_else(|| metadata.artist.clone()),
            creator: metadata.creator.clone(),
            version: metadata.difficulty.clone(),
            source: metadata.source.clone(),
            tags: metadata.tags.iter().cloned().collect::<Vec<_>>().join(" "),
        },
        difficulty: OsuDifficulty {
            key_count: lowered.key_count.get(),
            overall_difficulty_tenths: options.overall_difficulty.get(),
            hp_drain_rate_tenths: options.hp_drain_rate.get(),
        },
        background: background_filename.map(|filename| OsuBackground { filename }),
        timing_points: timing.into_iter().map(|line| line.point).collect(),
        hit_objects: objects.into_iter().map(|object| object.object).collect(),
    })
}

#[derive(Clone, Copy, Debug)]
struct SortedObject {
    id: u64,
    lane: u32,
    original_start: Time,
    object: OsuHitObject,
}

#[derive(Clone, Copy, Debug)]
struct TimedLine {
    original_time: Time,
    point: OsuTimingPoint,
}

#[allow(clippy::result_large_err)]
fn time_i32(target: &TargetId, value: i64, location: Location) -> Result<i32, Diagnostic> {
    i32::try_from(value).map_err(|_| {
        target_error_at(
            target.clone(),
            "E_TARGET_TIME_RANGE",
            format!("lowered time {value}ms does not fit osu's signed 32-bit fields"),
            location,
            Vec::new(),
        )
    })
}

fn integer_time(time: LoweredTime) -> i64 {
    time.integer()
        .expect("the osu descriptor uses integer-millisecond object fields")
}

fn float_time(time: LoweredTime) -> f64 {
    match time {
        LoweredTime::FiniteF64Milliseconds(value) => value,
        _ => panic!("the osu descriptor uses finite-f64 control fields"),
    }
}

fn object_location(id: ObjectId, lane: u32, time: Time) -> Location {
    Location::new()
        .with_object_id(id)
        .with_time(time)
        .with_lane(bmir_core::Lane(lane))
        .with_json_path(format!(".objects[id={}]", id.get()))
}

#[allow(clippy::result_large_err)]
fn flattened_media_name(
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
                "E_TARGET_NUMERIC_RANGE",
                format!("asset basename is not a legal output path: {error}"),
                metadata_location(path, None),
                Vec::new(),
            )
        })
}
