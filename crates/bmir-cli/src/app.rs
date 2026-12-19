use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use bmir_core::{Diagnostic, validate};
use bmir_target::{
    DifficultyTenths, EmitOptions, LossCategory, LossPolicy, LoweringReport, OsuOptions,
    QuaverOptions, TargetOptions,
};
use clap::{ArgAction, ColorChoice, Parser, Subcommand};
use serde::Serialize;

use crate::backend::TargetChoice;
use crate::diagnostics::{
    JsonDiagnostic, JsonLocation, SCHEMA_VERSION, canonical, cli_error, has_errors,
    write_diagnostics_human, write_diagnostics_json, write_json_value,
};
use crate::input::{LoadFailure, load_chart};
use crate::inspect::{InspectJson, write_human as write_inspect_human};
use crate::parse_difficulty;
use crate::publish::{Publication, publish_emission};
use crate::target_json::TargetsJson;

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
        /// Input .bmir file. Compile does not accept stdin because assets are file-relative.
        input: PathBuf,
        /// Backend/target compatibility profile.
        #[arg(long, value_enum)]
        target: TargetChoice,
        /// New directory to create. It must not exist; there is intentionally no --force.
        #[arg(short = 'o', long = "output", value_name = "DIR")]
        output: PathBuf,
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
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, clap::ValueEnum)]
enum LossChoice {
    #[value(name = "drop-mines")]
    DropMines,
    #[value(name = "drop-scroll")]
    DropScroll,
}

impl From<LossChoice> for LossCategory {
    fn from(value: LossChoice) -> Self {
        match value {
            LossChoice::DropMines => Self::DropMines,
            LossChoice::DropScroll => Self::DropScroll,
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
            allow_loss,
            chart_stem,
            overall_difficulty,
            hp_drain_rate,
            json,
        } => compile_command(CompileArguments {
            input,
            target,
            output,
            allow_loss,
            chart_stem,
            overall_difficulty,
            hp_drain_rate,
            json,
        }),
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
    let loaded = match load_chart(input, stdin, true) {
        Ok(loaded) => loaded,
        Err(failure) => return load_failure("validate", json, failure),
    };
    let diagnostics = canonical(validate(&loaded.chart).diagnostics);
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
    let loaded = match load_chart(input, stdin, true) {
        Ok(loaded) => loaded,
        Err(failure) => return load_failure("inspect", json, failure),
    };
    let diagnostics = canonical(validate(&loaded.chart).diagnostics);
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
    input: PathBuf,
    target: TargetChoice,
    output: PathBuf,
    allow_loss: Vec<LossChoice>,
    chart_stem: Option<String>,
    overall_difficulty: Option<DifficultyTenths>,
    hp_drain_rate: Option<DifficultyTenths>,
    json: bool,
}

fn compile_command(arguments: CompileArguments) -> Reply {
    let CompileArguments {
        input,
        target,
        output,
        allow_loss,
        chart_stem,
        overall_difficulty,
        hp_drain_rate,
        json,
    } = arguments;
    let options = match make_emit_options(
        target,
        allow_loss,
        chart_stem,
        overall_difficulty,
        hp_drain_rate,
    ) {
        Ok(options) => options,
        Err(diagnostics) => {
            return diagnostic_failure("compile", json, EXIT_USAGE, diagnostics);
        }
    };
    let loaded = match load_chart(&input, &mut std::io::empty(), false) {
        Ok(loaded) => loaded,
        Err(failure) => return load_failure("compile", json, failure),
    };
    let core_diagnostics = validate(&loaded.chart).diagnostics;
    if has_errors(&core_diagnostics) {
        return diagnostic_failure("compile", json, EXIT_CHART_FAILURE, core_diagnostics);
    }
    let mut emission = match target.emit(&loaded.chart, &options) {
        Ok(emission) => emission,
        Err(failure) => {
            return diagnostic_failure(
                "compile",
                json,
                EXIT_CHART_FAILURE,
                canonical(
                    core_diagnostics
                        .into_iter()
                        .chain(failure.diagnostics)
                        .collect(),
                ),
            );
        }
    };
    emission.canonicalize();
    let diagnostics = canonical(
        core_diagnostics
            .into_iter()
            .chain(emission.diagnostics.iter().cloned())
            .collect(),
    );
    if has_errors(&diagnostics) {
        return diagnostic_failure("compile", json, EXIT_CHART_FAILURE, diagnostics);
    }
    let source_root = loaded
        .source_root
        .as_deref()
        .expect("compile never loads stdin");
    let publication = match publish_emission(source_root, &output, &emission) {
        Ok(publication) => publication,
        Err(diagnostics) => {
            return diagnostic_failure("compile", json, EXIT_CLI_FAILURE, diagnostics);
        }
    };
    if json {
        let report = CompileJson {
            schema: COMPILE_SCHEMA,
            schema_version: SCHEMA_VERSION,
            ok: true,
            target: target.as_str(),
            output_directory: output.display().to_string(),
            publication,
            lowering: JsonLoweringReport::new(&emission.report),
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

fn make_emit_options(
    target: TargetChoice,
    allow_loss: Vec<LossChoice>,
    chart_stem: Option<String>,
    overall_difficulty: Option<DifficultyTenths>,
    hp_drain_rate: Option<DifficultyTenths>,
) -> Result<EmitOptions, Vec<Diagnostic>> {
    if target == TargetChoice::QuaverV1 && (overall_difficulty.is_some() || hp_drain_rate.is_some())
    {
        return Err(vec![cli_error(
            "E_TARGET_OPTIONS",
            "--od/--overall-difficulty and --hp/--hp-drain-rate are only valid for osu-mania-v14 and overkey-osu-v1",
        )]);
    }
    let osu_options = || OsuOptions {
        hp_drain_rate: hp_drain_rate.unwrap_or_default(),
        overall_difficulty: overall_difficulty.unwrap_or_default(),
    };
    let target_options = match target {
        TargetChoice::OsuManiaV14 => TargetOptions::Osu(osu_options()),
        TargetChoice::QuaverV1 => TargetOptions::Quaver(QuaverOptions),
        TargetChoice::OverKeyOsuV1 => TargetOptions::OverKey(osu_options()),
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
            category: match record.category {
                LossCategory::DropMines => "drop-mines",
                LossCategory::DropScroll => "drop-scroll",
            },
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
    match failure {
        LoadFailure::Usage(diagnostics) => {
            diagnostic_failure(command, json, EXIT_USAGE, diagnostics)
        }
        LoadFailure::Operational(diagnostics) => {
            diagnostic_failure(command, json, EXIT_CLI_FAILURE, diagnostics)
        }
        LoadFailure::Chart(diagnostics) => {
            diagnostic_failure(command, json, EXIT_CHART_FAILURE, diagnostics)
        }
    }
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
