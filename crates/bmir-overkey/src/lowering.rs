use bmir_core::{Chart, Diagnostic, Location, ObjectId, TargetId, Time};
use bmir_osu::{
    OsuBackground, OsuDifficulty, OsuFile, OsuGeneral, OsuHitObject, OsuHitObjectKind, OsuMetadata,
    OsuTimingPoint, encode_osu_file, lane_to_x,
};
use bmir_target::{
    Emission, EmitFailure, EmitOptions, LoweredObjectKind, LoweredTargetChart, LoweredTime,
    Lowering, OsuOptions, OutputFile, TargetDescriptor, TargetOptions, default_chart_output,
    flattened_asset_name, media_output_plan, metadata_location, output_location, quantize_for,
    sort_diagnostics, target_error, target_error_at,
};

/// Adapt the shared loss-aware target view to `bmir-osu`'s pure v14 model.
/// The default `OsuBackend` is deliberately never called for `OverKey`: its
/// 1–10K and native-scroll policy do not apply to this stricter profile.
pub(crate) fn emit(
    descriptor: &TargetDescriptor,
    chart: &Chart,
    options: &EmitOptions,
) -> Result<Emission, EmitFailure> {
    let target = &descriptor.id;
    let validation = chart.validate();
    let has_core_errors = validation.has_errors();
    let mut core_diagnostics = validation.diagnostics;
    if has_core_errors {
        return Err(EmitFailure::new(core_diagnostics));
    }

    let TargetOptions::OverKey(osu_options) = options.target else {
        core_diagnostics.extend(options.check_target(descriptor));
        return Err(EmitFailure::new(core_diagnostics));
    };

    let Lowering {
        chart: lowered,
        mut diagnostics,
        report,
    } = match quantize_for(descriptor, chart, options) {
        Ok(lowering) => lowering,
        Err(mut failure) => {
            core_diagnostics.append(&mut failure.diagnostics);
            return Err(EmitFailure::new(core_diagnostics));
        }
    };
    diagnostics.append(&mut core_diagnostics);

    let output_path = match default_chart_output(chart, descriptor, options.chart_stem.as_deref()) {
        Ok(path) => path,
        Err(error) => {
            diagnostics.push(target_error_at(
                target.clone(),
                "E_TARGET_OPTIONS",
                format!("invalid chart stem/output filename: {error}"),
                metadata_location(".chart_stem", None),
                Vec::new(),
            ));
            return Err(EmitFailure::new(diagnostics));
        }
    };

    let audio_filename =
        match flattened_media_name(target, chart.media.audio.as_ref(), ".media.audio") {
            Ok(value) => value,
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                return Err(EmitFailure::new(diagnostics));
            }
        };
    let background_filename =
        match flattened_media_name(target, chart.media.background.as_ref(), ".media.background") {
            Ok(value) => value,
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                return Err(EmitFailure::new(diagnostics));
            }
        };

    let mut file = match build_file(
        target,
        &lowered,
        osu_options,
        audio_filename,
        background_filename,
    ) {
        Ok(file) => file,
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            return Err(EmitFailure::new(diagnostics));
        }
    };
    apply_metadata(&mut file, &chart.metadata);
    let bytes = match encode_osu_file(&file) {
        Ok(bytes) => bytes,
        Err(error) => {
            diagnostics.push(target_error_at(
                target.clone(),
                "E_TARGET_NUMERIC_RANGE",
                format!("validated OverKey osu model could not be encoded: {error}"),
                output_location(output_path, None),
                Vec::new(),
            ));
            return Err(EmitFailure::new(diagnostics));
        }
    };

    sort_diagnostics(&mut diagnostics);
    let plan = media_output_plan(
        target.clone(),
        chart,
        vec![OutputFile {
            path: output_path,
            bytes,
        }],
    )?;
    Ok(plan.emission(diagnostics, report))
}

/// Convert the already validated shared view into osu primitives. No times,
/// tempo values, losses, collisions, or output filenames are recomputed here.
// The shared diagnostic is intentionally passed by value into `EmitFailure`.
#[allow(clippy::result_large_err)]
fn build_file(
    target: &TargetId,
    lowered: &LoweredTargetChart,
    options: OsuOptions,
    audio_filename: Option<String>,
    background_filename: Option<String>,
) -> Result<OsuFile, Diagnostic> {
    if lowered.scroll.is_some() {
        return Err(target_error(
            target.clone(),
            "E_TARGET_SCROLL",
            "an explicit ScrollMap survived OverKey shared loss-policy lowering",
        ));
    }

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
                    end_time_ms: integer_time(end.lowered_time),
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
                    object_location(object.id, object, event.original_time),
                    Vec::new(),
                ));
            }
        };
        let x = lane_to_x(lowered.key_count.get(), object.lane.get()).map_err(|error| {
            target_error_at(
                target.clone(),
                "E_TARGET_KEY_COUNT",
                format!(
                    "cannot map object {} to an OverKey column: {error}",
                    object.id
                ),
                object_location(object.id, object, original_start),
                Vec::new(),
            )
        })?;
        objects.push(SortedObject {
            id: object.id.get(),
            lane: object.lane.get(),
            original_start,
            object: OsuHitObject {
                x,
                start_time_ms: start,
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

    let timing = build_timing(lowered);

    let chart = OsuFile {
        general: OsuGeneral {
            audio_filename: audio_filename.unwrap_or_default(),
            preview_time_ms: lowered
                .preview_time
                .as_ref()
                .map_or(-1, |preview| integer_time(preview.lowered_time)),
        },
        metadata: OsuMetadata::default(),
        difficulty: OsuDifficulty {
            key_count: lowered.key_count.get(),
            overall_difficulty_tenths: options.overall_difficulty.get(),
            hp_drain_rate_tenths: options.hp_drain_rate.get(),
        },
        background: background_filename.map(|filename| OsuBackground { filename }),
        timing_points: timing,
        hit_objects: objects.into_iter().map(|object| object.object).collect(),
    };
    Ok(chart)
}

fn build_timing(lowered: &LoweredTargetChart) -> Vec<OsuTimingPoint> {
    let mut timing = Vec::with_capacity(lowered.timing.len());
    for point in &lowered.timing {
        timing.push(TimedLine {
            original_time: point.event.original_time,
            point: OsuTimingPoint {
                time_ms: point.event.lowered_time.as_f64(),
                beat_length_ms: point.tempo.value.lowered.as_f64(),
                meter: point.original.meter.get(),
                uninherited: true,
            },
        });
    }
    timing.sort_by(|left, right| {
        left.point
            .time_ms
            .total_cmp(&right.point.time_ms)
            .then_with(|| left.original_time.cmp(&right.original_time))
    });
    timing.into_iter().map(|line| line.point).collect()
}

/// Fill metadata separately so this adapter's numeric conversion function does
/// not need to clone the source chart or accidentally apply target policy.
fn apply_metadata(file: &mut OsuFile, source: &bmir_core::Metadata) {
    file.metadata = OsuMetadata {
        title: source.title.clone(),
        title_unicode: source
            .title_unicode
            .clone()
            .unwrap_or_else(|| source.title.clone()),
        artist: source.artist.clone(),
        artist_unicode: source
            .artist_unicode
            .clone()
            .unwrap_or_else(|| source.artist.clone()),
        creator: source.creator.clone(),
        version: source.difficulty.clone(),
        source: source.source.clone(),
        tags: source.tags.iter().cloned().collect::<Vec<_>>().join(" "),
    };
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

fn integer_time(time: LoweredTime) -> i32 {
    let integer = time
        .integer()
        .expect("the OverKey descriptor uses integer-millisecond object fields");
    i32::try_from(integer).expect("shared OverKey object-time lowering enforces the i32 range")
}

fn object_location(id: ObjectId, object: &bmir_target::LoweredObject, time: Time) -> Location {
    Location::new()
        .with_object_id(id)
        .with_time(time)
        .with_lane(object.lane)
        .with_json_path(format!(".objects[id={}]", id.get()))
}

// The shared diagnostic is intentionally passed by value into `EmitFailure`.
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
