use bmir_core::{AssetRef, OutputPath};

use crate::{Diagnostic, LoweringReport};

/// One complete target-format file ready for output packaging.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutputFile {
    /// A validated single filename relative to the bundle root.
    pub path: OutputPath,
    /// The complete encoded file, never a stream fragment.
    pub bytes: Vec<u8>,
}

/// Association between a source bundle asset and its flattened output filename.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetBinding {
    /// Input path relative to the source .bmir bundle root.
    pub source: AssetRef,
    /// Validated flattened filename in the target bundle root.
    pub output_path: OutputPath,
}

/// Successful target output, including copied assets and the complete audit trail.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Emission {
    /// Encoded target files, sorted by output path after canonicalization.
    pub files: Vec<OutputFile>,
    /// Source assets to copy to flattened output paths.
    pub assets: Vec<AssetBinding>,
    /// Deterministically ordered and deduplicated warnings/information.
    pub diagnostics: Vec<Diagnostic>,
    /// Semantic losses and quantization counters for this emission.
    pub report: LoweringReport,
}

impl Emission {
    /// Apply the deterministic ordering and deduplication contract in place.
    pub fn canonicalize(&mut self) {
        self.files.sort_by(|left, right| {
            left.path
                .as_str()
                .as_bytes()
                .cmp(right.path.as_str().as_bytes())
        });
        self.files.dedup();
        self.assets.sort_by(crate::compare_asset_bindings);
        self.assets.dedup();
        crate::sort_diagnostics(&mut self.diagnostics);
        self.report.canonicalize();
    }
}

/// Failed lowering or packaging; no partial emission is returned.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("target emission failed with {} diagnostic(s)", diagnostics.len())]
pub struct EmitFailure {
    /// At least one error; partial files are intentionally impossible here.
    pub diagnostics: Vec<Diagnostic>,
}

impl EmitFailure {
    /// Construct a failure and canonicalize its diagnostic ordering immediately.
    pub fn new(diagnostics: Vec<Diagnostic>) -> Self {
        let mut failure = Self { diagnostics };
        crate::sort_diagnostics(&mut failure.diagnostics);
        failure
    }

    /// Return whether the diagnostic list contains at least one error.
    pub fn has_error(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == bmir_core::Severity::Error)
    }
}
