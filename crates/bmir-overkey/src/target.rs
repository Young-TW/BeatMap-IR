use bmir_core::{Chart, Diagnostic};
use bmir_osu::OsuBackend;
use bmir_quaver::QuaverBackend;
use bmir_target::{
    Emission, EmitFailure, EmitOptions, OsuOptions, QuaverOptions, Target, TargetDescriptor,
    TargetOptions,
};

use crate::{descriptor, qua_descriptor};

/// The `overkey-osu-v1` target: the shared `.osu` lowering with `OverKey`'s limits.
#[derive(Clone, Debug)]
pub struct OverKeyTarget {
    backend: OsuBackend,
}

impl OverKeyTarget {
    #[must_use]
    pub fn new() -> Self {
        Self {
            backend: OsuBackend::with_descriptor(descriptor()),
        }
    }

    /// Default options for the `overkey-osu-v1` profile.
    #[must_use]
    pub fn options() -> EmitOptions {
        EmitOptions::new(TargetOptions::OverKey(OsuOptions::default()))
    }

    #[must_use]
    pub fn descriptor(&self) -> &TargetDescriptor {
        self.backend.descriptor()
    }
}

impl Default for OverKeyTarget {
    fn default() -> Self {
        Self::new()
    }
}

impl Target for OverKeyTarget {
    fn descriptor(&self) -> &TargetDescriptor {
        self.backend.descriptor()
    }

    fn check(&self, chart: &Chart, options: &EmitOptions) -> Vec<Diagnostic> {
        self.backend.check(chart, options)
    }

    fn emit(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        self.backend.emit(chart, options)
    }
}

/// The `overkey-qua-v1` target. `OverKey` supports stops, reverse scrolling,
/// scroll groups, and speed factors only in `.qua` files.
#[derive(Clone, Debug)]
pub struct OverKeyQuaTarget {
    backend: QuaverBackend,
}

impl OverKeyQuaTarget {
    #[must_use]
    pub fn new() -> Self {
        Self {
            backend: QuaverBackend::with_descriptor(qua_descriptor()),
        }
    }

    /// Default options for the `overkey-qua-v1` profile.
    #[must_use]
    pub fn options() -> EmitOptions {
        EmitOptions::new(TargetOptions::Quaver(QuaverOptions))
    }
}

impl Default for OverKeyQuaTarget {
    fn default() -> Self {
        Self::new()
    }
}

impl Target for OverKeyQuaTarget {
    fn descriptor(&self) -> &TargetDescriptor {
        self.backend.descriptor()
    }

    fn check(&self, chart: &Chart, options: &EmitOptions) -> Vec<Diagnostic> {
        self.backend.check(chart, options)
    }

    fn emit(&self, chart: &Chart, options: &EmitOptions) -> Result<Emission, EmitFailure> {
        self.backend.emit(chart, options)
    }
}

/// Convenience free function for callers which do not need to retain a target
/// value. It performs exactly the same checks as [`OverKeyTarget::check`].
#[must_use]
pub fn check(chart: &Chart, options: &EmitOptions) -> Vec<Diagnostic> {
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
