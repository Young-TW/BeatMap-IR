use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use bmir_core::{Chart, Diagnostic, to_vec_pretty};
use clap::Args;

use crate::app::{EXIT_CHART_FAILURE, EXIT_CLI_FAILURE, EXIT_USAGE, Failed, Written};
use crate::diagnostics::cli_error;
use crate::input::{Format, convert, load_chart};
use crate::publish::publish_directory;

/// Limit for all extracted files together, against decompression bombs.
const MAX_EXTRACTED_BYTES: u64 = 4 << 30;

#[derive(Debug, Args)]
pub(crate) struct ImportArguments {
    /// .osu, .qua, or .bmdsl file, or an .osz/.qp archive.
    input: PathBuf,
    /// New .bmir file beside the input, or a new directory for an archive.
    /// Defaults to the input name with a .bmir suffix, or without a suffix.
    #[arg(short = 'o', long = "output", value_name = "PATH")]
    output: Option<PathBuf>,
    /// Remove stacked notes and shorten overlapping holds instead of failing.
    #[arg(long)]
    repair: bool,
    /// Emit the versioned diagnostics document as JSON.
    #[arg(long)]
    pub json: bool,
}

fn failed(code: u8, name: &'static str, message: impl Into<String>) -> Failed {
    Failed {
        code,
        diagnostics: vec![cli_error(name, message)],
    }
}

pub(crate) fn run(arguments: &ImportArguments) -> Result<Written, Failed> {
    let extension = arguments
        .input
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    if matches!(extension, "osz" | "qp") {
        return archive(arguments);
    }
    if extension == "bmir" {
        return Err(failed(
            EXIT_USAGE,
            "E_CLI_INPUT_SUFFIX",
            "the input is already a .bmir file",
        ));
    }
    let loaded = load_chart(&arguments.input, &mut io::empty(), false, arguments.repair)?;
    let output = arguments
        .output
        .clone()
        .unwrap_or_else(|| arguments.input.with_extension("bmir"));
    write_chart(&loaded.chart, &arguments.input, &output)?;
    Ok(Written {
        message: format!("imported {}", output.display()),
        diagnostics: loaded.diagnostics,
    })
}

fn directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Write a new `.bmir` file. Asset paths are relative to the chart, so a chart
/// with assets must stay in the directory of its source.
pub(crate) fn write_chart(chart: &Chart, source: &Path, output: &Path) -> Result<(), Failed> {
    if output.extension().and_then(|extension| extension.to_str()) != Some("bmir") {
        return Err(failed(
            EXIT_USAGE,
            "E_CLI_OUTPUT_SUFFIX",
            format!("output {} must end in .bmir", output.display()),
        ));
    }
    let has_assets = chart.media.audio.is_some()
        || chart.media.background.is_some()
        || !chart.features.assets().is_empty()
        || !chart.extensions.is_empty();
    let same_directory = match (
        directory(source).canonicalize(),
        directory(output).canonicalize(),
    ) {
        (Ok(source), Ok(output)) => source == output,
        _ => false,
    };
    if has_assets && !same_directory {
        return Err(failed(
            EXIT_USAGE,
            "E_CLI_OUTPUT_DIRECTORY",
            format!(
                "{} references files relative to itself, so the output must be in {}",
                source.display(),
                directory(source).display()
            ),
        ));
    }
    let bytes = to_vec_pretty(chart).map_err(|error| {
        failed(
            EXIT_CHART_FAILURE,
            "E_CLI_CHART_WRITE",
            format!("cannot encode chart: {error}"),
        )
    })?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .and_then(|mut file| file.write_all(&bytes))
        .map_err(|error| {
            let name = if error.kind() == io::ErrorKind::AlreadyExists {
                "E_CLI_DEST_EXISTS"
            } else {
                "E_CLI_CHART_WRITE"
            };
            failed(
                EXIT_CLI_FAILURE,
                name,
                format!("cannot create {}: {error}", output.display()),
            )
        })
}

fn archive(arguments: &ImportArguments) -> Result<Written, Failed> {
    let input = &arguments.input;
    let output = arguments
        .output
        .clone()
        .unwrap_or_else(|| input.with_extension(""));
    let mut diagnostics = Vec::new();
    let mut count = 0;
    publish_directory(&output, |staging| {
        extract(input, staging).map_err(|error| {
            vec![cli_error(
                "E_CLI_ARCHIVE",
                format!("cannot extract {}: {error}", input.display()),
            )]
        })?;
        count = import_charts(staging, arguments.repair, &mut diagnostics)?;
        Ok(())
    })
    .map_err(|diagnostics| Failed {
        code: EXIT_CLI_FAILURE,
        diagnostics,
    })?;
    Ok(Written {
        message: format!("imported {count} chart(s) into {}", output.display()),
        diagnostics,
    })
}

fn extract(input: &Path, staging: &Path) -> io::Result<()> {
    let mut archive = zip::ZipArchive::new(File::open(input)?)?;
    let mut remaining = MAX_EXTRACTED_BYTES;
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        let unsafe_name = || io::Error::other(format!("unsafe entry name {:?}", entry.name()));
        // Some archives were created on Windows with backslash separators.
        let name = entry.name().replace('\\', "/");
        if name.ends_with('/') {
            continue;
        }
        let safe = !name.starts_with('/')
            && !name.contains([':', '\0'])
            && name
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..");
        if !safe || entry.is_symlink() {
            return Err(unsafe_name());
        }
        let path = staging.join(&name);
        fs::create_dir_all(path.parent().expect("an entry is below staging"))?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        let written = io::copy(&mut entry.take(remaining + 1), &mut file)?;
        remaining = remaining
            .checked_sub(written)
            .ok_or_else(|| io::Error::other("the archive is too large"))?;
    }
    Ok(())
}

/// Convert every chart at the top level of `directory`. Charts which cannot be
/// converted are reported; it is an error when none can.
fn import_charts(
    directory: &Path,
    repair: bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<usize, Vec<Diagnostic>> {
    let read_error = |error: io::Error| {
        vec![cli_error(
            "E_CLI_ARCHIVE",
            format!("cannot read extracted files: {error}"),
        )]
    };
    let mut paths = fs::read_dir(directory)
        .map_err(read_error)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()
        .map_err(read_error)?;
    paths.sort();
    let mut count = 0;
    for path in paths {
        let format = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_lowercase)
            .as_deref()
            .and_then(Format::from_extension);
        let Some(format @ (Format::Osu | Format::Qua)) = format else {
            continue;
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let bytes = fs::read(&path).map_err(read_error)?;
        let label = |mut found: Vec<Diagnostic>| {
            for diagnostic in &mut found {
                diagnostic.message = format!("{name}: {}", diagnostic.message);
            }
            found
        };
        match convert(format, &bytes, directory, repair) {
            Ok((chart, found)) => {
                diagnostics.extend(label(found));
                write_chart(&chart, &path, &path.with_extension("bmir"))
                    .map_err(|failed| label(failed.diagnostics))?;
                count += 1;
            }
            Err(found) => {
                let mut found = label(found);
                for diagnostic in &mut found {
                    diagnostic.severity = bmir_core::Severity::Warning;
                }
                diagnostics.extend(found);
            }
        }
    }
    if count == 0 {
        let mut found = std::mem::take(diagnostics);
        found.push(cli_error(
            "E_CLI_ARCHIVE_EMPTY",
            "the archive contains no chart which can be imported",
        ));
        return Err(found);
    }
    Ok(count)
}
