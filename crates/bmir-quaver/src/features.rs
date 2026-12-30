//! Lowering of optional v1.1 features to `.qua` fields.
#![allow(
    clippy::result_large_err,
    reason = "helpers return the shared Diagnostic directly to its final diagnostic vector"
)]

use bmir_core::features::{Features, HitsoundFlag, Rgb, ScrollTrack, SignedScrollPoint};
use bmir_core::{Chart, Diagnostic, ObjectId, Rational, Time};
use bmir_target::{
    ExactRational, LoweredTargetChart, LoweredTime, QuantizeError, TargetDescriptor,
    lower_control_time_f32, metadata_location, target_error_at, time_us_to_ms,
};

use crate::backend::flattened_media_name;
use crate::{
    Bookmark, CustomAudioSample, EditorLayer, HitObject, KeySound, QuaDocument, ScrollGroup,
    SliderVelocity, SoundEffect, TimingGroup, get_common_bpm,
};

const GLOBAL_GROUP: &str = "$Global";

fn rgb(color: Rgb) -> String {
    format!("{},{},{}", color.0, color.1, color.2)
}

/// Fields of one object which come from side tables.
pub(crate) fn object_fields(id: ObjectId, features: &Features) -> HitObject {
    let sound = features.sounds.objects.get(&id);
    HitObject {
        hit_sound: sound.filter(|sound| !sound.flags.is_empty()).map(|sound| {
            let names: Vec<_> = sound
                .flags
                .iter()
                .map(|flag| match flag {
                    HitsoundFlag::Normal => "Normal",
                    HitsoundFlag::Whistle => "Whistle",
                    HitsoundFlag::Finish => "Finish",
                    HitsoundFlag::Clap => "Clap",
                })
                .collect();
            names.join(", ")
        }),
        key_sounds: sound.map_or_else(Vec::new, |sound| {
            sound
                .samples
                .iter()
                .map(|play| KeySound {
                    sample: play.sample + 1,
                    volume: play.volume,
                })
                .collect()
        }),
        // Quaver layer 0 is the implicit default layer.
        editor_layer: features
            .editor
            .object_layers
            .get(&id)
            .map_or(0, |layer| layer + 1),
        timing_group: features
            .scroll
            .as_ref()
            .and_then(|scroll| scroll.object_groups.get(&id).cloned()),
        ..HitObject::default()
    }
}

struct Context<'a> {
    descriptor: &'a TargetDescriptor,
}

impl Context<'_> {
    fn error(
        &self,
        code: &'static str,
        path: &str,
        at: Option<Time>,
        message: String,
    ) -> Diagnostic {
        target_error_at(
            self.descriptor.id.clone(),
            code,
            message,
            metadata_location(path, at),
            Vec::new(),
        )
    }

    fn control_time(&self, at: Time, path: &str) -> Result<f32, Diagnostic> {
        lower_control_time_f32(at, self.descriptor.control_time_range).map_err(
            |error: QuantizeError| {
                self.error("E_TARGET_TIME_RANGE", path, Some(at), error.to_string())
            },
        )
    }

    fn integer_time(&self, at: Time, path: &str) -> Result<i32, Diagnostic> {
        time_us_to_ms(at)
            .ok()
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| {
                self.error(
                    "E_TARGET_TIME_RANGE",
                    path,
                    Some(at),
                    format!("time {at} us does not fit a signed 32-bit millisecond field"),
                )
            })
    }

    /// Lower one track. `scale` converts the BMIR reference speed to the base
    /// speed Quaver derives from the common BPM.
    fn points(
        &self,
        points: &[SignedScrollPoint],
        scale: Option<(Rational, Rational)>,
        path: &str,
    ) -> Result<Vec<SliderVelocity>, Diagnostic> {
        let mut sorted = points.to_vec();
        sorted.sort_by_key(|point| point.at);
        let mut output: Vec<SliderVelocity> = Vec::with_capacity(sorted.len());
        for point in sorted {
            let start_time = self.control_time(point.at, path)?;
            if output
                .last()
                .is_some_and(|previous| previous.start_time >= start_time)
            {
                return Err(self.error(
                    "E_TARGET_TIME_COLLISION",
                    path,
                    Some(point.at),
                    "originally distinct scroll points collide after target lowering".to_owned(),
                ));
            }
            output.push(SliderVelocity {
                start_time,
                multiplier: self.multiplier(point.multiplier, scale, path)?,
            });
        }
        Ok(output)
    }

    fn multiplier(
        &self,
        value: Rational,
        scale: Option<(Rational, Rational)>,
        path: &str,
    ) -> Result<f32, Diagnostic> {
        let mut exact = ExactRational::from_core(&value);
        if let Some((common, reference)) = scale {
            exact = ExactRational::mul_div(
                &exact,
                &ExactRational::from_core(&common),
                &ExactRational::from_core(&reference),
            )
            .map_err(|error| self.error("E_TARGET_NUMERIC_RANGE", path, None, error.to_string()))?;
        }
        let lowered = exact.to_f32();
        if lowered.is_finite() && (lowered != 0.0 || value.is_zero()) {
            Ok(lowered)
        } else {
            Err(self.error(
                "E_TARGET_NUMERIC_RANGE",
                path,
                None,
                format!("scroll multiplier {value} does not fit a finite f32"),
            ))
        }
    }

    fn group(
        &self,
        track: &ScrollTrack,
        color: Option<Rgb>,
        scale: Option<(Rational, Rational)>,
        path: &str,
    ) -> Result<TimingGroup, Diagnostic> {
        Ok(TimingGroup::ScrollGroup(ScrollGroup {
            initial_scroll_velocity: self.multiplier(track.initial_multiplier, scale, path)?,
            scroll_velocities: self.points(&track.points, scale, path)?,
            scroll_speed_factors: self.points(&track.speed_factors, None, path)?,
            color_rgb: color.map(rgb),
        }))
    }
}

pub(crate) fn apply(
    document: &mut QuaDocument,
    chart: &Chart,
    lowered: &LoweredTargetChart,
    descriptor: &TargetDescriptor,
) -> Result<(), Diagnostic> {
    let features = &lowered.features;
    let context = Context { descriptor };
    let target = &descriptor.id;
    let metadata = &features.metadata;
    document.genre.clone_from(&metadata.genre);
    document.description.clone_from(&metadata.description);
    document.map_id = metadata.map_id;
    document.map_set_id = metadata.map_set_id;
    document.banner_file = flattened_media_name(
        target,
        features.presentation.banner.as_ref(),
        ".features.presentation.banner",
    )?;

    for (index, sample) in features.sounds.samples.iter().enumerate() {
        let path = format!(".features.sounds.samples[{index}].asset");
        document.custom_audio_samples.push(CustomAudioSample {
            path: flattened_media_name(target, Some(&sample.asset), &path)?.unwrap_or_default(),
            unaffected_by_rate: sample.unaffected_by_rate,
        });
    }
    for event in &features.sounds.events {
        document.sound_effects.push(SoundEffect {
            start_time: context.control_time(event.at, ".features.sounds.events")?,
            sample: event.play.sample + 1,
            volume: event.play.volume,
        });
    }
    document
        .sound_effects
        .sort_by(|left, right| left.start_time.total_cmp(&right.start_time));

    for layer in &features.editor.layers {
        document.editor_layers.push(EditorLayer {
            name: layer.name.clone(),
            hidden: layer.hidden,
            color_rgb: layer.color.map(rgb),
        });
    }
    for bookmark in &features.editor.bookmarks {
        document.bookmarks.push(Bookmark {
            start_time: context.integer_time(bookmark.at, ".features.editor.bookmarks")?,
            note: bookmark.note.clone(),
            color_rgb: bookmark.color.map(rgb),
        });
    }
    document
        .bookmarks
        .sort_by_key(|bookmark| bookmark.start_time);

    let common = common_beat_length(document, chart, lowered);
    if let Some(scroll) = lowered
        .scroll
        .as_ref()
        .filter(|scroll| scroll.points.is_empty() && lowered.timing.len() > 1)
    {
        // Constant speed across tempo changes is exact in this mode, while BPM
        // compensation would leave f32 noise at every timing point.
        document.bpm_does_not_affect_scroll_velocity = true;
        document.initial_scroll_velocity = context.multiplier(
            scroll.initial_multiplier.get(),
            Some((common, scroll.reference_beat_length_us.get())),
            ".scroll.initial_multiplier",
        )?;
        document.slider_velocities.clear();
        return Ok(());
    }
    let Some(scroll) = &features.scroll else {
        return Ok(());
    };
    let scale = Some((common, *scroll.reference_beat_length.as_rational()));
    let path = ".features.scroll.default";
    document.bpm_does_not_affect_scroll_velocity = true;
    document.initial_scroll_velocity =
        context.multiplier(scroll.default.initial_multiplier, scale, path)?;
    document.slider_velocities = context.points(&scroll.default.points, scale, path)?;
    document.scroll_speed_factors = context.points(&scroll.default.speed_factors, None, path)?;
    if let Some(global) = &scroll.global {
        let TimingGroup::ScrollGroup(mut group) =
            context.group(global, None, scale, ".features.scroll.global")?;
        group.initial_scroll_velocity = 1.0;
        document
            .timing_groups
            .insert(GLOBAL_GROUP.to_owned(), TimingGroup::ScrollGroup(group));
    }
    for (name, group) in &scroll.groups {
        document.timing_groups.insert(
            name.clone(),
            context.group(
                &group.track,
                group.color,
                scale,
                &format!(".features.scroll.groups.{name}"),
            )?,
        );
    }
    Ok(())
}

/// Exact beat length of the timing point whose BPM Quaver uses as its base.
fn common_beat_length(
    document: &QuaDocument,
    chart: &Chart,
    lowered: &LoweredTargetChart,
) -> Rational {
    let common = get_common_bpm(document);
    document
        .timing_points
        .iter()
        .find(|point| point.bpm.to_bits() == common.to_bits())
        .and_then(|point| {
            lowered.timing.iter().find(|candidate| {
                candidate.event.lowered_time == LoweredTime::FiniteF32Milliseconds(point.start_time)
            })
        })
        .map_or_else(
            || *chart.timing[0].beat_length.as_rational(),
            |point| *point.original.beat_length.as_rational(),
        )
}
