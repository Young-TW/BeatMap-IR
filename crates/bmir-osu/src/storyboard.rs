//! Storyboards are osu-specific, so they travel in a namespaced extension:
//! `{"lines": ["Sprite,..."], "files": ["sb/a.png"]}`.

use bmir_core::{AssetRef, Chart, Diagnostic, ExtensionKey, ExtensionValue, Location};
use bmir_target::{TargetDescriptor, metadata_location, target_error_at};

/// Chart extension which holds raw `[Events]` storyboard lines and their files.
pub const STORYBOARD_EXTENSION: &str = "osu:storyboard";

fn strings(chart: &Chart, descriptor: &TargetDescriptor, member: &str) -> Option<Vec<String>> {
    if !descriptor.known_extensions.contains(STORYBOARD_EXTENSION) {
        return Some(Vec::new());
    }
    member_strings(chart, member)
}

/// Files of a well-formed storyboard, as paths relative to the chart.
pub fn storyboard_files(chart: &Chart) -> Vec<String> {
    member_strings(chart, "files").unwrap_or_default()
}

fn member_strings(chart: &Chart, member: &str) -> Option<Vec<String>> {
    let key = ExtensionKey::new(STORYBOARD_EXTENSION).expect("constant key is valid");
    let Some(value) = chart.extensions.get(&key) else {
        return Some(Vec::new());
    };
    value
        .as_object()?
        .get(member)
        .map_or(Some(&[][..]), ExtensionValue::as_array)?
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect()
}

/// Storyboard lines with directories removed from quoted filenames, because
/// the output bundle is flat.
#[allow(clippy::result_large_err)]
pub(crate) fn lines(
    chart: &Chart,
    descriptor: &TargetDescriptor,
) -> Result<Vec<String>, Diagnostic> {
    let invalid = || {
        target_error_at(
            descriptor.id.clone(),
            "E_TARGET_OPTIONS",
            format!("{STORYBOARD_EXTENSION} must contain string arrays named lines and files"),
            metadata_location(format!(".extensions[\"{STORYBOARD_EXTENSION}\"]"), None),
            Vec::new(),
        )
    };
    let lines = strings(chart, descriptor, "lines").ok_or_else(invalid)?;
    strings(chart, descriptor, "files").ok_or_else(invalid)?;
    Ok(lines.iter().map(|line| flatten(line)).collect())
}

fn flatten(line: &str) -> String {
    let mut parts = line.splitn(3, '"');
    let (Some(before), Some(path), Some(after)) = (parts.next(), parts.next(), parts.next()) else {
        return line.to_owned();
    };
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    format!("{before}\"{name}\"{after}")
}

pub(crate) fn assets(chart: &Chart, descriptor: &TargetDescriptor) -> Vec<(AssetRef, Location)> {
    strings(chart, descriptor, "files")
        .unwrap_or_default()
        .into_iter()
        .map(|path| {
            (
                AssetRef::new(path),
                metadata_location(
                    format!(".extensions[\"{STORYBOARD_EXTENSION}\"].files"),
                    None,
                ),
            )
        })
        .collect()
}
