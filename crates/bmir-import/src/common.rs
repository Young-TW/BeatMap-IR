use std::collections::BTreeMap;
use std::num::NonZeroU16;

use bmir_core::features::{AdvancedScroll, Interval, ScrollTrack, SignedScrollPoint};
use bmir_core::{
    AssetRef, Chart, Diagnostic, DiagnosticSource, Location, ObjectKind, PositiveRational,
    Rational, Time, TimingPoint, sort_diagnostics,
};
use bmir_target::ExactRational;

use crate::{FindFile, Import, ImportFailure, ImportOptions};

/// Collects warnings, counting repeated ones instead of listing each.
#[derive(Default)]
pub(crate) struct Warnings(BTreeMap<(&'static str, String), usize>);

impl Warnings {
    pub fn add(&mut self, code: &'static str, message: impl Into<String>) {
        *self.0.entry((code, message.into())).or_default() += 1;
    }

    fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.0
            .into_iter()
            .map(|((code, message), count)| {
                let message = if count > 1 {
                    format!("{message} ({count} times)")
                } else {
                    message
                };
                Diagnostic::warning(DiagnosticSource::Codec, code, message)
            })
            .collect()
    }
}

pub(crate) fn failure(code: &'static str, message: impl Into<String>) -> ImportFailure {
    ImportFailure {
        diagnostics: vec![Diagnostic::error(DiagnosticSource::Codec, code, message)],
    }
}

/// The shortest decimal which reads back as `value`, as an exact rational.
pub(crate) fn decimal(value: f64) -> Option<Rational> {
    decimal_text(value.is_finite().then(|| value.to_string())?.as_str())
}

/// Like [`decimal`] for values which the game stores in single precision.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn decimal_f32(value: f64) -> Option<Rational> {
    let value = value as f32;
    decimal_text(value.is_finite().then(|| value.to_string())?.as_str())
}

fn decimal_text(text: &str) -> Option<Rational> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    let scale = 10_i128.checked_pow(u32::try_from(fraction.len()).ok()?)?;
    let digits = format!("{whole}{fraction}").parse::<i128>().ok()?;
    Rational::new(digits, scale).ok()
}

/// Milliseconds to microseconds, rounded half up.
pub(crate) fn time_from_ms(milliseconds: Rational) -> Option<Time> {
    let scaled = milliseconds.checked_mul(Rational::from_i128(2000)).ok()?;
    let doubled = scaled.checked_add(Rational::one()).ok()?;
    let value = doubled
        .numerator()
        .div_euclid(doubled.denominator().checked_mul(2)?);
    i64::try_from(value).ok().map(Time)
}

/// `left * right / divisor`. Results with very large terms are rounded to
/// twelve decimals so that later tempo compensation still fits BMIR rationals.
pub(crate) fn mul_div(left: Rational, right: Rational, divisor: Rational) -> Option<Rational> {
    const LIMIT: i128 = 1_000_000_000_000_000;
    const DECIMALS: i128 = 1_000_000_000_000;
    let exact = ExactRational::mul_div(
        &ExactRational::from_core(&left),
        &ExactRational::from_core(&right),
        &ExactRational::from_core(&divisor),
    )
    .ok()?;
    if let Ok(value) = exact.to_core() {
        if value.numerator().abs() < LIMIT && value.denominator() < LIMIT {
            return Some(value);
        }
    }
    let scaled = exact.mul_i128(DECIMALS).ok()?;
    // Round half away from zero.
    let half = if exact.is_positive() { 1 } else { -1 };
    let twice = scaled.numerator() * 2 + scaled.denominator() * half;
    let rounded = i128::try_from(twice / (scaled.denominator() * 2)).ok()?;
    if rounded == 0 {
        return None;
    }
    Rational::new(rounded, DECIMALS).ok()
}

pub(crate) fn positive(value: Rational) -> Option<PositiveRational> {
    PositiveRational::new(value).ok()
}

pub(crate) fn timing_point(at: Time, beat_length: PositiveRational, meter: i64) -> TimingPoint {
    TimingPoint {
        at,
        beat_length,
        meter: u16::try_from(meter)
            .ok()
            .and_then(NonZeroU16::new)
            .unwrap_or(NonZeroU16::new(4).expect("four is nonzero")),
    }
}

/// Convert BPM-dependent velocities, which every timing point resets to 1, to
/// BPM-independent multipliers relative to `reference`. Changes within the
/// relative `tolerance` are rounding noise of the source format.
pub(crate) fn compensated_track(
    timing: &[TimingPoint],
    velocities: &BTreeMap<Time, Rational>,
    reference: PositiveRational,
    tolerance: f64,
) -> Option<ScrollTrack> {
    let mut events: BTreeMap<Time, (Option<PositiveRational>, Option<Rational>)> = BTreeMap::new();
    for point in timing {
        events.entry(point.at).or_default().0 = Some(point.beat_length);
    }
    for (at, velocity) in velocities {
        events.entry(*at).or_default().1 = Some(*velocity);
    }
    let mut beat_length = timing.first()?.beat_length;
    let mut track: Option<ScrollTrack> = None;
    let mut current = Rational::one();
    for (at, (tempo, velocity)) in events {
        beat_length = tempo.unwrap_or(beat_length);
        let multiplier = mul_div(
            velocity.unwrap_or(Rational::one()),
            reference.get(),
            beat_length.get(),
        )?;
        if let Some(track) = &mut track {
            let (new, old) = (multiplier.to_f64(), current.to_f64());
            if (new - old).abs() <= tolerance * old.abs() {
                continue;
            }
            track.points.push(SignedScrollPoint { at, multiplier });
        } else {
            track = Some(ScrollTrack {
                initial_multiplier: multiplier,
                ..ScrollTrack::default()
            });
        }
        current = multiplier;
    }
    track
}

/// Store scroll in its simplest form: v1.0 when possible.
pub(crate) fn set_scroll(chart: &mut Chart, scroll: AdvancedScroll) {
    match scroll.as_basic() {
        Some(basic) => chart.scroll = Some(basic),
        None => chart.features.scroll = Some(scroll),
    }
}

/// Beat length which is in effect for the longest time.
pub(crate) fn common_beat_length(chart: &Chart) -> Option<PositiveRational> {
    let last = last_time(chart);
    let mut durations: Vec<(PositiveRational, i128)> = Vec::new();
    for (index, point) in chart.timing.iter().enumerate() {
        let start = if index == 0 { Time(0) } else { point.at };
        let end = chart
            .timing
            .get(index + 1)
            .map_or(last, |next| next.at.min(last));
        let duration = (i128::from(end.get()) - i128::from(start.get())).max(0);
        match durations
            .iter_mut()
            .find(|(beat_length, _)| *beat_length == point.beat_length)
        {
            Some((_, total)) => *total += duration,
            None => durations.push((point.beat_length, duration)),
        }
    }
    let mut best = *durations.first()?;
    for entry in durations {
        if entry.1 > best.1 {
            best = entry;
        }
    }
    Some(best.0)
}

pub(crate) fn last_time(chart: &Chart) -> Time {
    chart
        .objects
        .iter()
        .map(bmir_core::ChartObject::end_time)
        .max()
        .unwrap_or_default()
}

/// Remove control characters which BMIR text fields do not allow.
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .collect()
}

/// Store the tag words, and the original text when sorting would change it.
pub(crate) fn set_tags(chart: &mut Chart, text: &str) {
    let text = clean(&text.replace(['\t', '\n'], " "));
    let text = text.trim();
    chart.metadata.tags = text.split_whitespace().map(str::to_owned).collect();
    if chart.tag_line() != text {
        chart.features.metadata.tag_text = Some(text.to_owned());
    }
}

/// Resolve a referenced file, warning when it does not exist.
pub(crate) fn asset(path: &str, find: FindFile<'_>, warnings: &mut Warnings) -> Option<AssetRef> {
    let path = path.trim().trim_matches('"').replace('\\', "/");
    if path.is_empty() {
        return None;
    }
    let found = find(&path);
    if found.is_none() {
        warnings.add(
            "W_IMPORT_MISSING_FILE",
            format!("referenced file {path:?} does not exist"),
        );
    }
    found.map(AssetRef::new)
}

pub(crate) fn intervals(changes: &BTreeMap<Time, bool>, end: Time) -> Vec<Interval> {
    let mut output = Vec::new();
    let mut start = None;
    for (at, active) in changes {
        match (start, active) {
            (None, true) => start = Some(*at),
            (Some(begin), false) => {
                output.push(Interval {
                    start: begin,
                    end: *at,
                });
                start = None;
            }
            _ => {}
        }
    }
    if let Some(start) = start {
        output.push(Interval {
            start,
            end: end.max(Time(start.get().saturating_add(1_000))),
        });
    }
    output
}

/// Shared last step: tempo coverage, optional repair, and core validation.
pub(crate) fn finish(
    mut chart: Chart,
    mut warnings: Warnings,
    options: ImportOptions,
) -> Result<Import, ImportFailure> {
    cover_first_event(&mut chart);
    if options.repair {
        repair(&mut chart, &mut warnings);
    }
    chart.update_version();
    let report = chart.validate();
    let failed = report.has_errors();
    let mut diagnostics = warnings.into_diagnostics();
    diagnostics.extend(report.diagnostics);
    if failed {
        if !options.repair {
            diagnostics.push(Diagnostic::info(
                DiagnosticSource::Codec,
                "I_IMPORT_REPAIR",
                "stacked or overlapping notes can be removed with the repair option",
            ));
        }
        sort_diagnostics(&mut diagnostics);
        return Err(ImportFailure { diagnostics });
    }
    sort_diagnostics(&mut diagnostics);
    Ok(Import { chart, diagnostics })
}

/// Both games extend the first tempo backwards. BMIR needs it to be explicit,
/// so the first point moves back by whole measures.
fn cover_first_event(chart: &mut Chart) {
    let Some(first) = chart.timing.first().cloned() else {
        return;
    };
    let scroll = chart.scroll.iter().flat_map(|scroll| &scroll.points);
    let Some(earliest) = chart
        .objects
        .iter()
        .map(bmir_core::ChartObject::start_time)
        .chain(scroll.map(|point| point.at))
        .min()
        .filter(|earliest| *earliest < first.at)
    else {
        return;
    };
    let measure = first.beat_length.get();
    let gap = i128::from(first.at.get()) - i128::from(earliest.get());
    let meter = i128::from(first.meter.get());
    let Some(length) = measure.numerator().checked_mul(meter) else {
        return;
    };
    let Some(scaled_gap) = gap.checked_mul(measure.denominator()) else {
        return;
    };
    let count = (scaled_gap + length - 1) / length;
    let Some(distance) = count.checked_mul(length) else {
        return;
    };
    let distance = (distance + measure.denominator() - 1) / measure.denominator();
    if let Ok(at) = i64::try_from(i128::from(first.at.get()) - distance) {
        if let Some(mode) = chart.features.presentation.barlines.remove(&first.at) {
            chart.features.presentation.barlines.insert(Time(at), mode);
        }
        chart.timing[0].at = Time(at);
    }
}

fn repair(chart: &mut Chart, warnings: &mut Warnings) {
    let mut objects = std::mem::take(&mut chart.objects);
    objects.sort_by_key(|object| (object.lane, object.start_time(), object.id));
    let mut kept: Vec<bmir_core::ChartObject> = Vec::with_capacity(objects.len());
    let mut previous: Option<usize> = None;
    for object in objects {
        if object.kind.is_playable() {
            if let Some(index) = previous.filter(|index| kept[*index].lane == object.lane) {
                let before = &mut kept[index];
                if before.start_time() == object.start_time() {
                    warnings.add("W_IMPORT_REPAIR", "removed a note stacked on another note");
                    continue;
                }
                if let ObjectKind::Hold { end, .. } = &mut before.kind {
                    if *end > object.start_time() {
                        *end = object.start_time();
                        warnings.add(
                            "W_IMPORT_REPAIR",
                            "shortened a hold which overlapped the next note",
                        );
                    }
                }
            }
            previous = Some(kept.len());
        }
        kept.push(object);
    }
    kept.sort_by_key(|object| (object.start_time(), object.lane, object.id));
    let ids = kept.iter().map(|object| object.id).collect();
    chart.features.retain_objects(&ids);
    chart.objects = kept;
}

pub(crate) fn line_location(line: usize) -> Location {
    Location::new().with_json_path(format!("line {line}"))
}
