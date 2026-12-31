//! Lets a plain `cargo build` link the module on macOS without maturin.

fn main() {
    pyo3_build_config::add_extension_module_link_args();
}
