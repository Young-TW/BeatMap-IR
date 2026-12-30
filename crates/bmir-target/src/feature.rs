use std::collections::BTreeMap;

use bmir_core::features::{BarlineMode, CountdownSpeed, Features, ObjectSound};
use bmir_core::{Chart, ObjectId};

use crate::{Location, LossCategory, LossRecord, TargetDescriptor, metadata_location};

/// One optional chart feature which a target may be able to retain.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Feature {
    /// Separate Unicode title and artist fields.
    UnicodeMetadata,
    /// Song genre.
    Genre,
    /// Free-form map description.
    Description,
    /// Online map and map-set identifiers.
    OnlineIds,
    /// Overall difficulty and HP values.
    Difficulty,
    /// Two equally sized stages.
    DualStages,
    /// A scratch lane at the right edge which the target stores as an extra key.
    ScratchLast,
    /// A special lane at either edge, stored only as a layout hint.
    ScratchEdge,
    /// Map-set banner image.
    Banner,
    /// Background video.
    Video,
    /// Break periods.
    Breaks,
    /// Kiai (highlight) periods.
    Kiai,
    /// Omit only the first barline of a timing section.
    OmitFirstBarline,
    /// Hide every barline of a timing section.
    HideBarlines,
    /// Silence before the audio starts.
    LeadIn,
    /// Countdown settings.
    Countdown,
    /// Flashing-light warning.
    EpilepsyWarning,
    /// Normal/whistle/finish/clap flags.
    HitsoundFlags,
    /// Named sample banks with index and volume.
    SoundBanks,
    /// One custom sample per object.
    KeySound,
    /// More than one custom sample per object.
    MultipleKeySounds,
    /// Samples which ignore the playback rate.
    RateIndependentSamples,
    /// Sounds at fixed times.
    SoundEvents,
    /// Editor bookmark times.
    Bookmarks,
    /// Editor bookmark notes and colors.
    BookmarkDetails,
    /// Editor layers.
    EditorLayers,
    /// Zero and negative scroll multipliers.
    SignedScroll,
    /// Interpolated scroll speed factors.
    SpeedFactors,
    /// Per-object and global scroll groups.
    ScrollGroups,
}

struct Losses(BTreeMap<LossCategory, LossRecord>);

impl Losses {
    fn add(&mut self, category: LossCategory, id: Option<ObjectId>, location: Location) {
        let record = self.0.entry(category).or_insert_with(|| LossRecord {
            category,
            object_ids: Vec::new(),
            locations: Vec::new(),
        });
        record.object_ids.extend(id);
        record.locations.push(location);
    }

    fn at(&mut self, category: LossCategory, path: &str) {
        self.add(category, None, metadata_location(path, None));
    }

    fn object(&mut self, category: LossCategory, id: ObjectId, path: String) {
        let mut location = metadata_location(path, None);
        location.object_id = Some(id);
        self.add(category, Some(id), location);
    }
}

/// Split the optional features of `chart` into the part retained by the target
/// and an audit record of everything else. Scroll is handled by the lowering
/// pass because dropping it needs permission.
pub(crate) fn retain_features(
    descriptor: &TargetDescriptor,
    chart: &Chart,
) -> (Features, Vec<LossRecord>) {
    let mut features = chart.features.clone();
    features.scroll = None;
    let mut losses = Losses(BTreeMap::new());
    let has = |feature| descriptor.features.contains(&feature);

    metadata(&has, chart, &mut features, &mut losses);
    layout(&has, chart, &mut features, &mut losses);
    presentation(&has, &mut features, &mut losses);
    sounds(&has, &mut features, &mut losses);
    editor(&has, &mut features, &mut losses);

    let known = |key: &str| descriptor.known_extensions.contains(key);
    for key in chart.extensions.keys() {
        if !known(key.as_str()) {
            losses.at(
                LossCategory::DropExtensions,
                &format!(".extensions[\"{key}\"]"),
            );
        }
    }
    for object in &chart.objects {
        for key in object.extensions.keys() {
            if !known(key.as_str()) {
                losses.object(
                    LossCategory::DropExtensions,
                    object.id,
                    format!(".objects[id={}].extensions[\"{key}\"]", object.id),
                );
            }
        }
    }
    (features, losses.0.into_values().collect())
}

fn metadata(
    has: &impl Fn(Feature) -> bool,
    chart: &Chart,
    features: &mut Features,
    losses: &mut Losses,
) {
    if !has(Feature::UnicodeMetadata) {
        for (name, unicode, plain) in [
            (
                "title_unicode",
                &chart.metadata.title_unicode,
                &chart.metadata.title,
            ),
            (
                "artist_unicode",
                &chart.metadata.artist_unicode,
                &chart.metadata.artist,
            ),
        ] {
            if unicode.as_ref().is_some_and(|unicode| unicode != plain) {
                losses.at(
                    LossCategory::DropUnicodeMetadata,
                    &format!(".metadata.{name}"),
                );
            }
        }
    }
    let extra = &mut features.metadata;
    let mut drop = |name: &str| {
        losses.at(
            LossCategory::DropMetadata,
            &format!(".features.metadata.{name}"),
        );
    };
    if !has(Feature::Genre) && extra.genre.take().is_some() {
        drop("genre");
    }
    if !has(Feature::Description) && extra.description.take().is_some() {
        drop("description");
    }
    if !has(Feature::OnlineIds) {
        if extra.map_id.take().is_some() {
            drop("map_id");
        }
        if extra.map_set_id.take().is_some() {
            drop("map_set_id");
        }
    }
    let difficulty = &mut features.difficulty;
    if !has(Feature::Difficulty) && *difficulty != bmir_core::features::Difficulty::default() {
        *difficulty = bmir_core::features::Difficulty::default();
        losses.at(LossCategory::DropDifficulty, ".features.difficulty");
    }
}

fn layout(
    has: &impl Fn(Feature) -> bool,
    chart: &Chart,
    features: &mut Features,
    losses: &mut Losses,
) {
    let layout = &mut features.layout;
    let dual = matches!(layout.stages.as_slice(), [left, right] if left == right);
    if layout.stages.len() > 1 && !(dual && has(Feature::DualStages)) {
        layout.stages.clear();
        losses.at(LossCategory::DropLayout, ".features.layout.stages");
    }
    if let Some(lane) = layout.scratch_lane {
        let last = lane.get() + 1 == chart.key_count.get();
        let kept = (last && has(Feature::ScratchLast))
            || ((last || lane.get() == 0) && has(Feature::ScratchEdge));
        if !kept {
            layout.scratch_lane = None;
            losses.at(LossCategory::DropLayout, ".features.layout.scratch_lane");
        }
    }
}

fn presentation(has: &impl Fn(Feature) -> bool, features: &mut Features, losses: &mut Losses) {
    let presentation = &mut features.presentation;
    let mut drop = |name: &str| {
        losses.at(
            LossCategory::DropPresentation,
            &format!(".features.presentation.{name}"),
        );
    };
    if !has(Feature::Banner) && presentation.banner.take().is_some() {
        drop("banner");
    }
    if !has(Feature::Video) && presentation.video.take().is_some() {
        drop("video");
    }
    if !has(Feature::Breaks) && !std::mem::take(&mut presentation.breaks).is_empty() {
        drop("breaks");
    }
    if !has(Feature::Kiai) && !std::mem::take(&mut presentation.kiai).is_empty() {
        drop("kiai");
    }
    presentation.barlines.retain(|at, mode| {
        let kept = has(match mode {
            BarlineMode::OmitFirst => Feature::OmitFirstBarline,
            BarlineMode::HideAll => Feature::HideBarlines,
        });
        if !kept {
            drop(&format!("barlines[at_us={at}]"));
        }
        kept
    });
    if !has(Feature::LeadIn) && presentation.lead_in_us.take().is_some() {
        drop("lead_in_us");
    }
    // A game without countdowns already behaves like `None`.
    if !has(Feature::Countdown)
        && presentation
            .countdown
            .take()
            .is_some_and(|countdown| countdown.speed != CountdownSpeed::None)
    {
        drop("countdown");
    }
    if !has(Feature::EpilepsyWarning) && std::mem::take(&mut presentation.epilepsy_warning) {
        drop("epilepsy_warning");
    }
}

fn sounds(has: &impl Fn(Feature) -> bool, features: &mut Features, losses: &mut Losses) {
    let sounds = &mut features.sounds;
    sounds.objects.retain(|id, sound| {
        let mut drop = |name: &str| {
            losses.object(
                LossCategory::DropSounds,
                *id,
                format!(".features.sounds.objects.{id}.{name}"),
            );
        };
        if !has(Feature::HitsoundFlags) && !std::mem::take(&mut sound.flags).is_empty() {
            drop("flags");
        }
        if !has(Feature::SoundBanks) && sound.bank.take().is_some() {
            drop("bank");
        }
        let limit = if has(Feature::MultipleKeySounds) {
            usize::MAX
        } else {
            usize::from(has(Feature::KeySound))
        };
        if sound.samples.len() > limit {
            sound.samples.truncate(limit);
            drop("samples");
        }
        *sound != ObjectSound::default()
    });
    if !has(Feature::SoundEvents) && !std::mem::take(&mut sounds.events).is_empty() {
        losses.at(LossCategory::DropSounds, ".features.sounds.events");
    }
    if !has(Feature::SoundBanks) && !std::mem::take(&mut sounds.bank_files).is_empty() {
        losses.at(LossCategory::DropSounds, ".features.sounds.bank_files");
    }
    if !has(Feature::KeySound) && !has(Feature::SoundEvents) {
        if !std::mem::take(&mut sounds.samples).is_empty() {
            losses.at(LossCategory::DropSounds, ".features.sounds.samples");
        }
    } else if !has(Feature::RateIndependentSamples) {
        for (index, sample) in sounds.samples.iter_mut().enumerate() {
            if std::mem::take(&mut sample.unaffected_by_rate) {
                losses.at(
                    LossCategory::DropSounds,
                    &format!(".features.sounds.samples[{index}].unaffected_by_rate"),
                );
            }
        }
    }
}

fn editor(has: &impl Fn(Feature) -> bool, features: &mut Features, losses: &mut Losses) {
    let editor = &mut features.editor;
    if !has(Feature::Bookmarks) {
        if !std::mem::take(&mut editor.bookmarks).is_empty() {
            losses.at(LossCategory::DropEditor, ".features.editor.bookmarks");
        }
    } else if !has(Feature::BookmarkDetails) {
        for (index, bookmark) in editor.bookmarks.iter_mut().enumerate() {
            if bookmark.note.take().is_some() | bookmark.color.take().is_some() {
                losses.at(
                    LossCategory::DropEditor,
                    &format!(".features.editor.bookmarks[{index}]"),
                );
            }
        }
    }
    if !has(Feature::EditorLayers) {
        editor.object_layers.clear();
        if !std::mem::take(&mut editor.layers).is_empty() {
            losses.at(LossCategory::DropEditor, ".features.editor.layers");
        }
    }
}
