use std::io::Write;

use bmir_core::{Chart, Diagnostic, ObjectKind, Severity};
use serde::Serialize;

use crate::diagnostics::{JsonDiagnostic, SCHEMA_VERSION};

const INSPECT_SCHEMA: &str = "bmir-cli-inspect";

#[derive(Debug, Serialize)]
pub(crate) struct InspectJson<'a> {
    schema: &'static str,
    schema_version: &'static str,
    input: &'a str,
    format: &'static str,
    format_version: String,
    key_count: u32,
    object_count: usize,
    tap_count: usize,
    hold_count: usize,
    mine_count: usize,
    first_object_time_us: Option<String>,
    last_object_time_us: Option<String>,
    first_playable_head_time_us: Option<String>,
    last_playable_head_time_us: Option<String>,
    last_hold_tail_time_us: Option<String>,
    last_object_or_tail_time_us: Option<String>,
    timing_count: usize,
    has_scroll: bool,
    scroll_point_count: usize,
    warning_count: usize,
    diagnostics: Vec<JsonDiagnostic<'a>>,
}

impl<'a> InspectJson<'a> {
    pub fn new(chart: &'a Chart, input: &'a str, diagnostics: &'a [Diagnostic]) -> Self {
        let mut tap_count = 0_usize;
        let mut hold_count = 0_usize;
        let mut mine_count = 0_usize;
        for object in &chart.objects {
            match object.kind {
                ObjectKind::Tap { .. } => tap_count += 1,
                ObjectKind::Hold { .. } => hold_count += 1,
                ObjectKind::Mine { .. } | ObjectKind::MineHold { .. } => mine_count += 1,
            }
        }
        let time = |value: Option<bmir_core::Time>| value.map(|time| time.get().to_string());
        let first_object_time = chart
            .objects
            .iter()
            .map(bmir_core::ChartObject::start_time)
            .min();
        let last_object_time = chart
            .objects
            .iter()
            .map(bmir_core::ChartObject::start_time)
            .max();
        let first_playable_head = chart
            .objects
            .iter()
            .filter(|object| object.kind.is_playable())
            .map(bmir_core::ChartObject::start_time)
            .min();
        let last_playable_head = chart
            .objects
            .iter()
            .filter(|object| object.kind.is_playable())
            .map(bmir_core::ChartObject::start_time)
            .max();
        let last_hold_tail = chart
            .objects
            .iter()
            .filter_map(|object| match object.kind {
                ObjectKind::Hold { end, .. } => Some(end),
                _ => None,
            })
            .max();
        let last_object_or_tail = chart
            .objects
            .iter()
            .map(bmir_core::ChartObject::end_time)
            .max();
        Self {
            schema: INSPECT_SCHEMA,
            schema_version: SCHEMA_VERSION,
            input,
            format: chart.format.as_str(),
            format_version: chart.version.to_string(),
            key_count: chart.key_count.get(),
            object_count: chart.objects.len(),
            tap_count,
            hold_count,
            mine_count,
            first_object_time_us: time(first_object_time),
            last_object_time_us: time(last_object_time),
            first_playable_head_time_us: time(first_playable_head),
            last_playable_head_time_us: time(last_playable_head),
            last_hold_tail_time_us: time(last_hold_tail),
            last_object_or_tail_time_us: time(last_object_or_tail),
            timing_count: chart.timing.len(),
            has_scroll: chart.scroll.is_some(),
            scroll_point_count: chart
                .scroll
                .as_ref()
                .map_or(0, |scroll| scroll.points.len()),
            warning_count: diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.severity == Severity::Warning)
                .count(),
            diagnostics: diagnostics.iter().map(JsonDiagnostic::from).collect(),
        }
    }
}

pub(crate) fn write_human(
    mut writer: impl Write,
    chart: &Chart,
    input: &str,
) -> std::io::Result<()> {
    let taps = chart
        .objects
        .iter()
        .filter(|object| matches!(object.kind, ObjectKind::Tap { .. }))
        .count();
    let holds = chart
        .objects
        .iter()
        .filter(|object| matches!(object.kind, ObjectKind::Hold { .. }))
        .count();
    let mines = chart.objects.len() - taps - holds;
    let display_time = |time: Option<bmir_core::Time>| {
        time.map_or_else(|| "none".to_owned(), |time| time.get().to_string())
    };
    writeln!(writer, "Input: {input}")?;
    writeln!(writer, "Format: bmir {}", chart.version)?;
    writeln!(writer, "Key count: {}", chart.key_count)?;
    writeln!(
        writer,
        "Objects: {} (tap {taps}, hold {holds}, mine {mines})",
        chart.objects.len()
    )?;
    writeln!(
        writer,
        "First object time (us): {}",
        display_time(
            chart
                .objects
                .iter()
                .map(bmir_core::ChartObject::start_time)
                .min()
        )
    )?;
    writeln!(
        writer,
        "Last object time (us): {}",
        display_time(
            chart
                .objects
                .iter()
                .map(bmir_core::ChartObject::start_time)
                .max()
        )
    )?;
    writeln!(
        writer,
        "Last object/tail time (us): {}",
        display_time(
            chart
                .objects
                .iter()
                .map(bmir_core::ChartObject::end_time)
                .max()
        )
    )?;
    writeln!(writer, "Timing points: {}", chart.timing.len())?;
    writeln!(
        writer,
        "Scroll points: {}{}",
        chart
            .scroll
            .as_ref()
            .map_or(0, |scroll| scroll.points.len()),
        if chart.scroll.is_some() {
            " (explicit map)"
        } else {
            " (native default)"
        }
    )?;
    Ok(())
}
