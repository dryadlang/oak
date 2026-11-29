//! Builds a project's `dryad_modules/` from package trees.
//!
//! A [`Linker`] makes the modules directory match a list of [`LinkEntry`]s.
//! [`CopyLinker`] copies each package from where it is (the store, or a local
//! directory) to `dryad_modules/<name>/`. Another strategy (hard links, for
//! instance) is another implementation of the trait.
//!
//! Oak only ever touches what it installed. It records its packages in
//! `dryad_modules/.oak-state.toml`; a directory that is not in that record is
//! never replaced or removed, and trying to install over one is an error.

mod copy;
mod error;
mod state;

use std::path::{Path, PathBuf};

use oak_spec::PackageName;

pub use copy::CopyLinker;
pub use error::LinkError;

/// One package that should be present in `dryad_modules/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkEntry {
    /// The package.
    pub name: PackageName,
    /// Identifies the content: the tree hash for stored packages. When it is
    /// unchanged and the entry is not `mutable`, the installed copy is kept.
    pub fingerprint: String,
    /// The tree to install.
    pub source_dir: PathBuf,
    /// The source can change under us (a local directory), so it is installed
    /// again every time.
    pub mutable: bool,
}

/// What a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkReport {
    /// Packages that were installed or replaced.
    pub linked: Vec<PackageName>,
    /// Packages that were already up to date.
    pub unchanged: Vec<PackageName>,
    /// Packages Oak had installed that are no longer wanted, now deleted.
    pub removed: Vec<PackageName>,
}

/// Makes a modules directory match a list of packages.
pub trait Linker {
    /// Installs `entries` into `modules_dir` and deletes packages Oak installed
    /// earlier that are not in `entries`.
    fn sync(&self, modules_dir: &Path, entries: &[LinkEntry]) -> Result<LinkReport, LinkError>;
}

#[cfg(test)]
mod tests;
