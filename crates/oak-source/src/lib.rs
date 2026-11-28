//! Where packages come from.
//!
//! A [`Source`] turns a pinned revision into a directory of files. Two exist:
//! [`GitSource`] (a repository, through the system `git`) and [`PathSource`] (a
//! local directory). Fetching never runs code from the package: a checkout
//! contains no hooks, submodules are not fetched, and the result has no `.git`.

mod error;
mod git;
mod path;

use std::path::Path;

use oak_spec::LockedSource;

pub use error::SourceError;
pub use git::{Candidate, GitOptions, GitSource, VersionTag};
pub use path::PathSource;

/// Something that can produce the files of a pinned package.
pub trait Source {
    /// Writes the files of `pin` into `dest`, an existing empty directory. The
    /// result is a plain package tree (no `.git`), ready to be hashed.
    fn fetch(&self, pin: &LockedSource, dest: &Path) -> Result<(), SourceError>;
}
