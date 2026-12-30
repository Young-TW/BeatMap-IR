use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use bmir_core::{Diagnostic, validate};
use bmir_target::{
    DifficultyTenths, Emission, EmitOptions, LossCategory, LossPolicy, LoweringReport, OsuOptions,
};
use clap::{ArgAction, ColorChoice, Parser, Subcommand};
use serde::Serialize;

use crate::backend::TargetChoice;
use crate::diagnostics::{
    JsonDiagnostic, JsonLocation, SCHEMA_VERSION, canonical, cli_error, has_errors,
    write_diagnostics_human, write_diagnostics_json, write_json_value,
};
use crate::import::ImportArguments;
use crate::input::{LoadFailure, load_chart};
use crate::inspect::{InspectJson, write_human as write_inspect_human};
use crate::parse_difficulty;
use crate::publish::{OutputKind, Publication, publish_emissions};
use crate::target_json::TargetsJson;
use crate::transform::TransformArguments;

pub const EXIT_SUCCESS: u8 = 0;
pub const EXIT_CHART_FAILURE: u8 = 1;
pub const EXIT_USAGE: u8 = 2;
pub const EXIT_CLI_FAILURE: u8 = 3;

const COMPILE_SCHEMA: &str = "bmir-cli-compile";

#[derive(Debug, Parser)]
#[command(
    name = "bmir",
    version,
    about = "Validate, inspect, and compile BMIR charts",
    color = ColorChoice::Never,
    subcommand_required = true,
    arg_required_else_help = true
)]
struct CommandLine {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Parse and semantically validate one BMIR chart.
    Validate {
        /// Input .bmir file, or - to read UTF-8 JSON from stdin.
        input: PathBuf,
        /// Emit the versioned diagnostics document as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show target-neutral chart counts, timeline bounds, and core warnings.
    Inspect {
        /// Input .bmir file, or - to read UTF-8 JSON from stdin.
        input: PathBuf,
        /// Emit the versioned inspection document as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List every complete static target capability descriptor.
    Targets {
        /// Emit descriptors as deterministic JSON.
        #[arg(long)]
        json: bool,
    },
    /// Lower a chart and atomically publish a new bundle directory.
    Compile {
        /// Input .bmir, .osu, .qua, or .bmdsl files; several become one map set.
        /// Compile does not accept stdin because assets are file-relative.
        #[arg(required = true)]
        input: Vec<PathBuf>,
        /// Backend/target compatibility profile.
        #[arg(long, value_enum)]
        target: TargetChoice,
        /// New directory to create. It must not exist; there is intentionally no --force.
        #[arg(short = 'o', long = "output", value_name = "PATH")]
        output: PathBuf,
        /// Create one .osz or .qp file at the output path instead of a directory.
        #[arg(long)]
        archive: bool,
        /// Remove stacked notes and shorten overlapping holds in imported files.
        #[arg(long)]
        repair: bool,
        /// Explicitly permit one semantic loss category (repeatable).
        #[arg(long = "allow-loss", value_enum, action = ArgAction::Append)]
        allow_loss: Vec<LossChoice>,
        /// Explicit output chart basename without the target extension.
        #[arg(long, value_name = "STEM")]
        chart_stem: Option<String>,
        /// Overall difficulty: exact unsigned decimal 0.0..=10.0 in 0.1 steps.
        #[arg(
            long = "od",
            visible_alias = "overall-difficulty",
            value_name = "DECIMAL",
            value_parser = parse_difficulty
        )]
        overall_difficulty: Option<DifficultyTenths>,
        /// HP drain rate: exact unsigned decimal 0.0..=10.0 in 0.1 steps.
        #[arg(
            long = "hp",
            visible_alias = "hp-drain-rate",
            value_name = "DECIMAL",
            value_parser = parse_difficulty
        )]
        hp_drain_rate: Option<DifficultyTenths>,
        /// Emit a versioned compile report and diagnostics as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Convert .osu, .qua, or .bmdsl files, or whole .osz/.qp archives, to .bmir.
    Import(ImportArguments),
    /// Apply explicit chart transforms and write a new .bmir file.
    Transform(TransformArguments),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, clap::ValueEnum)]
enum LossChoice {
    #[value(name = "drop-mines")]
    DropMines,
    #[value(name = "drop-scroll")]
    DropScroll,
    #[value(name = "clamp-scroll")]
    ClampScroll,
}

impl From<LossChoice> for LossCategory {
    fn from(value: LossChoice) -> Self {
        match value {
            LossChoice::DropMines => Self::DropMines,
            LossChoice::DropScroll => Self::DropScroll,
            LossChoice::ClampScroll => Self::ClampScroll,
        }
    }
}

#[derive(Debug, Default)]
struct Reply {
    code: u8,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Reply {
    fn stdout(code: u8, bytes: Vec<u8>) -> Self {
        Self {
            code,
            stdout: bytes,
            stderr: Vec::new(),
        }
    }

    fn stderr(code: u8, bytes: Vec<u8>) -> Self {
        Self {
            code,
            stdout: Vec::new(),
            stderr: bytes,
        }
    }
}

/// Run with injectable standard streams. This does not catch process aborts or
/// protect against power loss; all filesystem guarantees live in `publish`.
pub fn run_from<I, T>(
    arguments: I,
    mut stdin: impl Read,
    mut stdout: impl Write,
    mut stderr: impl Write,
) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let command_line = match CommandLine::try_parse_from(arguments) {
        Ok(command_line) => command_line,
        Err(error) => {
            let use_stderr = error.use_stderr();
            let code = if error.exit_code() == 0 {
                EXIT_SUCCESS
            } else {
                EXIT_USAGE
            };
            let bytes = error.to_string().into_bytes();
            let write_result = if use_stderr {
                stderr.write_all(&bytes)
            } else {
                stdout.write_all(&bytes)
            };
            return if write_result.is_ok() {
                code
            } else {
                EXIT_CLI_FAILURE
            };
        }
    };
    let reply = match command_line.command {
        Command::Validate { input, json } => validate_command(&input, json, &mut stdin),
        Command::Inspect { input, json } => inspect_command(&input, json, &mut stdin),
        Command::Targets { json } => targets_command(json),
        Command::Compile {
            input,
            target,
            output,
            archive,
            repair,
            allow_loss,
            chart_stem,
            overall_difficulty,
            hp_drain_rate,
            json,
        } => compile_command(CompileArguments {
            input,
            target,
            output,
            archive,
            repair,
            allow_loss,
            chart_stem,
            overall_difficulty,
            hp_drain_rate,
            json,
        }),
        Command::Import(arguments) => {
            let json = arguments.json;
            report("import", json, crate::import::run(&arguments))
        }
        Command::Transform(arguments) => {
            let json = arguments.json;
            report("transform", json, crate::transform::run(&arguments))
        }
    };
    if let Err(error) = stdout
        .write_all(&reply.stdout)
        .and_then(|()| stdout.flush())
    {
        let diagnostic = cli_error(
            "E_CLI_STDOUT",
            format!("cannot write standard output: {error}"),
        );
        let mut emergency = Vec::new();
        let _ = write_diagnostics_human(&mut emergency, &[diagnostic]);
        let _ = stderr.write_all(&emergency);
        return EXIT_CLI_FAILURE;
    }
    if stderr
        .write_all(&reply.stderr)
        .and_then(|()| stderr.flush())
        .is_err()
    {
        return EXIT_CLI_FAILURE;
    }
    reply.code
}

fn validate_command(input: &Path, json: bool, stdin: &mut dyn Read) -> Reply {
    let loaded = match load_chart(input, stdin, true, false) {
        Ok(loaded) => loaded,
        Err(failure) => return load_failure("validate", json, failure),
    };
    let mut diagnostics = validate(&loaded.chart).diagnostics;
    diagnostics.extend(loaded.diagnostics.iter().cloned());
    let diagnostics = canonical(diagnostics);
    if has_errors(&diagnostics) {
        return diagnostic_failure("validate", json, EXIT_CHART_FAILURE, diagnostics);
    }
    if json {
        match diagnostics_json_bytes("validate", true, &diagnostics) {
            Ok(bytes) => Reply::stdout(EXIT_SUCCESS, bytes),
            Err(error) => serialization_failure("validate", &error),
        }
    } else {
        let mut stdout = Vec::new();
        writeln!(&mut stdout, "valid: {}", loaded.display_name).expect("Vec cannot fail");
        Reply {
            code: EXIT_SUCCESS,
            stdout,
            stderr: human_diagnostics(&diagnostics),
        }
    }
}

fn inspect_command(input: &Path, json: bool, stdin: &mut dyn Read) -> Reply {
    let loaded = match load_chart(input, stdin, true, false) {
        Ok(loaded) => loaded,
        Err(failure) => return load_failure("inspect", json, failure),
    };
    let mut diagnostics = validate(&loaded.chart).diagnostics;
    diagnostics.extend(loaded.diagnostics.iter().cloned());
    let diagnostics = canonical(diagnostics);
    if has_errors(&diagnostics) {
        return diagnostic_failure("inspect", json, EXIT_CHART_FAILURE, diagnostics);
    }
    if json {
        let report = InspectJson::new(&loaded.chart, &loaded.display_name, &diagnostics);
        json_success("inspect", &report)
    } else {
        let mut stdout = Vec::new();
        write_inspect_human(&mut stdout, &loaded.chart, &loaded.display_name)
            .expect("Vec cannot fail");
        Reply {
            code: EXIT_SUCCESS,
            stdout,
            stderr: human_diagnostics(&diagnostics),
        }
    }
}

fn targets_command(json: bool) -> Reply {
    let mut descriptors = TargetChoice::ALL
        .into_iter()
        .map(TargetChoice::descriptor)
        .collect::<Vec<_>>();
    descriptors.sort_by(|left, right| {
        left.id
            .as_str()
            .as_bytes()
            .cmp(right.id.as_str().as_bytes())
    });
    if json {
        let references = descriptors.iter().collect::<Vec<_>>();
        json_success("targets", &TargetsJson::new(&references))
    } else {
        let mut stdout = Vec::new();
        for descriptor in &descriptors {
            writeln!(
                &mut stdout,
                "{}\textension={}\tbackend-version={}\tprofile={}",
                descriptor.id, descriptor.extension, descriptor.backend_version, descriptor.profile
            )
            .expect("Vec cannot fail");
        }
        Reply::stdout(EXIT_SUCCESS, stdout)
    }
}

struct CompileArguments {
    input: Vec<PathBuf>,
    target: TargetChoice,
    output: PathBuf,
    archive: bool,
    repair: bool,
    allow_loss: Vec<LossChoice>,
    chart_stem: Option<String>,
    overall_difficulty: Option<DifficultyTenths>,
    hp_drain_rate: Option<DifficultyTenths>,
    json: bool,
}

/// Successful result of a command which only writes files.
pub(crate) struct Written {
    pub message: String,
    pub diagnostics: Vec<Diagnostic>,
}

/// Failed command with its exit code.
pub(crate) struct Failed {
    pub code: u8,
    pub diagnostics: Vec<Diagnostic>,
}

impl From<LoadFailure> for Failed {
    fn from(failure: LoadFailure) -> Self {
        let (code, diagnostics) = match failure {
            LoadFailure::Usage(diagnostics) => (EXIT_USAGE, diagnostics),
            LoadFailure::Operational(diagnostics) => (EXIT_CLI_FAILURE, diagnostics),
            LoadFailure::Chart(diagnostics) => (EXIT_CHART_FAILURE, diagnostics),
        };
        Self { code, diagnostics }
    }
}

fn report(command: &str, json: bool, result: Result<Written, Failed>) -> Reply {
    match result {
        Err(failed) => diagnostic_failure(command, json, failed.code, failed.diagnostics),
        Ok(written) => {
            let diagnostics = canonical(written.diagnostics);
            if json {
                match diagnostics_json_bytes(command, true, &diagnostics) {
                    Ok(bytes) => Reply::stdout(EXIT_SUCCESS, bytes),
                    Err(error) => serialization_failure(command, &error),
                }
            } else {
                Reply {
                    code: EXIT_SUCCESS,
                    stdout: format!("{}\n", written.message).into_bytes(),
                    stderr: human_diagnostics(&diagnostics),
                }
            }
        }
    }
}

fn compile_command(arguments: CompileArguments) -> Reply {
    let json = arguments.json;
    let target = arguments.target;
    let output = arguments.output.clone();
    let compiled = match compile(arguments) {
        Ok(compiled) => compiled,
        Err(failed) => {
            return diagnostic_failure("compile", json, failed.code, failed.diagnostics);
        }
    };
    let Compiled {
        inputs,
        publication,
        lowering,
        diagnostics,
    } = compiled;
    if json {
        let report = CompileJson {
            schema: COMPILE_SCHEMA,
            schema_version: SCHEMA_VERSION,
            ok: true,
            target: target.as_str(),
            inputs,
            output_directory: output.display().to_string(),
            publication,
            lowering: JsonLoweringReport::new(&lowering),
            diagnostics: diagnostics.iter().map(JsonDiagnostic::from).collect(),
        };
        json_success("compile", &report)
    } else {
        let mut stdout = Vec::new();
        writeln!(
            &mut stdout,
            "compiled {} -> {} ({} files)",
            target.as_str(),
            output.display(),
            publication.total_files()
        )
        .expect("Vec cannot fail");
        Reply {
            code: EXIT_SUCCESS,
            stdout,
            stderr: human_diagnostics(&diagnostics),
        }
    }
}

struct Compiled {
    inputs: Vec<String>,
    publication: Publication,
    lowering: LoweringReport,
    diagnostics: Vec<Diagnostic>,
}

fn usage(code: &'static str, message: impl Into<String>) -> Failed {
    Failed {
        code: EXIT_USAGE,
        diagnostics: vec![cli_error(code, message)],
    }
}

struct CompiledOne {
    name: String,
    root: PathBuf,
    emission: Emission,
    diagnostics: Vec<Diagnostic>,
}

/// Lower one input. `chart_names` holds the lowercase names already in use.
fn compile_one(
    path: &Path,
    target: TargetChoice,
    options: &EmitOptions,
    repair: bool,
    chart_names: &mut BTreeSet<String>,
) -> Result<CompiledOne, Failed> {
    let failed = |diagnostics| Failed {
        code: EXIT_CHART_FAILURE,
        diagnostics,
    };
    let loaded = load_chart(path, &mut std::io::empty(), false, repair)?;
    let mut diagnostics = loaded.diagnostics;
    diagnostics.extend(validate(&loaded.chart).diagnostics);
    if has_errors(&diagnostics) {
        return Err(failed(diagnostics));
    }
    let mut emission = match target.emit(&loaded.chart, options) {
        Ok(emission) => emission,
        Err(failure) => {
            diagnostics.extend(failure.diagnostics);
            return Err(failed(diagnostics));
        }
    };
    // Names such as "Hyper" and "Hyper+" become equal in safe filenames.
    let name = emission.files[0].path.as_str().to_owned();
    if !chart_names.insert(name.to_lowercase()) {
        let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
        let stem: String = stem.chars().take(110).collect();
        let mut number = 2;
        while !chart_names.insert(format!("{stem}-{number}.{extension}").to_lowercase()) {
            number += 1;
        }
        let options = EmitOptions {
            chart_stem: Some(format!("{stem}-{number}")),
            ..options.clone()
        };
        emission = target
            .emit(&loaded.chart, &options)
            .map_err(|failure| failed(failure.diagnostics))?;
    }
    emission.canonicalize();
    diagnostics.extend(emission.diagnostics.iter().cloned());
    Ok(CompiledOne {
        name: loaded.display_name,
        root: loaded.source_root.expect("compile never loads stdin"),
        emission,
        diagnostics,
    })
}

fn compile(arguments: CompileArguments) -> Result<Compiled, Failed> {
    let CompileArguments {
        input: paths,
        target,
        output,
        archive,
        repair,
        allow_loss,
        chart_stem,
        overall_difficulty,
        hp_drain_rate,
        json: _,
    } = arguments;
    if paths.len() > 1 && chart_stem.is_some() {
        return Err(usage(
            "E_CLI_CHART_STEM",
            "--chart-stem names one chart and cannot be used with several inputs",
        ));
    }
    let extension = target.archive_extension();
    if archive && output.extension() != Some(std::ffi::OsStr::new(extension)) {
        return Err(usage(
            "E_CLI_ARCHIVE_SUFFIX",
            format!(
                "--archive output for {} must end in .{extension}",
                target.as_str()
            ),
        ));
    }
    let options = make_emit_options(
        target,
        allow_loss,
        chart_stem,
        overall_difficulty,
        hp_drain_rate,
    )
    .map_err(|diagnostics| Failed {
        code: EXIT_USAGE,
        diagnostics,
    })?;

    let mut inputs = Vec::new();
    let mut chart_names = BTreeSet::new();
    let mut emissions = Vec::new();
    let mut lowering = LoweringReport::default();
    let mut diagnostics = Vec::new();
    for path in &paths {
        // With several inputs a chart location alone would be ambiguous.
        let label = |found: &mut Vec<Diagnostic>| {
            if paths.len() > 1 {
                for diagnostic in found {
                    diagnostic.message = format!("{}: {}", path.display(), diagnostic.message);
                }
            }
        };
        let mut one = compile_one(path, target, &options, repair, &mut chart_names).map_err(
            |mut failed| {
                label(&mut failed.diagnostics);
                failed
            },
        )?;
        label(&mut one.diagnostics);
        diagnostics.extend(one.diagnostics);
        let report = &one.emission.report;
        lowering.losses.extend(report.losses.iter().cloned());
        lowering
            .quantization
            .merge_assign(report.quantization)
            .map_err(|error| usage("E_TARGET_NUMERIC_RANGE", error.to_string()))?;
        inputs.push(one.name);
        emissions.push((one.root, one.emission));
    }
    lowering.canonicalize();
    let kind = if archive {
        OutputKind::Archive
    } else {
        OutputKind::Directory
    };
    let publication =
        publish_emissions(&emissions, &output, kind).map_err(|diagnostics| Failed {
            code: EXIT_CLI_FAILURE,
            diagnostics,
        })?;
    Ok(Compiled {
        inputs,
        publication,
        lowering,
        diagnostics: canonical(diagnostics),
    })
}

fn make_emit_options(
    target: TargetChoice,
    allow_loss: Vec<LossChoice>,
    chart_stem: Option<String>,
    overall_difficulty: Option<DifficultyTenths>,
    hp_drain_rate: Option<DifficultyTenths>,
) -> Result<EmitOptions, Vec<Diagnostic>> {
    let Some(target_options) = target.options(OsuOptions {
        hp_drain_rate,
        overall_difficulty,
    }) else {
        return Err(vec![cli_error(
            "E_TARGET_OPTIONS",
            "--od/--overall-difficulty and --hp/--hp-drain-rate are only valid for targets which write .osu files",
        )]);
    };
    Ok(EmitOptions {
        chart_stem,
        loss_policy: LossPolicy {
            allowed: allow_loss
                .into_iter()
                .map(LossCategory::from)
                .collect::<BTreeSet<_>>(),
        },
        target: target_options,
    })
}

#[derive(Debug, Serialize)]
struct CompileJson<'a> {
    schema: &'static str,
    schema_version: &'static str,
    ok: bool,
    target: &'static str,
    inputs: Vec<String>,
    output_directory: String,
    publication: Publication,
    lowering: JsonLoweringReport,
    diagnostics: Vec<JsonDiagnostic<'a>>,
}

#[derive(Debug, Serialize)]
struct JsonLoweringReport {
    losses: Vec<JsonLossRecord>,
    quantization: JsonQuantization,
}

impl JsonLoweringReport {
    fn new(report: &LoweringReport) -> Self {
        Self {
            losses: report.losses.iter().map(JsonLossRecord::from).collect(),
            quantization: JsonQuantization {
                object_time_values_changed: report.quantization.object_time_values_changed,
                control_time_values_changed: report.quantization.control_time_values_changed,
                non_time_numeric_values_changed: report
                    .quantization
                    .non_time_numeric_values_changed,
            },
        }
    }
}

#[derive(Debug, Serialize)]
struct JsonLossRecord {
    category: &'static str,
    object_ids: Vec<String>,
    locations: Vec<JsonLocation>,
}

impl From<&bmir_target::LossRecord> for JsonLossRecord {
    fn from(record: &bmir_target::LossRecord) -> Self {
        Self {
            category: record.category.as_str(),
            object_ids: record
                .object_ids
                .iter()
                .map(|id| id.get().to_string())
                .collect(),
            locations: record.locations.iter().map(JsonLocation::from).collect(),
        }
    }
}

#[allow(clippy::struct_field_names)] // These are stable LoweringReport wire-field names.
#[derive(Debug, Serialize)]
struct JsonQuantization {
    object_time_values_changed: u64,
    control_time_values_changed: u64,
    non_time_numeric_values_changed: u64,
}

fn load_failure(command: &str, json: bool, failure: LoadFailure) -> Reply {
    let failed = Failed::from(failure);
    diagnostic_failure(command, json, failed.code, failed.diagnostics)
}

fn diagnostic_failure(command: &str, json: bool, code: u8, diagnostics: Vec<Diagnostic>) -> Reply {
    let diagnostics = canonical(diagnostics);
    if json {
        match diagnostics_json_bytes(command, false, &diagnostics) {
            Ok(bytes) => Reply::stderr(code, bytes),
            Err(error) => serialization_failure(command, &error),
        }
    } else {
        Reply::stderr(code, human_diagnostics(&diagnostics))
    }
}

fn serialization_failure(command: &str, error: &serde_json::Error) -> Reply {
    diagnostic_failure(
        command,
        false,
        EXIT_CLI_FAILURE,
        vec![cli_error(
            "E_CLI_JSON_SERIALIZE",
            format!("cannot serialize command result: {error}"),
        )],
    )
}

fn json_success(command: &str, value: &impl Serialize) -> Reply {
    let mut bytes = Vec::new();
    match write_json_value(&mut bytes, value) {
        Ok(()) => Reply::stdout(EXIT_SUCCESS, bytes),
        Err(error) => serialization_failure(command, &error),
    }
}

fn diagnostics_json_bytes(
    command: &str,
    ok: bool,
    diagnostics: &[Diagnostic],
) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = Vec::new();
    write_diagnostics_json(&mut bytes, command, ok, diagnostics).map_err(serde_json::Error::io)?;
    Ok(bytes)
}

fn human_diagnostics(diagnostics: &[Diagnostic]) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_diagnostics_human(&mut bytes, diagnostics).expect("Vec cannot fail");
    bytes
}
