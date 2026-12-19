use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use bmir_core::{Chart, Diagnostic, read};

use crate::diagnostics::cli_error;

#[derive(Debug)]
pub(crate) struct LoadedChart {
    pub chart: Chart,
    /// Canonicalization is deliberately deferred to the publisher, which uses
    /// the requested `.bmir` parent rather than the target of a chart symlink.
    pub source_root: Option<PathBuf>,
    pub display_name: String,
}

#[derive(Debug)]
pub(crate) enum LoadFailure {
    Usage(Vec<Diagnostic>),
    Operational(Vec<Diagnostic>),
    Chart(Vec<Diagnostic>),
}

pub(crate) fn load_chart(
    path: &Path,
    stdin: &mut dyn Read,
    stdin_allowed: bool,
) -> Result<LoadedChart, LoadFailure> {
    if path == Path::new("-") {
        if !stdin_allowed {
            return Err(LoadFailure::Usage(vec![cli_error(
                "E_CLI_COMPILE_STDIN",
                "compile requires a .bmir file because assets are resolved beside that file; stdin is supported by validate and inspect",
            )]));
        }
        let chart = read(BufReader::new(stdin))
            .map_err(|error| LoadFailure::Chart(vec![error.diagnostic()]))?;
        return Ok(LoadedChart {
            chart,
            source_root: None,
            display_name: "<stdin>".to_owned(),
        });
    }
    if path.extension() != Some(OsStr::new("bmir")) {
        return Err(LoadFailure::Usage(vec![cli_error(
            "E_CLI_INPUT_SUFFIX",
            format!(
                "input {} does not have the required case-sensitive .bmir suffix",
                path.display()
            ),
        )]));
    }
    let file = File::open(path).map_err(|error| {
        LoadFailure::Operational(vec![cli_error(
            "E_CLI_INPUT_OPEN",
            format!("cannot open chart {}: {error}", path.display()),
        )])
    })?;
    let metadata = file.metadata().map_err(|error| {
        LoadFailure::Operational(vec![cli_error(
            "E_CLI_INPUT_READ",
            format!("cannot inspect chart {}: {error}", path.display()),
        )])
    })?;
    if !metadata.is_file() {
        return Err(LoadFailure::Operational(vec![cli_error(
            "E_CLI_INPUT_NOT_REGULAR",
            format!("chart {} is not a regular file", path.display()),
        )]));
    }
    let chart =
        read(BufReader::new(file)).map_err(|error| LoadFailure::Chart(vec![error.diagnostic()]))?;
    Ok(LoadedChart {
        chart,
        source_root: Some(
            path.parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf(),
        ),
        display_name: path.display().to_string(),
    })
}
