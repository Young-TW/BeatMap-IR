//! Native module of the `bmir` Python package.
//!
//! Charts cross this boundary as BMIR JSON and results as versioned JSON, so
//! no Rust type is mirrored in Python. Chart problems are part of the result;
//! exceptions mean that the package itself passed something invalid.
#![forbid(unsafe_code)]
#![allow(
    clippy::needless_pass_by_value,
    reason = "PyO3 extracts owned arguments"
)]

use pyo3::prelude::*;

#[pymodule]
mod _native {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use bmir_bundle::build::{self as bundle, BuildPlan};
    use bmir_bundle::{AssetRoot, BuiltinTarget, TargetsJson};
    use pyo3::exceptions::PyValueError;
    use pyo3::prelude::*;

    fn parse_plan(plan: &str) -> PyResult<BuildPlan> {
        serde_json::from_str(plan).map_err(|error| PyValueError::new_err(error.to_string()))
    }

    /// Capabilities of every target, as printed by `bmir targets --json`.
    #[pyfunction]
    fn targets() -> PyResult<String> {
        let descriptors = BuiltinTarget::ALL.map(BuiltinTarget::descriptor);
        serde_json::to_string(&TargetsJson::new(&descriptors.each_ref()))
            .map_err(|error| PyValueError::new_err(error.to_string()))
    }

    /// Validate one chart; returns its normalized bytes and the diagnostics.
    #[pyfunction]
    fn normalize(py: Python<'_>, chart: Vec<u8>) -> (Option<Vec<u8>>, String) {
        py.detach(|| bundle::normalize(&chart))
    }

    /// Compile `.bmdsl` source; the result has the shape of `normalize`.
    #[pyfunction]
    fn compile_dsl(source: &str) -> (Option<Vec<u8>>, String) {
        bundle::finish(bmir_dsl::compile(source))
    }

    /// Lower all charts without touching the filesystem.
    #[pyfunction]
    fn check(py: Python<'_>, charts: Vec<Vec<u8>>, plan: &str) -> PyResult<String> {
        let plan = parse_plan(plan)?;
        Ok(py.detach(|| bundle::check(&charts, &plan)))
    }

    /// Lower all charts and publish them as one directory.
    #[pyfunction]
    fn build(
        py: Python<'_>,
        destination: PathBuf,
        root: PathBuf,
        charts: Vec<Vec<u8>>,
        assets: BTreeMap<String, Vec<u8>>,
        plan: &str,
        replace: bool,
    ) -> PyResult<String> {
        let plan = parse_plan(plan)?;
        let root = AssetRoot::new(root, assets);
        Ok(py.detach(|| bundle::build(&destination, &root, &charts, &plan, replace)))
    }
}
