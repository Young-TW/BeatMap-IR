// Core diagnostics are deliberately propagated with their full locations rather
// than hidden behind an additional allocation and error wrapper.
#![allow(clippy::result_large_err)]

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bmir_core::{Diagnostic, OutputPath, validate_output_path};
use bmir_target::{AssetBinding, Emission, OutputFile};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::{Builder, TempDir};
use unicode_normalization::UnicodeNormalization;

use crate::diagnostics::{canonical, cli_error};

/// Where the assets of an emission are read from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetRoot {
    directory: PathBuf,
    /// Contents by asset path; these take precedence over files.
    memory: Arc<BTreeMap<String, Vec<u8>>>,
}

impl AssetRoot {
    pub fn new(directory: PathBuf, memory: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            directory,
            memory: Arc::new(memory),
        }
    }
}

impl From<PathBuf> for AssetRoot {
    fn from(directory: PathBuf) -> Self {
        Self::new(directory, BTreeMap::new())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PlannedAsset {
    source_path: String,
    declared_sha256: Option<String>,
    output_path: OutputPath,
}

#[derive(Debug)]
struct PreparedAsset {
    plan: PlannedAsset,
    source: File,
    size: u64,
    sha256: [u8; 32],
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PublishedFile {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Publication {
    pub files: Vec<PublishedFile>,
    pub assets: Vec<PublishedFile>,
}

impl Publication {
    pub fn total_files(&self) -> usize {
        self.files.len() + self.assets.len()
    }
}

/// How a verified staging directory becomes the final output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputKind {
    Directory,
    /// One zip file, as used by `.osz` and `.qp`.
    Archive,
}

/// Resolve, preflight, stage, verify, and no-replace publish entire emissions.
/// Each emission has its own asset root. No final destination is created before
/// the last operation in this function.
///
/// # Errors
///
/// Returns why nothing was published.
pub fn publish_emissions(
    emissions: &[(AssetRoot, Emission)],
    destination: &Path,
    kind: OutputKind,
) -> Result<Publication, Vec<Diagnostic>> {
    ensure_platform_supported()?;
    let mut files = Vec::new();
    let mut assets: Vec<(AssetRoot, PlannedAsset)> = Vec::new();
    for (root, emission) in emissions {
        files.extend(emission.files.iter().cloned());
        for binding in &emission.assets {
            let plan = planned_asset(binding)?;
            // Difficulties of one song normally share their audio and images.
            let same = |(other_root, other): &(AssetRoot, PlannedAsset)| {
                other_root == root
                    && other.source_path == plan.source_path
                    && other.output_path == plan.output_path
                    && other.declared_sha256 == plan.declared_sha256
            };
            if !assets.iter().any(same) {
                assets.push((root.clone(), plan));
            }
        }
    }
    let destination = Destination::preflight(destination)?;
    preflight_output_namespace(&files, assets.iter().map(|(_, plan)| plan))?;

    // A complete all-source plan is made before a staging directory exists.
    // In particular, failure of the second of two assets cannot leave staging.
    let prepared_assets = preflight_assets(assets)?;
    publish_prepared(destination, files, prepared_assets, kind)
}

/// Let `fill` write a staging directory, then publish it at `destination`.
///
/// # Errors
///
/// Returns the errors of `fill` or why nothing was published.
pub fn publish_directory(
    destination: &Path,
    fill: impl FnOnce(&Path) -> Result<(), Vec<Diagnostic>>,
) -> Result<(), Vec<Diagnostic>> {
    ensure_platform_supported()?;
    let destination = Destination::preflight(destination)?;
    let staging = staging_beside(&destination)?;
    fill(staging.path())?;
    atomic_no_replace_rename(&destination, staging.path()).map_err(|error| vec![error])?;
    let _published_path = staging.keep();
    Ok(())
}

/// Like [`publish_directory`], but an existing destination which `replaceable`
/// accepts is exchanged with the new directory and then removed.
///
/// # Errors
///
/// Returns the errors of `fill` or `replaceable`, or why nothing was published.
pub fn publish_or_replace_directory(
    destination: &Path,
    replaceable: impl Fn(&Path) -> Result<(), String>,
    fill: impl FnOnce(&Path) -> Result<(), Vec<Diagnostic>>,
) -> Result<(), Vec<Diagnostic>> {
    ensure_platform_supported()?;
    let opened = Destination::open(destination)?;
    if fs::symlink_metadata(&opened.path).is_err() {
        return publish_directory(destination, fill);
    }
    let check = || {
        replaceable(&opened.path).map_err(|reason| {
            vec![cli_error(
                "E_CLI_DEST_MODIFIED",
                format!("will not replace {}: {reason}", opened.path.display()),
            )]
        })
    };
    check()?;
    let staging = staging_beside(&opened)?;
    fill(staging.path())?;
    // Filling can take a while; do not discard files added meanwhile.
    check()?;
    atomic_exchange(&opened, staging.path()).map_err(|error| vec![error])
    // Dropping `staging` removes the previous contents, which now live there.
}

/// Copy verified assets below `directory`, keeping their relative paths.
pub(crate) fn stage_assets(
    directory: &Path,
    root: &AssetRoot,
    bindings: &[AssetBinding],
) -> Result<(), Vec<Diagnostic>> {
    let mut plans = Vec::new();
    for binding in bindings {
        plans.push((root.clone(), planned_asset(binding)?));
    }
    for mut asset in preflight_assets(plans)? {
        let path = directory.join(&asset.plan.source_path);
        let mut copy = || -> io::Result<()> {
            fs::create_dir_all(path.parent().expect("an asset is below the root"))?;
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            io::copy(&mut asset.source, &mut output)?;
            output.flush()?;
            if hash_reader(File::open(&path)?)? == asset.sha256 {
                Ok(())
            } else {
                Err(io::Error::other("the copy failed verification"))
            }
        };
        copy().map_err(|error| {
            vec![output_cli_error(
                "E_CLI_STAGING_WRITE",
                format!("cannot copy asset {:?}: {error}", asset.plan.source_path),
                &asset.plan.output_path,
            )]
        })?;
    }
    Ok(())
}

/// Every regular file below `directory`, sorted by its `/`-separated path.
///
/// # Errors
///
/// Fails for entries which are neither files nor directories.
pub(crate) fn list_files(directory: &Path) -> io::Result<Vec<PublishedFile>> {
    fn visit(directory: &Path, prefix: &str, files: &mut Vec<PublishedFile>) -> io::Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name();
            let path = format!("{prefix}{}", name.to_string_lossy());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                visit(&entry.path(), &format!("{path}/"), files)?;
            } else if kind.is_file() {
                files.push(PublishedFile {
                    path,
                    bytes: entry.metadata()?.len(),
                    sha256: hex(&hash_reader(File::open(entry.path())?)?),
                });
            } else {
                return Err(io::Error::other(format!("{path:?} is not a regular file")));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    visit(directory, "", &mut files)?;
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(files)
}

fn staging_beside(destination: &Destination) -> Result<TempDir, Vec<Diagnostic>> {
    Builder::new()
        .prefix(".bmir-staging-")
        .tempdir_in(&destination.parent_path)
        .map_err(|error| {
            vec![cli_error(
                "E_CLI_STAGING_CREATE",
                format!(
                    "cannot create a unique staging directory beside {}: {error}",
                    destination.path.display()
                ),
            )]
        })
}

fn planned_asset(binding: &AssetBinding) -> Result<PlannedAsset, Vec<Diagnostic>> {
    let source = &binding.source;
    validate_asset_path(&source.path).map_err(|message| {
        vec![output_cli_error(
            "E_CLI_ASSET_PATH",
            message,
            &binding.output_path,
        )]
    })?;
    if let Some(checksum) = &source.sha256 {
        decode_sha256(checksum).map_err(|message| {
            vec![output_cli_error(
                "E_CLI_ASSET_CHECKSUM",
                message,
                &binding.output_path,
            )]
        })?;
    }
    Ok(PlannedAsset {
        source_path: source.path.clone(),
        declared_sha256: source.sha256.clone(),
        output_path: binding.output_path.clone(),
    })
}

fn output_cli_error(
    code: &'static str,
    message: impl Into<String>,
    path: &OutputPath,
) -> Diagnostic {
    use bmir_core::Location;
    cli_error(code, message).with_location(Location::new().with_output_path(path.clone()))
}

#[allow(clippy::unnecessary_wraps)] // The unsupported-host cfg branch can fail.
fn ensure_platform_supported() -> Result<(), Vec<Diagnostic>> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    {
        Err(vec![cli_error(
            "E_CLI_PUBLISH_UNSUPPORTED",
            "this platform has no supported atomic no-replace directory rename; no destination was created",
        )])
    }
}

#[derive(Debug)]
struct Destination {
    parent_path: PathBuf,
    parent: File,
    name: String,
    path: PathBuf,
}

impl Destination {
    fn preflight(requested: &Path) -> Result<Self, Vec<Diagnostic>> {
        let destination = Self::open(requested)?;
        destination.check_absent()?;
        destination.check_case_equivalent_sibling()?;
        Ok(destination)
    }

    /// Resolve the parent directory without looking at the destination itself.
    fn open(requested: &Path) -> Result<Self, Vec<Diagnostic>> {
        let name = requested
            .file_name()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                vec![cli_error(
                    "E_CLI_DEST_PATH",
                    "output directory must name a new, non-root directory",
                )]
            })?
            .to_str()
            .ok_or_else(|| {
                vec![cli_error(
                    "E_CLI_DEST_PATH",
                    "output directory name must be valid UTF-8",
                )]
            })?
            .to_owned();
        if name == "." || name == ".." || name.chars().any(char::is_control) {
            return Err(vec![cli_error(
                "E_CLI_DEST_PATH",
                "output directory has an invalid final component",
            )]);
        }
        let requested = absolutize(requested).map_err(|error| {
            vec![cli_error(
                "E_CLI_DEST_PATH",
                format!("cannot resolve output directory path: {error}"),
            )]
        })?;
        let path = requested;
        let parent_path = path
            .parent()
            .expect("a named absolute path has a parent")
            .to_path_buf();
        let parent_path = parent_path.canonicalize().map_err(|error| {
            vec![cli_error(
                "E_CLI_DEST_PARENT",
                format!(
                    "cannot access output parent {}: {error}",
                    parent_path.display()
                ),
            )]
        })?;
        let parent_metadata = fs::metadata(&parent_path).map_err(|error| {
            vec![cli_error(
                "E_CLI_DEST_PARENT",
                format!(
                    "cannot inspect output parent {}: {error}",
                    parent_path.display()
                ),
            )]
        })?;
        if !parent_metadata.is_dir() {
            return Err(vec![cli_error(
                "E_CLI_DEST_PARENT",
                format!("output parent {} is not a directory", parent_path.display()),
            )]);
        }
        let path = parent_path.join(&name);
        let parent = File::open(&parent_path).map_err(|error| {
            vec![cli_error(
                "E_CLI_DEST_PARENT",
                format!(
                    "cannot open output parent {}: {error}",
                    parent_path.display()
                ),
            )]
        })?;
        Ok(Self {
            parent_path,
            parent,
            name,
            path,
        })
    }

    fn check_absent(&self) -> Result<(), Vec<Diagnostic>> {
        match fs::symlink_metadata(&self.path) {
            Ok(_) => Err(vec![cli_error(
                "E_CLI_DEST_EXISTS",
                format!("output destination {} already exists", self.path.display()),
            )]),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(vec![cli_error(
                "E_CLI_DEST_PREFLIGHT",
                format!(
                    "cannot inspect output destination {}: {error}",
                    self.path.display()
                ),
            )]),
        }
    }

    fn check_case_equivalent_sibling(&self) -> Result<(), Vec<Diagnostic>> {
        let wanted = portable_name_key(&self.name);
        let entries = fs::read_dir(&self.parent_path).map_err(|error| {
            vec![cli_error(
                "E_CLI_DEST_PARENT",
                format!(
                    "cannot list output parent {}: {error}",
                    self.parent_path.display()
                ),
            )]
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                vec![cli_error(
                    "E_CLI_DEST_PARENT",
                    format!(
                        "cannot list output parent {}: {error}",
                        self.parent_path.display()
                    ),
                )]
            })?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| portable_name_key(name) == wanted)
            {
                return Err(vec![cli_error(
                    "E_CLI_DEST_EXISTS",
                    format!(
                        "output destination {} already has an exact or case/Unicode-equivalent sibling",
                        self.path.display()
                    ),
                )]);
            }
        }
        Ok(())
    }
}

fn absolutize(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn preflight_output_namespace<'a>(
    files: &[OutputFile],
    assets: impl IntoIterator<Item = &'a PlannedAsset>,
) -> Result<(), Vec<Diagnostic>> {
    let mut names: BTreeMap<String, (String, &'static str)> = BTreeMap::new();
    let mut diagnostics = Vec::new();
    let mut insert = |path: &OutputPath, kind: &'static str| {
        if let Err(error) = validate_output_path(path.as_str()) {
            diagnostics.push(output_cli_error(
                "E_CLI_OUTPUT_PATH",
                format!(
                    "backend produced invalid output filename {:?}: {error}",
                    path.as_str()
                ),
                path,
            ));
            return;
        }
        let key = portable_name_key(path.as_str());
        if let Some((other, other_kind)) = names.get(&key) {
            diagnostics.push(output_cli_error(
                "E_CLI_OUTPUT_COLLISION",
                format!(
                    "{kind} output {:?} conflicts with {other_kind} output {other:?} under portable case/Unicode filesystem semantics",
                    path.as_str()
                ),
                path,
            ));
        } else {
            names.insert(key, (path.as_str().to_owned(), kind));
        }
    };
    for file in files {
        insert(&file.path, "chart");
    }
    for asset in assets {
        insert(&asset.output_path, "asset");
    }
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(canonical(diagnostics))
    }
}

fn portable_name_key(name: &str) -> String {
    name.nfkc()
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .nfkc()
        .collect()
}

fn canonical_source_root(source_root: &Path) -> Result<PathBuf, Vec<Diagnostic>> {
    let canonical = source_root.canonicalize().map_err(|error| {
        vec![cli_error(
            "E_CLI_CHART_ROOT",
            format!(
                "cannot resolve chart directory {}: {error}",
                source_root.display()
            ),
        )]
    })?;
    if !fs::metadata(&canonical).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(vec![cli_error(
            "E_CLI_CHART_ROOT",
            format!("chart directory {} is not a directory", canonical.display()),
        )]);
    }
    Ok(canonical)
}

fn preflight_assets(
    plans: Vec<(AssetRoot, PlannedAsset)>,
) -> Result<Vec<PreparedAsset>, Vec<Diagnostic>> {
    let mut prepared = Vec::new();
    let mut diagnostics = Vec::new();
    for (source_root, plan) in plans {
        let result = if let Some(bytes) = source_root.memory.get(&plan.source_path) {
            memory_asset(bytes, plan)
        } else {
            preflight_asset(&canonical_source_root(&source_root.directory)?, plan)
        };
        match result {
            Ok(asset) => prepared.push(asset),
            Err(diagnostic) => diagnostics.push(diagnostic),
        }
    }
    if diagnostics.is_empty() {
        prepared.sort_by(|left, right| {
            left.plan
                .output_path
                .as_str()
                .as_bytes()
                .cmp(right.plan.output_path.as_str().as_bytes())
        });
        Ok(prepared)
    } else {
        Err(canonical(diagnostics))
    }
}

fn preflight_asset(source_root: &Path, plan: PlannedAsset) -> Result<PreparedAsset, Diagnostic> {
    let relative = Path::new(&plan.source_path);
    let candidate = source_root.join(relative);
    let source_path = candidate.canonicalize().map_err(|error| {
        let code = if error.kind() == io::ErrorKind::NotFound {
            "E_CLI_ASSET_NOT_FOUND"
        } else {
            "E_CLI_ASSET_RESOLVE"
        };
        output_cli_error(
            code,
            format!("cannot resolve asset {:?}: {error}", plan.source_path),
            &plan.output_path,
        )
    })?;
    if !source_path.starts_with(source_root) {
        return Err(output_cli_error(
            "E_CLI_ASSET_ESCAPE",
            format!(
                "asset {:?} resolves outside the chart directory through a symlink or path escape",
                plan.source_path
            ),
            &plan.output_path,
        ));
    }
    let source = File::open(&source_path).map_err(|error| {
        output_cli_error(
            "E_CLI_ASSET_READ",
            format!("cannot open asset {:?}: {error}", plan.source_path),
            &plan.output_path,
        )
    })?;
    let metadata = regular_file_metadata(source.metadata(), &plan)?;
    prepare_asset(source, metadata.len(), plan)
}

/// Give in-memory contents the same open-file representation as other assets.
fn memory_asset(bytes: &[u8], plan: PlannedAsset) -> Result<PreparedAsset, Diagnostic> {
    let write = || -> io::Result<File> {
        let mut file = tempfile::tempfile()?;
        file.write_all(bytes)?;
        file.seek(SeekFrom::Start(0))?;
        Ok(file)
    };
    let source = write().map_err(|error| {
        output_cli_error(
            "E_CLI_STAGING_WRITE",
            format!("cannot store asset {:?}: {error}", plan.source_path),
            &plan.output_path,
        )
    })?;
    prepare_asset(source, bytes.len() as u64, plan)
}

fn prepare_asset(
    mut source: File,
    size: u64,
    plan: PlannedAsset,
) -> Result<PreparedAsset, Diagnostic> {
    let sha256 = hash_reader(&mut source).map_err(|error| {
        output_cli_error(
            "E_CLI_ASSET_READ",
            format!("cannot checksum asset {:?}: {error}", plan.source_path),
            &plan.output_path,
        )
    })?;
    source.seek(SeekFrom::Start(0)).map_err(|error| {
        output_cli_error(
            "E_CLI_ASSET_READ",
            format!("cannot rewind asset {:?}: {error}", plan.source_path),
            &plan.output_path,
        )
    })?;
    if let Some(declared_text) = &plan.declared_sha256 {
        let declared = decode_sha256(declared_text).map_err(|message| {
            output_cli_error("E_CLI_ASSET_CHECKSUM", message, &plan.output_path)
        })?;
        if declared != sha256 {
            return Err(output_cli_error(
                "E_CLI_ASSET_CHECKSUM_MISMATCH",
                format!(
                    "asset {:?} SHA-256 mismatch: chart declares {}, actual {}",
                    plan.source_path,
                    declared_text,
                    hex(&sha256)
                ),
                &plan.output_path,
            ));
        }
    }
    Ok(PreparedAsset {
        plan,
        source,
        size,
        sha256,
    })
}

fn regular_file_metadata(
    result: io::Result<Metadata>,
    plan: &PlannedAsset,
) -> Result<Metadata, Diagnostic> {
    let metadata = result.map_err(|error| {
        output_cli_error(
            "E_CLI_ASSET_READ",
            format!("cannot inspect asset {:?}: {error}", plan.source_path),
            &plan.output_path,
        )
    })?;
    if !metadata.is_file() {
        return Err(output_cli_error(
            "E_CLI_ASSET_NOT_REGULAR",
            format!("asset {:?} is not a regular file", plan.source_path),
            &plan.output_path,
        ));
    }
    Ok(metadata)
}

#[allow(clippy::needless_pass_by_value)] // Owns the parent-fd guard through publication.
fn publish_prepared(
    destination: Destination,
    mut files: Vec<OutputFile>,
    mut assets: Vec<PreparedAsset>,
    kind: OutputKind,
) -> Result<Publication, Vec<Diagnostic>> {
    files.sort_by(|left, right| {
        left.path
            .as_str()
            .as_bytes()
            .cmp(right.path.as_str().as_bytes())
    });
    destination.check_absent()?;
    let staging = staging_beside(&destination)?;

    let result = write_and_verify(staging.path(), &files, &mut assets);
    if let Err(diagnostic) = result {
        drop(staging);
        return Err(vec![diagnostic]);
    }

    // The OS primitive, not this check, is the final race arbitration.
    if let Err(diagnostics) = destination.check_absent() {
        drop(staging);
        return Err(diagnostics);
    }
    let result = match kind {
        OutputKind::Directory => atomic_no_replace_rename(&destination, staging.path()),
        OutputKind::Archive => write_archive(&destination, staging.path())
            .and_then(|archive| atomic_no_replace_rename(&destination, archive.path())),
    };
    match result {
        Ok(()) => {
            if kind == OutputKind::Directory {
                let _published_path = staging.keep();
            }
            let mut publication = publication_from_plan(&files, &assets);
            publication
                .files
                .sort_by(|left, right| left.path.cmp(&right.path));
            publication
                .assets
                .sort_by(|left, right| left.path.cmp(&right.path));
            Ok(publication)
        }
        Err(diagnostic) => {
            drop(staging);
            Err(vec![diagnostic])
        }
    }
}

/// Zip the verified staging files into a temporary file beside the destination
/// and read every entry back before it may be published.
fn write_archive(
    destination: &Destination,
    staging: &Path,
) -> Result<tempfile::NamedTempFile, Diagnostic> {
    let failed = |error: io::Error| {
        cli_error(
            "E_CLI_ARCHIVE",
            format!(
                "cannot create archive {}: {error}",
                destination.path.display()
            ),
        )
    };
    let write = || -> io::Result<tempfile::NamedTempFile> {
        let mut names = fs::read_dir(staging)?
            .map(|entry| Ok(entry?.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        let archive = Builder::new()
            .prefix(".bmir-staging-")
            .tempfile_in(&destination.parent_path)?;
        let mut writer = zip::ZipWriter::new(archive.as_file());
        // The default timestamp is constant, which keeps the archive reproducible.
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default());
        for name in &names {
            let text = name.to_str().expect("output paths are valid UTF-8");
            writer.start_file(text, options)?;
            io::copy(&mut File::open(staging.join(name))?, &mut writer)?;
        }
        writer.finish()?.flush()?;
        let mut reader = zip::ZipArchive::new(archive.reopen()?)?;
        for name in &names {
            let text = name.to_str().expect("output paths are valid UTF-8");
            let expected = hash_reader(File::open(staging.join(name))?)?;
            if hash_reader(reader.by_name(text)?)? != expected {
                return Err(io::Error::other(format!(
                    "entry {text:?} failed verification"
                )));
            }
        }
        Ok(archive)
    };
    write().map_err(failed)
}

#[allow(clippy::too_many_lines)] // Each sequential write/verify step is security-sensitive.
fn write_and_verify(
    staging: &Path,
    files: &[OutputFile],
    assets: &mut [PreparedAsset],
) -> Result<(), Diagnostic> {
    for file in files {
        let path = staging.join(file.path.as_str());
        let mut output = create_staged_file(&path, file.path.as_str())?;
        output
            .write_all(&file.bytes)
            .and_then(|()| output.flush())
            .map_err(|error| {
                output_cli_error(
                    "E_CLI_STAGING_WRITE",
                    format!(
                        "cannot write chart output {:?}: {error}",
                        file.path.as_str()
                    ),
                    &file.path,
                )
            })?;
        drop(output);
    }
    for asset in assets.iter_mut() {
        let path = staging.join(asset.plan.output_path.as_str());
        let mut output = create_staged_file(&path, asset.plan.output_path.as_str())?;
        asset.source.seek(SeekFrom::Start(0)).map_err(|error| {
            output_cli_error(
                "E_CLI_ASSET_READ",
                format!("cannot rewind asset {:?}: {error}", asset.plan.source_path),
                &asset.plan.output_path,
            )
        })?;
        let copied_hash = copy_and_hash(&mut asset.source, &mut output).map_err(|error| {
            output_cli_error(
                if error.source == CopyErrorSource::Read {
                    "E_CLI_ASSET_READ"
                } else {
                    "E_CLI_STAGING_WRITE"
                },
                format!("cannot copy asset {:?}: {error}", asset.plan.source_path),
                &asset.plan.output_path,
            )
        })?;
        output.flush().map_err(|error| {
            output_cli_error(
                "E_CLI_STAGING_WRITE",
                format!(
                    "cannot flush asset output {:?}: {error}",
                    asset.plan.output_path.as_str()
                ),
                &asset.plan.output_path,
            )
        })?;
        drop(output);
        if copied_hash != asset.sha256 {
            return Err(output_cli_error(
                "E_CLI_ASSET_CHANGED",
                format!(
                    "asset {:?} changed between preflight and staging (expected {}, copied {})",
                    asset.plan.source_path,
                    hex(&asset.sha256),
                    hex(&copied_hash)
                ),
                &asset.plan.output_path,
            ));
        }
    }

    // Reopen every closed output. This checks names, byte completeness, source
    // checksum stability, and accidental chart/asset aliasing before publication.
    for file in files {
        let actual = fs::read(staging.join(file.path.as_str())).map_err(|error| {
            output_cli_error(
                "E_CLI_STAGING_VERIFY",
                format!(
                    "cannot reread chart output {:?}: {error}",
                    file.path.as_str()
                ),
                &file.path,
            )
        })?;
        if actual != file.bytes {
            return Err(output_cli_error(
                "E_CLI_STAGING_VERIFY",
                format!(
                    "chart output {:?} failed byte verification",
                    file.path.as_str()
                ),
                &file.path,
            ));
        }
    }
    for asset in assets.iter() {
        let path = staging.join(asset.plan.output_path.as_str());
        let mut output = File::open(&path).map_err(|error| {
            output_cli_error(
                "E_CLI_STAGING_VERIFY",
                format!(
                    "cannot reopen asset output {:?}: {error}",
                    asset.plan.output_path.as_str()
                ),
                &asset.plan.output_path,
            )
        })?;
        let metadata = output.metadata().map_err(|error| {
            output_cli_error(
                "E_CLI_STAGING_VERIFY",
                format!(
                    "cannot inspect staged asset {:?}: {error}",
                    asset.plan.output_path.as_str()
                ),
                &asset.plan.output_path,
            )
        })?;
        if !metadata.is_file() || metadata.len() != asset.size {
            return Err(output_cli_error(
                "E_CLI_STAGING_VERIFY",
                format!(
                    "staged asset {:?} has an unexpected type or length",
                    asset.plan.output_path.as_str()
                ),
                &asset.plan.output_path,
            ));
        }
        let copied_hash = hash_reader(&mut output).map_err(|error| {
            output_cli_error(
                "E_CLI_STAGING_VERIFY",
                format!(
                    "cannot verify staged asset {:?}: {error}",
                    asset.plan.output_path.as_str()
                ),
                &asset.plan.output_path,
            )
        })?;
        if copied_hash != asset.sha256 {
            return Err(output_cli_error(
                "E_CLI_STAGING_VERIFY",
                format!(
                    "staged asset {:?} failed checksum verification",
                    asset.plan.output_path.as_str()
                ),
                &asset.plan.output_path,
            ));
        }
    }
    Ok(())
}

fn create_staged_file(path: &Path, output_name: &str) -> Result<File, Diagnostic> {
    // OutputPath was checked as a single filename. create_new additionally
    // refuses symlinks, hardlink surprises, and duplicate names in staging.
    let output = OutputPath::new(output_name).expect("preflight already validated output path");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            output_cli_error(
                "E_CLI_STAGING_CREATE_FILE",
                format!("cannot create staged output {output_name:?}: {error}"),
                &output,
            )
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CopyErrorSource {
    Read,
    Write,
}

#[derive(Debug)]
struct CopyError {
    source: CopyErrorSource,
    error: io::Error,
}

impl CopyError {
    fn read(error: io::Error) -> Self {
        Self {
            source: CopyErrorSource::Read,
            error,
        }
    }

    fn write(error: io::Error) -> Self {
        Self {
            source: CopyErrorSource::Write,
            error,
        }
    }
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(formatter)
    }
}

fn copy_and_hash(reader: &mut File, writer: &mut File) -> Result<[u8; 32], CopyError> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 128 * 1024].into_boxed_slice();
    loop {
        let count = reader.read(&mut buffer).map_err(CopyError::read)?;
        if count == 0 {
            break;
        }
        writer
            .write_all(&buffer[..count])
            .map_err(CopyError::write)?;
        hasher.update(&buffer[..count]);
    }
    Ok(hasher.finalize().into())
}

fn hash_reader(reader: impl Read) -> io::Result<[u8; 32]> {
    let mut reader = reader;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 128 * 1024].into_boxed_slice();
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher.finalize().into())
}

fn publication_from_plan(files: &[OutputFile], assets: &[PreparedAsset]) -> Publication {
    Publication {
        files: files
            .iter()
            .map(|file| PublishedFile {
                path: file.path.as_str().to_owned(),
                bytes: file.bytes.len() as u64,
                sha256: hex(&Sha256::digest(&file.bytes)),
            })
            .collect(),
        assets: assets
            .iter()
            .map(|asset| PublishedFile {
                path: asset.plan.output_path.as_str().to_owned(),
                bytes: asset.size,
                sha256: hex(&asset.sha256),
            })
            .collect(),
    }
}

fn decode_sha256(value: &str) -> Result<[u8; 32], String> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(format!(
            "asset SHA-256 {value:?} must contain exactly 64 lowercase hexadecimal characters"
        ));
    }
    let mut decoded = [0_u8; 32];
    for (index, slot) in decoded.iter_mut().enumerate() {
        *slot = (hex_digit(value.as_bytes()[index * 2]) << 4)
            | hex_digit(value.as_bytes()[index * 2 + 1]);
    }
    Ok(decoded)
}

fn hex_digit(value: u8) -> u8 {
    match value {
        b'0'..=b'9' => value - b'0',
        b'a'..=b'f' => value - b'a' + 10,
        _ => unreachable!("lowercase hexadecimal was validated"),
    }
}

fn hex(value: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(value.len() * 2);
    for byte in value {
        output.push(char::from(DIGITS[usize::from(byte >> 4)]));
        output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    output
}

fn validate_asset_path(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.starts_with('/')
        || value.contains(['\\', '\0'])
        || value.chars().any(char::is_control)
        || value
            .split('/')
            .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
        || Path::new(value).is_absolute()
        || Path::new(value)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(format!("unsafe asset path {value:?} in backend copy plan"));
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn atomic_no_replace_rename(destination: &Destination, staging: &Path) -> Result<(), Diagnostic> {
    let staging_name = staging
        .file_name()
        .expect("tempdir always has a final component");
    rename_at(
        &destination.parent,
        staging_name,
        OsStr::new(&destination.name),
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(|error| {
        let code = if error.kind() == io::ErrorKind::AlreadyExists {
            "E_CLI_DEST_EXISTS"
        } else {
            "E_CLI_PUBLISH_RENAME"
        };
        cli_error(
            code,
            format!(
                "atomic no-replace publication of {} failed: {error}; the existing destination was not modified",
                destination.path.display()
            ),
        )
    })
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn atomic_exchange(destination: &Destination, staging: &Path) -> Result<(), Diagnostic> {
    rename_at(
        &destination.parent,
        staging
            .file_name()
            .expect("tempdir always has a final component"),
        OsStr::new(&destination.name),
        rustix::fs::RenameFlags::EXCHANGE,
    )
    .map_err(|error| {
        cli_error(
            "E_CLI_PUBLISH_RENAME",
            format!(
                "cannot exchange {} with the new build: {error}; the existing destination was not modified",
                destination.path.display()
            ),
        )
    })
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn atomic_exchange(_destination: &Destination, _staging: &Path) -> Result<(), Diagnostic> {
    unreachable!("unsupported hosts are rejected before source preflight or staging")
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn atomic_no_replace_rename(_destination: &Destination, _staging: &Path) -> Result<(), Diagnostic> {
    unreachable!("unsupported hosts are rejected before source preflight or staging")
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn rename_at(
    parent: &File,
    source: &OsStr,
    destination: &OsStr,
    flags: rustix::fs::RenameFlags,
) -> io::Result<()> {
    rustix::fs::renameat_with(
        parent,
        Path::new(source),
        parent,
        Path::new(destination),
        flags,
    )
    .map_err(|error| io::Error::from_raw_os_error(error.raw_os_error()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::{decode_sha256, hex, portable_name_key, validate_asset_path};

    #[test]
    fn checksum_codec_is_exact_and_lowercase() {
        let digest = [0xab; 32];
        assert_eq!(decode_sha256(&hex(&digest)).unwrap(), digest);
        for invalid in ["", "00", &"A".repeat(64), &"g".repeat(64), &"0".repeat(65)] {
            assert!(decode_sha256(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn portable_names_catch_case_and_compatibility_collisions() {
        assert_eq!(
            portable_name_key("Chart.OSU"),
            portable_name_key("chart.osu")
        );
        assert_eq!(
            portable_name_key("\u{fb01}.osu"),
            portable_name_key("fi.osu")
        );
        assert_ne!(portable_name_key("one.osu"), portable_name_key("two.osu"));
    }

    #[test]
    fn unsafe_asset_paths_never_reach_filesystem_resolution() {
        for path in [
            "", "/tmp/a", "../a", "a/../b", "./a", "a//b", "a\\b", "a\nb",
        ] {
            assert!(validate_asset_path(path).is_err(), "{path:?}");
        }
        for path in ["audio.ogg", "assets/audio.ogg", "音楽/音.ogg"] {
            assert!(validate_asset_path(path).is_ok(), "{path:?}");
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    #[test]
    fn changed_asset_during_copy_cleans_staging_and_never_publishes() {
        use bmir_core::OutputPath;
        use bmir_target::OutputFile;

        use super::{
            Destination, PlannedAsset, preflight_assets, preflight_output_namespace,
            publish_prepared,
        };

        let temp = tempdir().unwrap();
        let source = temp.path().join("audio.ogg");
        fs::write(&source, b"before").unwrap();
        let files = vec![OutputFile {
            path: OutputPath::new("chart.osu").unwrap(),
            bytes: b"chart".to_vec(),
        }];
        let plans = vec![PlannedAsset {
            source_path: "audio.ogg".to_owned(),
            declared_sha256: None,
            output_path: OutputPath::new("audio.ogg").unwrap(),
        }];
        preflight_output_namespace(&files, &plans).unwrap();
        let destination = Destination::preflight(&temp.path().join("bundle")).unwrap();
        let assets = preflight_assets(
            plans
                .into_iter()
                .map(|plan| (temp.path().to_owned().into(), plan))
                .collect(),
        )
        .unwrap();
        // Keep the preflight-open handle alive while changing the underlying
        // file. The copied digest must diverge after staging has begun.
        fs::write(&source, b"after and longer").unwrap();
        let result = publish_prepared(destination, files, assets, super::OutputKind::Directory);
        let diagnostics = result.unwrap_err();
        assert_eq!(diagnostics[0].code.as_str(), "E_CLI_ASSET_CHANGED");
        assert!(!temp.path().join("bundle").exists());
        assert!(!fs::read_dir(temp.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".bmir-staging-")
        }));
    }

    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    #[test]
    fn rename_no_replace_preserves_a_raced_destination() {
        use std::ffi::OsStr;

        use super::rename_at;

        let parent = tempdir().unwrap();
        fs::create_dir(parent.path().join("stage")).unwrap();
        fs::write(parent.path().join("stage/new"), b"new").unwrap();
        fs::create_dir(parent.path().join("dest")).unwrap();
        fs::write(parent.path().join("dest/original"), b"original").unwrap();
        let parent_file = fs::File::open(parent.path()).unwrap();
        let error = rename_at(
            &parent_file,
            OsStr::new("stage"),
            OsStr::new("dest"),
            rustix::fs::RenameFlags::NOREPLACE,
        )
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read(parent.path().join("dest/original")).unwrap(),
            b"original"
        );
        assert!(!parent.path().join("dest/new").exists());
        assert!(parent.path().join("stage/new").exists());
    }
}
