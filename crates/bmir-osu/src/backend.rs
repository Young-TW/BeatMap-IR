use std::collections::BTreeSet;

use bmir_core::features::{CountdownSpeed, Features, HitsoundFlag, SampleSet};
use bmir_core::{Chart, Diagnostic, Location, ObjectId, OutputPath, Rational, TargetId, Time};
use bmir_target::{
    ControlTimePrecision, DifficultyTenths, Emission, EmitFailure, EmitOptions, ExactRange,
    Feature, KeyCountPredicate, KeyCountRange, LoweredObjectKind, LoweredTargetChart, LoweredTime,
    Lowering, LoweringReport, NumericPrecision, ObjectKindCapability, OutputFile, ScrollCapability,
    Target, TargetBackend, TargetDescriptor, TargetOptions, TargetScrollValueKind,
    default_chart_output, feature_output_plan, flattened_asset_name, lower_control_time_f64,
    metadata_location, quantize_for, sort_diagnostics, target_error, target_error_at,
    time_us_to_ms,
};

use crate::storyboard::{self, STORYBOARD_EXTENSION};
use crate::{
    OsuBackground, OsuDifficulty, OsuExtras, OsuFile, OsuGeneral, OsuHitObject, OsuHitObjectKind,
    OsuHitSample, OsuMetadata, OsuSoundEvent, OsuTimingPoint, encode_osu_file, lane_to_x,
};

pub const OSU_TARGET_NAME: &str = "osu-mania-v14";
pub const OSU_DUAL_TARGET_NAME: &str = "osu-mania-dual-v14";
pub const OSU_BACKEND_VERSION: &str = "2";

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
        Self::with_descriptor(osu_descriptor(
            OSU_TARGET_NAME,
            KeyCountPredicate::range(1, 10),
        ))
    }
}

/// Everything `.osu` can store for a mania chart, with the value ranges which
/// osu!(lazer) applies without limiting them.
fn osu_descriptor(name: &str, key_count: KeyCountPredicate) -> TargetDescriptor {
    let mut descriptor = TargetDescriptor::v1(
        TargetId::from(name),
        TargetBackend::Osu,
        "osu",
        key_count,
        [ObjectKindCapability::Tap, ObjectKindCapability::Hold],
        ScrollCapability::Native,
        ControlTimePrecision::FiniteF64Milliseconds,
        NumericPrecision::FiniteF64,
    );
    OSU_BACKEND_VERSION.clone_into(&mut descriptor.backend_version);
    let integer = Rational::from_i128;
    descriptor.beat_length_range = Some(ExactRange {
        min: integer(6),
        max: integer(60_000),
    });
    descriptor.scroll_multiplier_range = Some(ExactRange {
        min: Rational::new(1, 100).expect("nonzero denominator"),
        max: integer(10),
    });
    descriptor.features = [
        Feature::UnicodeMetadata,
        Feature::OnlineIds,
        Feature::Difficulty,
        Feature::ScratchEdge,
        Feature::Video,
        Feature::Breaks,
        Feature::Kiai,
        Feature::OmitFirstBarline,
        Feature::LeadIn,
        Feature::Countdown,
        Feature::EpilepsyWarning,
        Feature::HitsoundFlags,
        Feature::SoundBanks,
        Feature::KeySound,
        Feature::SoundEvents,
        Feature::Bookmarks,
    ]
    .into();
    descriptor
        .known_extensions
        .insert(STORYBOARD_EXTENSION.to_owned());
    descriptor
}

impl OsuBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Two equal stages with 6 to 10 keys each. `.osu` stores only the total
    /// key count and osu!(lazer) splits every count above 10 in half.
    pub fn dual_stage() -> Self {
        let mut descriptor = osu_descriptor(
            OSU_DUAL_TARGET_NAME,
            KeyCountPredicate::EvenDualStages(KeyCountRange::new(12, 20)),
        );
        descriptor.features.insert(Feature::DualStages);
        Self::with_descriptor(descriptor)
    }

    /// Use the `.osu` lowering for a compatible game with its own limits.
    pub fn with_descriptor(descriptor: TargetDescriptor) -> Self {
        Self { descriptor }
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
            lowered,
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
        let plan = match feature_output_plan(
            self.descriptor.id.clone(),
            chart,
            &lowered.features,
            storyboard::assets(chart, &self.descriptor),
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

    let (TargetOptions::Osu(osu_options) | TargetOptions::OverKey(osu_options)) = options.target
    else {
        diagnostics.push(target_error(
            backend.descriptor.id.clone(),
            "E_TARGET_OPTIONS",
            format!("{} requires osu options", backend.descriptor.id),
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
        &backend.descriptor,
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
    descriptor: &TargetDescriptor,
    chart: &Chart,
    lowered: &LoweredTargetChart,
    options: bmir_target::OsuOptions,
    audio_filename: Option<String>,
    background_filename: Option<String>,
) -> Result<OsuFile, Diagnostic> {
    let target = &descriptor.id;
    let features = &lowered.features;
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
            LoweredObjectKind::Mine { event }
            | LoweredObjectKind::MineHold { start: event, .. } => {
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
                hitsound: 0,
                sample: OsuHitSample::default(),
            }
            .with_sound(target, features, object.id)?,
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
                effects: 0,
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
                    effects: 0,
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

    apply_effects(descriptor, features, &mut timing)?;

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
            tags: chart.tag_line(),
        },
        difficulty: OsuDifficulty {
            key_count: lowered.key_count.get(),
            overall_difficulty_tenths: options
                .overall_difficulty
                .map(DifficultyTenths::get)
                .or(features.difficulty.overall_tenths)
                .unwrap_or(DifficultyTenths::DEFAULT.get()),
            hp_drain_rate_tenths: options
                .hp_drain_rate
                .map(DifficultyTenths::get)
                .or(features.difficulty.hp_tenths)
                .unwrap_or(DifficultyTenths::DEFAULT.get()),
        },
        background: background_filename.map(|filename| OsuBackground { filename }),
        timing_points: timing.into_iter().map(|line| line.point).collect(),
        hit_objects: objects.into_iter().map(|object| object.object).collect(),
        extras: build_extras(descriptor, chart, features)?,
    })
}

impl OsuHitObject {
    #[allow(clippy::result_large_err)]
    fn with_sound(
        mut self,
        target: &TargetId,
        features: &Features,
        id: ObjectId,
    ) -> Result<Self, Diagnostic> {
        let Some(sound) = features.sounds.objects.get(&id) else {
            return Ok(self);
        };
        self.hitsound = sound
            .flags
            .iter()
            .map(|flag| match flag {
                HitsoundFlag::Normal => 1,
                HitsoundFlag::Whistle => 2,
                HitsoundFlag::Finish => 4,
                HitsoundFlag::Clap => 8,
            })
            .sum();
        let set = |set: Option<SampleSet>| match set {
            None => 0,
            Some(SampleSet::Normal) => 1,
            Some(SampleSet::Soft) => 2,
            Some(SampleSet::Drum) => 3,
        };
        if let Some(bank) = sound.bank {
            self.sample = OsuHitSample {
                normal_set: set(bank.normal),
                addition_set: set(bank.addition),
                index: bank.index,
                volume: bank.volume.unwrap_or(0),
                filename: String::new(),
            };
        }
        if let Some(play) = sound.samples.first() {
            self.sample.volume = play.volume;
            self.sample.filename = sample_filename(target, features, play.sample)?;
        }
        Ok(self)
    }
}

#[allow(clippy::result_large_err)]
fn sample_filename(
    target: &TargetId,
    features: &Features,
    sample: u32,
) -> Result<String, Diagnostic> {
    let path = format!(".features.sounds.samples[{sample}].asset");
    let asset = &features.sounds.samples[sample as usize].asset;
    flattened_media_name(target, Some(asset), &path).map(Option::unwrap_or_default)
}

/// Write kiai and barline flags. A kiai boundary without its own control point
/// gets an inherited point which repeats the current scroll velocity.
#[allow(clippy::result_large_err)]
fn apply_effects(
    descriptor: &TargetDescriptor,
    features: &Features,
    timing: &mut Vec<TimedLine>,
) -> Result<(), Diagnostic> {
    let kiai = &features.presentation.kiai;
    for at in kiai
        .iter()
        .flat_map(|interval| [interval.start, interval.end])
    {
        if timing.iter().any(|line| line.original_time == at) {
            continue;
        }
        let time_ms =
            lower_control_time_f64(at, descriptor.control_time_range).map_err(|error| {
                target_error_at(
                    descriptor.id.clone(),
                    "E_TARGET_TIME_RANGE",
                    error.to_string(),
                    metadata_location(".features.presentation.kiai", Some(at)),
                    Vec::new(),
                )
            })?;
        let index = timing.partition_point(|line| line.original_time < at);
        let beat_length_ms = match index.checked_sub(1).map(|index| timing[index].point) {
            Some(point) if !point.uninherited => point.beat_length_ms,
            _ => -100.0,
        };
        timing.insert(
            index,
            TimedLine {
                original_time: at,
                point: OsuTimingPoint {
                    time_ms,
                    beat_length_ms,
                    meter: 4,
                    uninherited: false,
                    effects: 0,
                },
            },
        );
    }
    for line in timing {
        let at = line.original_time;
        if kiai
            .iter()
            .any(|interval| interval.start <= at && at < interval.end)
        {
            line.point.effects |= 1;
        }
        if line.point.uninherited && features.presentation.barlines.contains_key(&at) {
            line.point.effects |= 8;
        }
    }
    Ok(())
}

#[allow(clippy::result_large_err)]
fn build_extras(
    descriptor: &TargetDescriptor,
    chart: &Chart,
    features: &Features,
) -> Result<OsuExtras, Diagnostic> {
    let target = &descriptor.id;
    let presentation = &features.presentation;
    let time = |at: Time, path: &str| {
        time_us_to_ms(at)
            .ok()
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| {
                target_error_at(
                    target.clone(),
                    "E_TARGET_TIME_RANGE",
                    format!("time {at} us does not fit a signed 32-bit millisecond field"),
                    metadata_location(path, Some(at)),
                    Vec::new(),
                )
            })
    };
    Ok(OsuExtras {
        lead_in_ms: presentation
            .lead_in_us
            .map(|value| {
                time(
                    Time(i64::try_from(value).unwrap_or(i64::MAX)),
                    ".features.presentation.lead_in_us",
                )
            })
            .transpose()?,
        countdown: presentation.countdown.map(|countdown| {
            let speed = match countdown.speed {
                CountdownSpeed::None => 0,
                CountdownSpeed::Normal => 1,
                CountdownSpeed::Half => 2,
                CountdownSpeed::Double => 3,
            };
            (speed, countdown.offset_beats)
        }),
        special_style: features.layout.scratch_lane.is_some(),
        epilepsy_warning: presentation.epilepsy_warning,
        bookmarks_ms: features
            .editor
            .bookmarks
            .iter()
            .map(|bookmark| time(bookmark.at, ".features.editor.bookmarks"))
            .collect::<Result<BTreeSet<_>, _>>()?
            .into_iter()
            .collect(),
        beatmap_id: features.metadata.map_id,
        beatmap_set_id: features.metadata.map_set_id,
        video: presentation
            .video
            .as_ref()
            .map(|video| {
                let path = ".features.presentation.video";
                let name = flattened_media_name(target, Some(&video.asset), path)?;
                Ok::<_, Diagnostic>((time(video.start, path)?, name.unwrap_or_default()))
            })
            .transpose()?,
        breaks_ms: presentation
            .breaks
            .iter()
            .map(|interval| {
                let path = ".features.presentation.breaks";
                Ok::<_, Diagnostic>((time(interval.start, path)?, time(interval.end, path)?))
            })
            .collect::<Result<BTreeSet<_>, _>>()?
            .into_iter()
            .collect(),
        storyboard: storyboard::lines(chart, descriptor)?,
        sound_events: {
            let mut events = features
                .sounds
                .events
                .iter()
                .map(|event| {
                    Ok::<_, Diagnostic>(OsuSoundEvent {
                        time_ms: time(event.at, ".features.sounds.events")?,
                        filename: sample_filename(target, features, event.play.sample)?,
                        volume: event.play.volume,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            events.sort_by_key(|event| event.time_ms);
            events
        },
    })
}

#[derive(Clone, Debug)]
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
                "E_TARGET_OUTPUT_PATH",
                format!("asset basename is not a legal output path: {error}"),
                metadata_location(path, None),
                Vec::new(),
            )
        })
}
