use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use bmir_core::{AssetRef, Chart, Metadata, ObjectId, OutputPath, Time};

use crate::{
    AssetBinding, Diagnostic, Emission, EmitFailure, LoweringReport, OutputFile, TargetDescriptor,
    TargetId, compare_locations, metadata_location, output_location, sort_diagnostics,
};

const WINDOWS_DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Reason an explicitly supplied filename is outside the shared `OutputPath` profile.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum OutputNameError {
    /// The filename is empty or longer than the contained byte limit.
    #[error("filename is empty or exceeds {max_bytes} UTF-8 bytes")]
    Length {
        /// Maximum permitted UTF-8 length.
        max_bytes: usize,
    },
    /// The complete filename is `.` or `..`.
    #[error("filename cannot be . or ..")]
    Dot,
    /// The filename contains an ASCII or Unicode control character.
    #[error("filename contains an ASCII control or a Unicode control character")]
    Control,
    /// The filename contains a path separator or Windows-reserved character.
    #[error("filename contains a path separator or reserved character")]
    ReservedCharacter,
    /// The filename starts or ends with an ASCII dot or space.
    #[error("filename has a leading/trailing ASCII dot or space")]
    Boundary,
    /// The filename uses a reserved Windows device basename, including before an extension.
    #[error("filename uses a Windows device basename")]
    DeviceName,
    /// Source metadata needed for automatic naming is invalid.
    #[error("metadata is invalid because {0}")]
    Metadata(String),
    /// Core's `OutputPath` constructor rejected a filename or extension.
    #[error("output path constructor rejected {0}: {1}")]
    Constructor(String, String),
}

/// Return whether a filename uses a Windows device basename.
///
/// Matching is ASCII case-insensitive, ignores an extension, and includes
/// `CONIN$`, `CONOUT$`, `COM1` through `COM9`, `LPT1` through `LPT9`, and
/// their Unicode superscript-one/two/three digit forms.
pub fn is_windows_device_name(name: &str) -> bool {
    let basename = name.split_once('.').map_or(name, |(base, _)| base);
    let uppercase = basename.to_ascii_uppercase();
    if WINDOWS_DEVICES.contains(&uppercase.as_str()) {
        return true;
    }
    for prefix in ["COM", "LPT"] {
        if let Some(suffix) = uppercase.strip_prefix(prefix) {
            if suffix.len() == 1 && matches!(suffix.as_bytes()[0], b'1'..=b'9' | 0xb9 | 0xb2 | 0xb3)
            {
                // The raw byte cases below do not recognize UTF-8 superscripts;
                // those are handled after this ASCII fast path.
                if suffix.is_ascii() {
                    return true;
                }
            }
            if matches!(suffix, "¹" | "²" | "³") {
                return true;
            }
        }
    }
    false
}

/// Validate a single bundle-root filename under the 7.1 byte/profile rules.
///
/// # Errors
///
/// Returns the first applicable [`OutputNameError`] for an invalid filename.
pub fn validate_output_name(name: &str, max_bytes: usize) -> Result<(), OutputNameError> {
    if name.is_empty() || name.len() > max_bytes {
        return Err(OutputNameError::Length { max_bytes });
    }
    if name == "." || name == ".." {
        return Err(OutputNameError::Dot);
    }
    if name.chars().any(char::is_control) {
        return Err(OutputNameError::Control);
    }
    if name.chars().any(|ch| {
        matches!(
            ch,
            ',' | '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
        )
    }) {
        return Err(OutputNameError::ReservedCharacter);
    }
    if name.starts_with(['.', ' ']) || name.ends_with(['.', ' ']) {
        return Err(OutputNameError::Boundary);
    }
    if is_windows_device_name(name) {
        return Err(OutputNameError::DeviceName);
    }
    Ok(())
}

/// Validate and construct a single target bundle-root output filename.
///
/// # Errors
///
/// Returns [`OutputNameError`] when shared validation or core construction rejects the name.
pub fn output_path(name: impl Into<String>) -> Result<OutputPath, OutputNameError> {
    let name = name.into();
    validate_output_name(&name, 240)?;
    OutputPath::new(name.clone())
        .map_err(|error| OutputNameError::Constructor(name, error.to_string()))
}

fn component(component: &str) -> String {
    let mut result = String::new();
    let mut previous_underscore = false;
    for scalar in component.chars() {
        let keep = scalar.is_ascii_alphanumeric() || scalar == '-' || scalar == '_';
        if keep {
            result.push(scalar);
            previous_underscore = scalar == '_';
        } else {
            if !previous_underscore {
                result.push('_');
            }
            previous_underscore = true;
        }
    }
    result.trim_matches('_').to_owned()
}

fn collapse_underscores(value: &str) -> String {
    let mut result = String::new();
    let mut underscore = false;
    for ch in value.chars() {
        if ch == '_' {
            if !underscore {
                result.push('_');
            }
            underscore = true;
        } else {
            result.push(ch);
            underscore = false;
        }
    }
    result.trim_matches('_').to_owned()
}

/// Deterministic metadata chart stem specified in target-lowering 7.1.
///
/// # Errors
///
/// Reserved for [`OutputNameError::Metadata`] validation. The current deterministic
/// sanitization accepts every Unicode metadata string and therefore returns `Ok`.
pub fn automatic_chart_stem(metadata: &Metadata) -> Result<String, OutputNameError> {
    let fields = [&metadata.artist, &metadata.title, &metadata.difficulty];
    let joined = fields
        .into_iter()
        .map(|field| component(field))
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let combined = collapse_underscores(&joined);
    let prefix = combined
        .as_bytes()
        .iter()
        .take(120)
        .copied()
        .collect::<Vec<_>>();
    let mut stem = prefix.into_iter().map(char::from).collect::<String>();
    let trimmed_len = stem.trim_end_matches(['-', '_']).len();
    stem.truncate(trimmed_len);
    if stem.is_empty() {
        "chart".clone_into(&mut stem);
    }
    if is_windows_device_name(&stem) {
        stem.insert(0, '_');
    }
    Ok(stem)
}

/// Validate an explicit chart stem under the 120-UTF-8-byte profile limit.
///
/// # Errors
///
/// Returns [`OutputNameError`] when the stem violates the shared filename profile.
pub fn validate_chart_stem(stem: &str) -> Result<(), OutputNameError> {
    validate_output_name(stem, 120)
}

/// Combine a validated chart stem and ASCII-alphanumeric target extension.
///
/// # Errors
///
/// Returns [`OutputNameError`] for an invalid stem, extension, or combined filename.
pub fn chart_file_name(stem: &str, extension: &str) -> Result<String, OutputNameError> {
    validate_chart_stem(stem)?;
    let extension = extension.strip_prefix('.').unwrap_or(extension);
    if extension.is_empty()
        || !extension
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        return Err(OutputNameError::Constructor(
            extension.to_owned(),
            "target extension must be non-empty ASCII alphanumeric".to_owned(),
        ));
    }
    let name = format!("{stem}.{extension}");
    validate_output_name(&name, 240)?;
    Ok(name)
}

/// Reusable default/explicit chart output helper for osu, Quaver and `OverKey`.
///
/// # Errors
///
/// Returns [`OutputNameError`] from automatic naming, explicit-stem validation,
/// extension validation, or output-path construction.
pub fn default_chart_output(
    chart: &Chart,
    descriptor: &TargetDescriptor,
    explicit_stem: Option<&str>,
) -> Result<OutputPath, OutputNameError> {
    let stem = match explicit_stem {
        Some(stem) => stem.to_owned(),
        None => automatic_chart_stem(&chart.metadata)?,
    };
    output_path(chart_file_name(&stem, &descriptor.extension)?)
}

/// Extract and validate the final slash-separated component of an asset path.
///
/// # Errors
///
/// Returns [`OutputNameError`] when the basename is missing or unsafe for output.
pub fn asset_basename(source: &AssetRef) -> Result<&str, OutputNameError> {
    let basename = source
        .path
        .rsplit('/')
        .next()
        .ok_or_else(|| OutputNameError::Metadata("asset has no basename".to_owned()))?;
    validate_output_name(basename, 240)?;
    Ok(basename)
}

/// Validated files and flattened assets in one shared output-path namespace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputPlan {
    /// Complete encoded target files sorted by output path.
    pub files: Vec<OutputFile>,
    /// Source asset copy bindings sorted by output path and source identity.
    pub assets: Vec<AssetBinding>,
}

#[derive(Clone, Debug)]
struct PlannedAsset {
    source: AssetRef,
    output_path: OutputPath,
    source_locations: Vec<crate::Location>,
}

impl PlannedAsset {
    fn collision_locations(&self) -> Vec<crate::Location> {
        let mut locations: Vec<_> = self
            .source_locations
            .iter()
            .cloned()
            .map(|mut location| {
                location.output_path = Some(self.output_path.clone());
                location
            })
            .collect();
        crate::sort_locations(&mut locations);
        locations
    }
}

impl OutputPlan {
    /// Flatten, dedup and collision-check files and assets. Plans are sorted even
    /// on success; errors contain related locations for both colliding sources.
    ///
    /// # Errors
    ///
    /// Returns [`EmitFailure`] with every deterministic path or collision diagnostic.
    // Preserve the documented owned TargetId used by callers and backend wrappers.
    #[allow(clippy::needless_pass_by_value)]
    pub fn new(
        target: TargetId,
        files: Vec<OutputFile>,
        sources: impl IntoIterator<Item = (AssetRef, crate::Location)>,
    ) -> Result<Self, EmitFailure> {
        let mut diagnostics = Vec::new();
        let mut files = files;
        files.sort_by(|left, right| {
            left.path
                .as_str()
                .as_bytes()
                .cmp(right.path.as_str().as_bytes())
        });

        let mut unique_sources =
            BTreeMap::<(String, Option<String>), (AssetRef, Vec<crate::Location>)>::new();
        for (source, source_location) in sources {
            unique_sources
                .entry((source.path.clone(), source.sha256.clone()))
                .or_insert_with(|| (source, Vec::new()))
                .1
                .push(source_location);
        }
        let mut planned = Vec::new();
        for (source, mut source_locations) in unique_sources.into_values() {
            crate::sort_locations(&mut source_locations);
            let primary = source_locations.first().cloned().unwrap_or_else(|| {
                metadata_location(format!(".media[path=\"{}\"]", source.path), None)
            });
            match asset_basename(&source).and_then(output_path) {
                Ok(output_path) => {
                    planned.push(PlannedAsset {
                        source,
                        output_path,
                        source_locations,
                    });
                }
                Err(error) => diagnostics.push(crate::target_error_at(
                    target.clone(),
                    "E_TARGET_OUTPUT_PATH",
                    format!("asset basename is not a legal output path: {error}"),
                    primary,
                    source_locations.into_iter().skip(1).collect(),
                )),
            }
        }
        planned.sort_by(compare_planned_assets);
        planned.dedup_by(|left, right| {
            left.output_path == right.output_path
                && left.source.path == right.source.path
                && left.source.sha256 == right.source.sha256
        });

        check_collisions(&target, &files, &planned, &mut diagnostics);
        if diagnostics.is_empty() {
            let assets = planned
                .into_iter()
                .map(|asset| AssetBinding {
                    source: asset.source,
                    output_path: asset.output_path,
                })
                .collect();
            let mut plan = Self { files, assets };
            plan.canonicalize();
            Ok(plan)
        } else {
            Err(EmitFailure::new(diagnostics))
        }
    }

    /// Attach lowering diagnostics and its audit report, then canonicalize the emission.
    pub fn emission(self, diagnostics: Vec<Diagnostic>, report: LoweringReport) -> Emission {
        let mut emission = Emission {
            files: self.files,
            assets: self.assets,
            diagnostics,
            report,
        };
        emission.canonicalize();
        emission
    }

    /// Sort files and asset bindings by their deterministic UTF-8 path keys.
    pub fn canonicalize(&mut self) {
        self.files.sort_by(|left, right| {
            left.path
                .as_str()
                .as_bytes()
                .cmp(right.path.as_str().as_bytes())
        });
        self.assets.sort_by(compare_asset_bindings);
    }
}

fn check_collisions(
    target: &TargetId,
    files: &[OutputFile],
    assets: &[PlannedAsset],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let target = TargetId::clone(target);
    // File/file collisions use output diagnostics as well.
    for (index, file) in files.iter().enumerate() {
        for other in files.iter().skip(index + 1) {
            if file.path == other.path {
                diagnostics.push(crate::target_error_at(
                    target.clone(),
                    "E_TARGET_OUTPUT_COLLISION",
                    format!("multiple output files use {}", file.path.as_str()),
                    output_location(file.path.clone(), None),
                    vec![output_location(other.path.clone(), None)],
                ));
            }
        }
    }
    for file in files {
        for asset in assets {
            if file.path == asset.output_path {
                diagnostics.push(crate::target_error_at(
                    target.clone(),
                    "E_TARGET_OUTPUT_COLLISION",
                    format!(
                        "chart/output file {} collides with asset {}",
                        file.path.as_str(),
                        asset.source.path
                    ),
                    output_location(file.path.clone(), None),
                    asset.collision_locations(),
                ));
            }
        }
    }
    for (index, left) in assets.iter().enumerate() {
        for right in assets.iter().skip(index + 1) {
            if left.output_path == right.output_path {
                let mut left_locations = left.collision_locations();
                let primary = left_locations
                    .first()
                    .cloned()
                    .unwrap_or_else(|| output_location(left.output_path.clone(), None));
                let mut related = left_locations.split_off(1.min(left_locations.len()));
                related.extend(right.collision_locations());
                diagnostics.push(crate::target_error_at(
                    target.clone(),
                    "E_TARGET_ASSET_COLLISION",
                    format!(
                        "assets {} and {} flatten to {}",
                        left.source.path,
                        right.source.path,
                        left.output_path.as_str()
                    ),
                    primary,
                    related,
                ));
            }
        }
    }
    sort_diagnostics(diagnostics);
}

fn compare_planned_assets(left: &PlannedAsset, right: &PlannedAsset) -> Ordering {
    left.output_path
        .as_str()
        .as_bytes()
        .cmp(right.output_path.as_str().as_bytes())
        .then_with(|| {
            left.source
                .path
                .as_bytes()
                .cmp(right.source.path.as_bytes())
        })
        .then_with(|| match (&left.source.sha256, &right.source.sha256) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(left), Some(right)) => left.as_bytes().cmp(right.as_bytes()),
        })
}

/// Compare asset bindings by output path, source path, then optional checksum bytes.
pub fn compare_asset_bindings(left: &AssetBinding, right: &AssetBinding) -> Ordering {
    left.output_path
        .as_str()
        .as_bytes()
        .cmp(right.output_path.as_str().as_bytes())
        .then_with(|| {
            left.source
                .path
                .as_bytes()
                .cmp(right.source.path.as_bytes())
        })
        .then_with(|| match (&left.source.sha256, &right.source.sha256) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(left), Some(right)) => left.as_bytes().cmp(right.as_bytes()),
        })
}

/// Convenience packaging for audio/background references. Duplicate `AssetRef` values
/// intentionally collapse even when their original media roles differ.
///
/// # Errors
///
/// Returns [`EmitFailure`] when a media basename is invalid or any output paths collide.
pub fn media_output_plan(
    target: TargetId,
    chart: &Chart,
    files: Vec<OutputFile>,
) -> Result<OutputPlan, EmitFailure> {
    let assets = [
        chart.media.audio.as_ref().map(|asset| {
            (
                asset.clone(),
                metadata_location(".media.audio", None::<Time>),
            )
        }),
        chart.media.background.as_ref().map(|asset| {
            (
                asset.clone(),
                metadata_location(".media.background", None::<Time>),
            )
        }),
    ]
    .into_iter()
    .flatten();
    OutputPlan::new(target, files, assets)
}

/// Like [`media_output_plan`], but also packages the assets of retained
/// optional features and any backend-specific `extra` assets.
///
/// # Errors
///
/// Returns [`EmitFailure`] when a basename is invalid or any output paths collide.
pub fn feature_output_plan(
    target: TargetId,
    chart: &Chart,
    features: &bmir_core::features::Features,
    extra: Vec<(AssetRef, crate::Location)>,
    files: Vec<OutputFile>,
) -> Result<OutputPlan, EmitFailure> {
    let media = [
        (chart.media.audio.as_ref(), ".media.audio"),
        (chart.media.background.as_ref(), ".media.background"),
    ]
    .into_iter()
    .filter_map(|(asset, path)| Some((asset?.clone(), metadata_location(path, None))));
    let features = features
        .assets()
        .into_iter()
        .map(|(asset, path)| (asset.clone(), metadata_location(&path[1..], None)));
    OutputPlan::new(
        target,
        files,
        media.chain(features).chain(extra).collect::<Vec<_>>(),
    )
}

/// Flattened filename used in the target document for a media role.
///
/// # Errors
///
/// Returns [`OutputNameError`] when the source basename is unsafe for target output.
pub fn flattened_asset_name(asset: &AssetRef) -> Result<OutputPath, OutputNameError> {
    output_path(asset_basename(asset)?)
}

/// Stable object locator useful for backend-specific errors outside lowering.
pub fn object_output_location(id: ObjectId, output: OutputPath) -> crate::Location {
    crate::location(Some(id), None, None, None, Some(output))
}

/// Compare packaging locations using the shared stable diagnostic location key.
pub fn compare_packaging_locations(left: &crate::Location, right: &crate::Location) -> Ordering {
    compare_locations(left, right)
}

/// True if extension is exactly one of the built-in v1 output formats.
pub fn known_extension(descriptor: &TargetDescriptor) -> bool {
    matches!(
        descriptor.extension.as_str(),
        "osu" | "qua" | ".osu" | ".qua"
    )
}

/// Avoid accidental multi-file output path construction in backend code.
pub fn collect_output_files(files: impl IntoIterator<Item = OutputFile>) -> Vec<OutputFile> {
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort_by(|left, right| {
        left.path
            .as_str()
            .as_bytes()
            .cmp(right.path.as_str().as_bytes())
    });
    files
}

/// Retained for callers constructing a collection before [`OutputPlan`].
pub fn unique_output_names(paths: impl IntoIterator<Item = OutputPath>) -> BTreeSet<OutputPath> {
    paths.into_iter().collect()
}
