use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use bmir_core::{Chart, Diagnostic, read};
use bmir_import::ImportOptions;

use crate::diagnostics::cli_error;

#[derive(Debug)]
pub(crate) struct LoadedChart {
    pub chart: Chart,
    /// Canonicalization is deliberately deferred to the publisher, which uses
    /// the requested `.bmir` parent rather than the target of a chart symlink.
    pub source_root: Option<PathBuf>,
    pub display_name: String,
    /// Import warnings; empty for native `.bmir` input.
    pub diagnostics: Vec<Diagnostic>,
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
    repair: bool,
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
            diagnostics: Vec::new(),
        });
    }
    let Some(format) = path
        .extension()
        .and_then(OsStr::to_str)
        .and_then(Format::from_extension)
    else {
        return Err(LoadFailure::Usage(vec![cli_error(
            "E_CLI_INPUT_SUFFIX",
            format!(
                "input {} needs one of the case-sensitive suffixes .bmir, .bmdsl, .osu, or .qua",
                path.display()
            ),
        )]));
    };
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
    let source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let (chart, diagnostics) = if format == Format::Bmir {
        let chart = read(BufReader::new(file))
            .map_err(|error| LoadFailure::Chart(vec![error.diagnostic()]))?;
        (chart, Vec::new())
    } else {
        let mut bytes = Vec::new();
        BufReader::new(file)
            .read_to_end(&mut bytes)
            .map_err(|error| {
                LoadFailure::Operational(vec![cli_error(
                    "E_CLI_INPUT_READ",
                    format!("cannot read chart {}: {error}", path.display()),
                )])
            })?;
        convert(format, &bytes, &source_root, repair).map_err(LoadFailure::Chart)?
    };
    Ok(LoadedChart {
        chart,
        source_root: Some(source_root),
        display_name: path.display().to_string(),
        diagnostics,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Format {
    Bmir,
    Dsl,
    Osu,
    Qua,
}

impl Format {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension {
            "bmir" => Some(Self::Bmir),
            "bmdsl" => Some(Self::Dsl),
            "osu" => Some(Self::Osu),
            "qua" => Some(Self::Qua),
            _ => None,
        }
    }
}

/// Convert a foreign chart whose referenced files live below `root`.
pub(crate) fn convert(
    format: Format,
    bytes: &[u8],
    root: &Path,
    repair: bool,
) -> Result<(Chart, Vec<Diagnostic>), Vec<Diagnostic>> {
    let text = String::from_utf8_lossy(bytes);
    let files = FileFinder::new(root);
    let find = |path: &str| files.find(path);
    let options = ImportOptions { repair };
    let imported = match format {
        Format::Bmir => {
            return read(bytes)
                .map(|chart| (chart, Vec::new()))
                .map_err(|error| vec![error.diagnostic()]);
        }
        Format::Dsl => return bmir_dsl::compile(&text).map(|chart| (chart, Vec::new())),
        Format::Osu => bmir_import::import_osu(&text, &find, options),
        Format::Qua => bmir_import::import_qua(&text, &find, options),
    };
    imported
        .map(|import| (import.chart, import.diagnostics))
        .map_err(|failure| failure.diagnostics)
}

/// Case-insensitive lookup below one directory. Both games run on
/// case-insensitive filesystems, so maps often disagree with their files.
struct FileFinder<'a> {
    root: &'a Path,
    /// Lowercase name to actual name for each visited directory.
    directories: RefCell<HashMap<String, HashMap<String, String>>>,
}

impl<'a> FileFinder<'a> {
    fn new(root: &'a Path) -> Self {
        Self {
            root,
            directories: RefCell::default(),
        }
    }

    fn find(&self, path: &str) -> Option<String> {
        self.exact(path).or_else(|| {
            // Samples may be stored in another audio format than referenced.
            let (stem, extension) = path.rsplit_once('.').unwrap_or((path, ""));
            let audio = ["wav", "ogg", "mp3"];
            if !extension.is_empty() && !audio.contains(&extension.to_lowercase().as_str()) {
                return None;
            }
            audio
                .iter()
                .find_map(|extension| self.exact(&format!("{stem}.{extension}")))
        })
    }

    fn exact(&self, path: &str) -> Option<String> {
        let mut found = String::new();
        for name in path.split('/') {
            if name.is_empty() || name == "." || name == ".." {
                return None;
            }
            let mut directories = self.directories.borrow_mut();
            let entries = directories.entry(found.clone()).or_insert_with(|| {
                std::fs::read_dir(self.root.join(&found))
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                    .map(|name| (name.to_lowercase(), name))
                    .collect()
            });
            let actual = entries.get(&name.to_lowercase())?;
            if !found.is_empty() {
                found.push('/');
            }
            found.push_str(actual);
        }
        self.root.join(&found).is_file().then_some(found)
    }
}
