//! Semantic validation of the optional v1.1 features.

use crate::features::{AdvancedScroll, Interval, SampleUse, ScrollTrack, Sounds};
use crate::validation::{validate_asset, validate_metadata_text};
use crate::{
    Chart, Diagnostic, DiagnosticSource, FormatVersion, Location, ObjectId, ObjectKind, Rational,
    Time, codes,
};
use std::collections::BTreeSet;

struct Issues<'a>(&'a mut Vec<Diagnostic>);

impl Issues<'_> {
    fn push(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.0.push(
            Diagnostic::error(DiagnosticSource::Core, codes::E_BMIR_FEATURE, message)
                .with_location(Location::new().with_json_path(path)),
        );
    }

    fn objects<'b>(
        &mut self,
        path: &str,
        used: impl IntoIterator<Item = &'b ObjectId>,
        known: &BTreeSet<ObjectId>,
    ) {
        for id in used {
            if !known.contains(id) {
                self.push(
                    format!("{path}.{id}"),
                    format!("object {id} does not exist"),
                );
            }
        }
    }

    fn intervals(&mut self, path: &str, intervals: &[Interval]) {
        let mut sorted = intervals.to_vec();
        sorted.sort_unstable();
        for interval in &sorted {
            if interval.end <= interval.start {
                self.push(path, format!("interval at {} is empty", interval.start));
            }
        }
        for pair in sorted.windows(2) {
            if pair[1].start < pair[0].end {
                self.push(path, format!("intervals overlap at {}", pair[1].start));
            }
        }
    }

    fn unique_times(&mut self, path: &str, times: impl IntoIterator<Item = Time>) {
        let mut seen = BTreeSet::new();
        for time in times {
            if !seen.insert(time) {
                self.push(path, format!("more than one entry at {time}"));
            }
        }
    }
}

pub(crate) fn validate_features(chart: &Chart, diagnostics: &mut Vec<Diagnostic>) {
    let features = &chart.features;
    let uses_v1_1 = !features.is_empty()
        || chart
            .objects
            .iter()
            .any(|object| matches!(object.kind, ObjectKind::MineHold { .. }));
    if uses_v1_1 && chart.version == FormatVersion::V1_0 {
        diagnostics.push(
            Diagnostic::error(
                DiagnosticSource::Core,
                codes::E_BMIR_VERSION,
                "features and mine_hold objects require BMIR version 1.1",
            )
            .with_location(Location::new().with_json_path("$.version")),
        );
    }
    if features.is_empty() {
        return;
    }

    for (asset, path) in features.assets() {
        validate_asset(asset, &path, diagnostics);
    }
    if let Some(genre) = &features.metadata.genre {
        validate_metadata_text("$.features.metadata.genre", genre, diagnostics);
    }
    if let Some(description) = &features.metadata.description {
        validate_metadata_text(
            "$.features.metadata.description",
            &description.replace('\n', ""),
            diagnostics,
        );
    }
    for (index, layer) in features.editor.layers.iter().enumerate() {
        validate_metadata_text(
            &format!("$.features.editor.layers[{index}].name"),
            &layer.name,
            diagnostics,
        );
    }
    for note in features
        .editor
        .bookmarks
        .iter()
        .filter_map(|bookmark| bookmark.note.as_ref())
    {
        validate_metadata_text("$.features.editor.bookmarks", note, diagnostics);
    }

    if let Some(text) = &features.metadata.tag_text {
        let path = "$.features.metadata.tag_text";
        validate_metadata_text(path, text, diagnostics);
        let words: BTreeSet<_> = text.split_whitespace().collect();
        if words != chart.metadata.tags.iter().map(String::as_str).collect() {
            Issues(diagnostics).push(path, "the text must contain exactly the words in tags");
        }
    }

    let ids: BTreeSet<_> = chart.objects.iter().map(|object| object.id).collect();
    let mut issues = Issues(diagnostics);
    for (name, value) in [
        ("overall_tenths", features.difficulty.overall_tenths),
        ("hp_tenths", features.difficulty.hp_tenths),
    ] {
        if value.is_some_and(|value| value > 100) {
            issues.push(
                format!("$.features.difficulty.{name}"),
                "difficulty must be 0..=100 tenths",
            );
        }
    }
    validate_layout(chart, &mut issues);
    validate_presentation(chart, &mut issues);
    validate_sounds(&features.sounds, &ids, &mut issues);
    if let Some(scroll) = &features.scroll {
        if chart.scroll.is_some() {
            issues.push(
                "$.features.scroll",
                "features.scroll and scroll are mutually exclusive",
            );
        }
        validate_scroll(scroll, &ids, &mut issues);
    }
    let editor = &features.editor;
    issues.objects(
        "$.features.editor.object_layers",
        editor.object_layers.keys(),
        &ids,
    );
    for (id, layer) in &editor.object_layers {
        if *layer as usize >= editor.layers.len() {
            issues.push(
                format!("$.features.editor.object_layers.{id}"),
                format!("editor layer {layer} does not exist"),
            );
        }
    }
}

fn validate_layout(chart: &Chart, issues: &mut Issues<'_>) {
    let layout = &chart.features.layout;
    let total: u64 = layout
        .stages
        .iter()
        .map(|stage| u64::from(stage.get()))
        .sum();
    if !layout.stages.is_empty() && total != u64::from(chart.key_count.get()) {
        issues.push(
            "$.features.layout.stages",
            format!(
                "stage sizes add up to {total}, but the chart has {} keys",
                chart.key_count
            ),
        );
    }
    if layout
        .scratch_lane
        .is_some_and(|lane| lane.get() >= chart.key_count.get())
    {
        issues.push(
            "$.features.layout.scratch_lane",
            "scratch lane is outside the chart key count",
        );
    }
}

fn validate_presentation(chart: &Chart, issues: &mut Issues<'_>) {
    let presentation = &chart.features.presentation;
    issues.intervals("$.features.presentation.breaks", &presentation.breaks);
    issues.intervals("$.features.presentation.kiai", &presentation.kiai);
    for at in presentation.barlines.keys() {
        if !chart.timing.iter().any(|point| point.at == *at) {
            issues.push(
                "$.features.presentation.barlines",
                format!("no timing point exists at {at}"),
            );
        }
    }
}

fn validate_sounds(sounds: &Sounds, ids: &BTreeSet<ObjectId>, issues: &mut Issues<'_>) {
    issues.objects("$.features.sounds.objects", sounds.objects.keys(), ids);
    let mut check = |path: String, play: SampleUse| {
        if play.sample as usize >= sounds.samples.len() {
            issues.push(
                path.clone(),
                format!("sample {} does not exist", play.sample),
            );
        }
        if !(1..=100).contains(&play.volume) {
            issues.push(path, "volume must be 1..=100");
        }
    };
    for (id, sound) in &sounds.objects {
        for (index, play) in sound.samples.iter().enumerate() {
            check(
                format!("$.features.sounds.objects.{id}.samples[{index}]"),
                *play,
            );
        }
    }
    for event in &sounds.events {
        check("$.features.sounds.events".to_owned(), event.play);
    }
    for (id, sound) in &sounds.objects {
        if sound
            .bank
            .and_then(|bank| bank.volume)
            .is_some_and(|volume| !(1..=100).contains(&volume))
        {
            issues.push(
                format!("$.features.sounds.objects.{id}.bank.volume"),
                "volume must be 1..=100",
            );
        }
    }
}

fn validate_scroll(scroll: &AdvancedScroll, ids: &BTreeSet<ObjectId>, issues: &mut Issues<'_>) {
    let mut check = |path: &str, track: &ScrollTrack| {
        issues.unique_times(
            &format!("{path}.points"),
            track.points.iter().map(|point| point.at),
        );
        issues.unique_times(
            &format!("{path}.speed_factors"),
            track.speed_factors.iter().map(|point| point.at),
        );
    };
    check("$.features.scroll.default", &scroll.default);
    if let Some(global) = &scroll.global {
        check("$.features.scroll.global", global);
    }
    for (name, group) in &scroll.groups {
        check(&format!("$.features.scroll.groups.{name}"), &group.track);
    }
    if scroll
        .global
        .as_ref()
        .is_some_and(|global| global.initial_multiplier != Rational::one())
    {
        issues.push(
            "$.features.scroll.global.initial_multiplier",
            "the initial multiplier of the global track has no effect and must be 1",
        );
    }
    for name in scroll.groups.keys() {
        if name.is_empty() || name.starts_with('$') || name.chars().any(char::is_control) {
            issues.push(
                "$.features.scroll.groups",
                format!("invalid scroll group name {name:?}"),
            );
        }
    }
    issues.objects(
        "$.features.scroll.object_groups",
        scroll.object_groups.keys(),
        ids,
    );
    for (id, name) in &scroll.object_groups {
        if !scroll.groups.contains_key(name) {
            issues.push(
                format!("$.features.scroll.object_groups.{id}"),
                format!("scroll group {name:?} does not exist"),
            );
        }
    }
}
