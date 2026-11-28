//! Oak's file formats as types: package names and the `oak.toml` manifest.
//!
//! This crate does no IO. It parses text into validated values and reports
//! errors with stable codes, so other tools (and other Oak clients) can rely
//! on the same rules. The formats are specified in `docs/spec/`.

pub mod dependency;
pub mod error;
pub mod manifest;
pub mod name;

pub use dependency::{Dependency, Selector, Source};
pub use error::{DependencyError, ManifestError};
pub use manifest::{Manifest, Package, PackageKind};
pub use name::{NameError, PackageName};
