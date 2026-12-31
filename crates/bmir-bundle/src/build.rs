//! One build: several charts for several games in one new directory.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use bmir_core::{Chart, Diagnostic, Location, read, to_vec_pretty, validate};
use bmir_target::{
    AssetBinding, Emission, EmitOptions, LossCategory, LossPolicy, LoweringReport, OsuOptions,
    automatic_chart_stem, chart_file_name, flattened_asset_name,
};
use serde::{Deserialize, Serialize};

use crate::publish::{list_files, stage_assets};
use crate::{
    AssetRoot, BuiltinTarget, ChartNames, JsonDiagnostic, JsonLoweringReport, OutputKind,
    PublishedFile, SCHEMA_VERSION, cli_error, has_errors, publish_directory, publish_emissions,
    publish_or_replace_directory,
};

/// Name of the file which identifies a directory as the result of a build.
pub const MANIFEST_NAME: &str = "bmir-build.json";
const MANIFEST_SCHEMA: &str = "bmir-build";
const RESULT_SCHEMA: &str = "bmir-build-result";
/// Pseudo target which writes `.bmir` files with their assets.
const SOURCE_TARGET: &str = "bmir";
/// Files which desktop systems add to directories on their own.
const SYSTEM_FILES: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// What to build. Charts are referenced by their index in the chart list.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildPlan {
    /// Pack each game output as one `.osz` or `.qp` file.
    pub archive: bool,
    pub targets: Vec<PlannedTarget>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedTarget {
    /// A [`BuiltinTarget`] identifier, or `bmir`.
    pub id: String,
    /// Loss categories which need permission.
    pub allow: Vec<String>,
    pub charts: Vec<usize>,
    /// Difficulty names left out on purpose, for the manifest.
    pub skipped: Vec<String>,
}

/// A diagnostic with the indexes of the target and chart it belongs to.
#[derive(Clone, Debug)]
struct Found {
    target: Option<usize>,
    chart: Option<usize>,
    diagnostic: Diagnostic,
}

#[derive(Debug, Serialize)]
struct JsonFound<'a> {
    target: Option<usize>,
    chart: Option<usize>,
    #[serde(flatten)]
    diagnostic: JsonDiagnostic<'a>,
}

#[derive(Debug, Serialize)]
struct ChartResult {
    chart: usize,
    file: String,
    lowering: JsonLoweringReport,
}

#[derive(Debug, Serialize)]
struct OutputResult {
    /// Path below the build directory.
    path: String,
    charts: Vec<ChartResult>,
}

#[derive(Debug, Serialize)]
struct JsonResult<'a> {
    schema: &'static str,
    schema_version: &'static str,
    ok: bool,
    diagnostics: Vec<JsonFound<'a>>,
    /// One entry per target; empty when the build failed.
    outputs: Vec<OutputResult>,
}

#[derive(Debug, Serialize)]
struct Manifest<'a> {
    schema: &'static str,
    schema_version: &'static str,
    outputs: Vec<ManifestOutput<'a>>,
    files: &'a [PublishedFile],
}

#[derive(Debug, Serialize)]
struct ManifestOutput<'a> {
    target: &'a str,
    path: &'a str,
    charts: Vec<ManifestChart<'a>>,
    skipped: &'a [String],
}

#[derive(Debug, Serialize)]
struct ManifestChart<'a> {
    difficulty: &'a str,
    file: &'a str,
}

/// The part of a manifest which decides whether a directory may be replaced.
#[derive(Debug, Deserialize)]
struct ExistingManifest {
    schema: String,
    schema_version: String,
    files: Vec<PublishedFile>,
}

enum Files {
    Game(Vec<Emission>),
    Source(Vec<(String, Vec<u8>, Vec<AssetBinding>)>),
}

struct Lowered {
    files: Files,
    result: OutputResult,
}

#[derive(Default)]
struct Lowering {
    charts: Vec<Option<Chart>>,
    outputs: Vec<Lowered>,
    found: Vec<Found>,
}

impl Lowering {
    fn failed(&self) -> bool {
        self.found
            .iter()
            .any(|found| has_errors(std::slice::from_ref(&found.diagnostic)))
    }

    fn json(&self, extra: &[Found], outputs: Vec<OutputResult>) -> String {
        let found = self.found.iter().chain(extra);
        let result = JsonResult {
            schema: RESULT_SCHEMA,
            schema_version: SCHEMA_VERSION,
            ok: !self.failed() && extra.is_empty(),
            diagnostics: found
                .map(|found| JsonFound {
                    target: found.target,
                    chart: found.chart,
                    diagnostic: JsonDiagnostic::from(&found.diagnostic),
                })
                .collect(),
            outputs,
        };
        serde_json::to_string(&result).expect("the result has only string keys")
    }
}

/// Lower every planned chart without touching the filesystem and return the
/// diagnostics as JSON.
pub fn check(charts: &[Vec<u8>], plan: &BuildPlan) -> String {
    lower(charts, plan).json(&[], Vec::new())
}

/// Lower every planned chart and publish all outputs as one new directory.
/// With `replace`, an unmodified earlier build at `destination` is replaced.
///
/// Nothing is written unless every chart succeeds for every target. The
/// returned JSON reports failures as diagnostics.
pub fn build(
    destination: &Path,
    root: &AssetRoot,
    charts: &[Vec<u8>],
    plan: &BuildPlan,
    replace: bool,
) -> String {
    let mut lowered = lower(charts, plan);
    if lowered.failed() {
        return lowered.json(&[], Vec::new());
    }
    let outputs = std::mem::take(&mut lowered.outputs);
    let mut failed_target = None;
    let fill = |staging: &Path| {
        for (index, output) in outputs.iter().enumerate() {
            stage(
                &staging.join(&output.result.path),
                root,
                &output.files,
                plan,
            )
            .inspect_err(|_| failed_target = Some(index))?;
        }
        write_manifest(staging, &lowered.charts, &outputs, plan)
    };
    let published = if replace {
        publish_or_replace_directory(destination, replaceable, fill)
    } else {
        publish_directory(destination, fill)
    };
    match published {
        Ok(()) => {
            let results = outputs.into_iter().map(|output| output.result).collect();
            lowered.json(&[], results)
        }
        Err(diagnostics) => {
            let extra: Vec<_> = diagnostics
                .into_iter()
                .map(|diagnostic| Found {
                    target: failed_target,
                    chart: None,
                    diagnostic,
                })
                .collect();
            lowered.json(&extra, Vec::new())
        }
    }
}

fn lower(charts: &[Vec<u8>], plan: &BuildPlan) -> Lowering {
    let mut lowering = Lowering::default();
    for (index, bytes) in charts.iter().enumerate() {
        let (chart, diagnostics) = match read(&bytes[..]) {
            Ok(chart) => {
                let diagnostics = validate(&chart).diagnostics;
                ((!has_errors(&diagnostics)).then_some(chart), diagnostics)
            }
            Err(error) => (None, vec![error.diagnostic()]),
        };
        lowering.charts.push(chart);
        lowering
            .found
            .extend(diagnostics.into_iter().map(|diagnostic| Found {
                target: None,
                chart: Some(index),
                diagnostic,
            }));
    }
    let mut paths = BTreeSet::new();
    for (index, target) in plan.targets.iter().enumerate() {
        match lower_target(target, plan.archive, &lowering.charts) {
            Ok((output, found)) => {
                if !paths.insert(output.result.path.clone()) {
                    lowering.found.push(Found {
                        target: Some(index),
                        chart: None,
                        diagnostic: plan_error(format!("target {} is listed twice", target.id)),
                    });
                }
                lowering
                    .found
                    .extend(found.into_iter().map(|(chart, diagnostic)| Found {
                        target: Some(index),
                        chart: Some(chart),
                        diagnostic,
                    }));
                lowering.outputs.push(output);
            }
            Err(message) => lowering.found.push(Found {
                target: Some(index),
                chart: None,
                diagnostic: plan_error(message),
            }),
        }
    }
    lowering
}

fn plan_error(message: impl Into<String>) -> Diagnostic {
    cli_error("E_CLI_BUILD_PLAN", message)
}

type LoweredTarget = (Lowered, Vec<(usize, Diagnostic)>);

/// Charts which already failed core validation are left out of the result.
fn lower_target(
    target: &PlannedTarget,
    archive: bool,
    charts: &[Option<Chart>],
) -> Result<LoweredTarget, String> {
    if target.charts.is_empty() {
        return Err(format!("no chart is selected for target {}", target.id));
    }
    let mut selected = Vec::new();
    for &index in &target.charts {
        let chart = charts
            .get(index)
            .ok_or_else(|| format!("chart {index} does not exist"))?;
        selected.extend(chart.as_ref().map(|chart| (index, chart)));
    }
    let mut found = Vec::new();
    let mut results = Vec::new();
    let mut names = ChartNames::default();
    if target.id == SOURCE_TARGET {
        let mut files = Vec::new();
        for (index, chart) in selected {
            match source_file(chart, &mut names) {
                Ok(file) => {
                    results.push(ChartResult {
                        chart: index,
                        file: file.0.clone(),
                        lowering: JsonLoweringReport::new(&LoweringReport::default()),
                    });
                    files.push(file);
                }
                Err(message) => found.push((index, plan_error(message))),
            }
        }
        let result = OutputResult {
            path: SOURCE_TARGET.to_owned(),
            charts: results,
        };
        let files = Files::Source(files);
        return Ok((Lowered { files, result }, found));
    }
    let builtin = BuiltinTarget::from_id(&target.id)
        .ok_or_else(|| format!("unknown target {}", target.id))?;
    let options = EmitOptions {
        chart_stem: None,
        loss_policy: loss_policy(&target.allow)?,
        target: builtin
            .options(OsuOptions::default())
            .expect("default options fit every target"),
    };
    let mut emissions = Vec::new();
    for (index, chart) in selected {
        let diagnostics = match names.emit(builtin, chart, &options) {
            Ok(emission) => {
                results.push(ChartResult {
                    chart: index,
                    file: emission.files[0].path.as_str().to_owned(),
                    lowering: JsonLoweringReport::new(&emission.report),
                });
                let diagnostics = emission.diagnostics.clone();
                emissions.push(emission);
                diagnostics
            }
            Err(failure) => failure.diagnostics,
        };
        found.extend(
            diagnostics
                .into_iter()
                .map(|diagnostic| (index, diagnostic)),
        );
    }
    let path = if archive {
        format!("{}.{}", target.id, builtin.archive_extension())
    } else {
        target.id.clone()
    };
    let result = OutputResult {
        path,
        charts: results,
    };
    let files = Files::Game(emissions);
    Ok((Lowered { files, result }, found))
}

fn loss_policy(names: &[String]) -> Result<LossPolicy, String> {
    let categories = [
        LossCategory::DropMines,
        LossCategory::DropScroll,
        LossCategory::ClampScroll,
    ];
    let allowed = names
        .iter()
        .map(|name| {
            categories
                .into_iter()
                .find(|category| category.as_str() == name)
                .ok_or_else(|| format!("unknown loss category {name:?}"))
        })
        .collect::<Result<_, _>>()?;
    Ok(LossPolicy { allowed })
}

fn source_file(
    chart: &Chart,
    names: &mut ChartNames,
) -> Result<(String, Vec<u8>, Vec<AssetBinding>), String> {
    let name = automatic_chart_stem(&chart.metadata)
        .and_then(|stem| chart_file_name(&stem, "bmir"))
        .map_err(|error| error.to_string())?;
    let bytes = to_vec_pretty(chart).map_err(|error| error.to_string())?;
    let storyboard = bmir_osu::storyboard_files(chart);
    let assets = [&chart.media.audio, &chart.media.background]
        .into_iter()
        .flatten()
        .chain(chart.features.assets().into_iter().map(|(asset, _)| asset))
        .cloned()
        .chain(storyboard.into_iter().map(bmir_core::AssetRef::new))
        .map(|source| {
            let output_path = flattened_asset_name(&source).map_err(|error| error.to_string())?;
            Ok(AssetBinding {
                source,
                output_path,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok((names.reserve(&name), bytes, assets))
}

fn stage(
    path: &Path,
    root: &AssetRoot,
    files: &Files,
    plan: &BuildPlan,
) -> Result<(), Vec<Diagnostic>> {
    match files {
        Files::Game(emissions) => {
            let kind = if plan.archive {
                OutputKind::Archive
            } else {
                OutputKind::Directory
            };
            let emissions: Vec<_> = emissions
                .iter()
                .map(|emission| (root.clone(), emission.clone()))
                .collect();
            publish_emissions(&emissions, path, kind).map(|_| ())
        }
        Files::Source(charts) => {
            fs::create_dir(path).map_err(|error| write_error(path, &error))?;
            let mut assets: Vec<AssetBinding> = Vec::new();
            for (name, bytes, bindings) in charts {
                let path = path.join(name);
                fs::write(&path, bytes).map_err(|error| write_error(&path, &error))?;
                for binding in bindings {
                    if !assets.contains(binding) {
                        assets.push(binding.clone());
                    }
                }
            }
            stage_assets(path, root, &assets)
        }
    }
}

fn write_error(path: &Path, error: &std::io::Error) -> Vec<Diagnostic> {
    vec![cli_error(
        "E_CLI_STAGING_WRITE",
        format!("cannot write {}: {error}", path.display()),
    )]
}

fn write_manifest(
    staging: &Path,
    charts: &[Option<Chart>],
    outputs: &[Lowered],
    plan: &BuildPlan,
) -> Result<(), Vec<Diagnostic>> {
    let path = staging.join(MANIFEST_NAME);
    let files = list_files(staging).map_err(|error| write_error(&path, &error))?;
    let manifest = Manifest {
        schema: MANIFEST_SCHEMA,
        schema_version: SCHEMA_VERSION,
        outputs: plan
            .targets
            .iter()
            .zip(outputs)
            .map(|(target, output)| ManifestOutput {
                target: &target.id,
                path: &output.result.path,
                charts: output
                    .result
                    .charts
                    .iter()
                    .map(|result| ManifestChart {
                        difficulty: charts[result.chart]
                            .as_ref()
                            .map_or("", |chart| &chart.metadata.difficulty),
                        file: &result.file,
                    })
                    .collect(),
                skipped: &target.skipped,
            })
            .collect(),
        files: &files,
    };
    let mut bytes =
        serde_json::to_vec_pretty(&manifest).expect("the manifest has only string keys");
    bytes.push(b'\n');
    fs::write(&path, bytes).map_err(|error| write_error(&path, &error))
}

/// Accept only a directory in which every file is known from its manifest and
/// unchanged. Missing files are fine: some games delete an imported archive.
fn replaceable(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    if !metadata.is_dir() {
        return Err("it is not a directory".to_owned());
    }
    let manifest: ExistingManifest = fs::read(path.join(MANIFEST_NAME))
        .map_err(|error| format!("cannot read {MANIFEST_NAME}: {error}"))
        .and_then(|bytes| {
            serde_json::from_slice(&bytes)
                .map_err(|error| format!("{MANIFEST_NAME} is invalid: {error}"))
        })?;
    if manifest.schema != MANIFEST_SCHEMA || manifest.schema_version != SCHEMA_VERSION {
        return Err(format!("{MANIFEST_NAME} is not a build manifest"));
    }
    for file in list_files(path).map_err(|error| error.to_string())? {
        let name = file.path.rsplit('/').next().unwrap_or_default();
        if file.path != MANIFEST_NAME
            && !SYSTEM_FILES.contains(&name)
            && !manifest.files.contains(&file)
        {
            return Err(format!(
                "{:?} was added or changed after the build",
                file.path
            ));
        }
    }
    Ok(())
}

/// Parse one chart and return it in the format of `bmir import`, with its core
/// diagnostics as JSON. The chart is `None` when it is invalid.
pub fn normalize(chart: &[u8]) -> (Option<Vec<u8>>, String) {
    finish(read(chart).map_err(|error| vec![error.diagnostic()]))
}

/// Like [`normalize`] for an already parsed chart or its parse errors.
pub fn finish(chart: Result<Chart, Vec<Diagnostic>>) -> (Option<Vec<u8>>, String) {
    let (bytes, diagnostics) = match chart {
        Err(diagnostics) => (None, diagnostics),
        Ok(chart) => {
            let mut diagnostics = validate(&chart).diagnostics;
            let bytes = if has_errors(&diagnostics) {
                None
            } else {
                to_vec_pretty(&chart)
                    .map_err(|error| {
                        let location = Location::new().with_json_path("$");
                        diagnostics.push(plan_error(error.to_string()).with_location(location));
                    })
                    .ok()
            };
            (bytes, diagnostics)
        }
    };
    let lowering = Lowering {
        found: diagnostics
            .into_iter()
            .map(|diagnostic| Found {
                target: None,
                chart: Some(0),
                diagnostic,
            })
            .collect(),
        ..Lowering::default()
    };
    (bytes, lowering.json(&[], Vec::new()))
}
