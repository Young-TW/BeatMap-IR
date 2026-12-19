use bmir_core::{Chart, Diagnostic};
use bmir_target::{
    Diagnostic as TargetDiagnostic, Emission, EmitFailure, EmitOptions, OsuOptions, Target,
    TargetDescriptor, TargetOptions,
};

use crate::{descriptor, lowering};

/// Stateless `OverKey` target implementation carrying its stable static
/// descriptor for the [`Target`] trait.
#[derive(Clone, Debug)]
pub struct OverKeyTarget {
    descriptor: TargetDescriptor,
}

impl OverKeyTarget {
    #[must_use]
    pub fn new() -> Self {
        Self {
            descriptor: descriptor(),
        }
    }

    /// Default options for the `overkey-osu-v1` profile.
    #[must_use]
    pub fn options() -> EmitOptions {
        EmitOptions::new(TargetOptions::OverKey(OsuOptions::default()))
    }

    #[must_use]
    pub const fn descriptor(&self) -> &TargetDescriptor {
        &self.descriptor
    }
}

impl Default for OverKeyTarget {
    fn default() -> Self {
        Self::new()
    }
}

impl Target for OverKeyTarget {
    fn descriptor(&self) -> &TargetDescriptor {
        &self.descriptor
    }

    fn check(&self, chart: &Chart, options: &EmitOptions) -> Vec<Diagnostic> {
        match lowering::emit(&self.descriptor, chart, options) {
            Ok(emission) => emission.diagnostics,
            Err(failure) => failure.diagnostics,
        }
    }

    fn emit(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        lowering::emit(&self.descriptor, chart, options)
    }
}

/// Convenience free function for callers which do not need to retain a target
/// value. It performs exactly the same checks as [`OverKeyTarget::check`].
#[must_use]
pub fn check(chart: &Chart, options: &EmitOptions) -> Vec<TargetDiagnostic> {
    OverKeyTarget::new().check(chart, options)
}

/// Emits a complete in-memory `.osu` bundle. No source asset or filesystem is
/// accessed, and errors never contain partial output files.
///
/// # Errors
///
/// Returns [`EmitFailure`] when core validation, `OverKey` policy, encoding, or
/// output planning rejects the chart.
pub fn emit(chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
    OverKeyTarget::new().emit(chart, options)
}
