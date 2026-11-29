//! Oak's file formats as types: package names, the `oak.toml` manifest, the
//! `oak.lock` lockfile and the canonical tree hash.
//!
//! This crate does no IO. It parses text into validated values and reports
//! errors with stable codes, so other tools (and other Oak clients) can rely
//! on the same rules. The formats are specified in `docs/spec/`.

pub mod dependency;
pub mod error;
pub mod lockfile;
pub mod manifest;
pub mod name;
pub mod tree_hash;

pub use dependency::{
    is_valid_git_url, is_valid_ref_name, is_valid_rev, shorthand_url, Dependency, Selector, Source,
};
pub use error::{DependencyError, ManifestError};
pub use lockfile::{LockedPackage, LockedSource, Lockfile, LockfileError};
pub use manifest::{Manifest, Package, PackageKind};
pub use name::{NameError, PackageName};
pub use tree_hash::{FileDigest, HashError, TreeEntry, TreeHash};
