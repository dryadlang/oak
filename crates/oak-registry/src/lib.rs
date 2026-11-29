//! Finding a package's repository by name.
//!
//! A [`Registry`] answers one question: where is the repository of package
//! `@acme/math`? Everything else about the package is read from the package
//! itself, so a registry stays small and cannot hold stale versions.
//!
//! The question is a trait so that the answer can come from anywhere. One
//! implementation exists, [`GitIndex`]: a git repository laid out as described
//! in `docs/spec/registry.md`, which anyone can host. A registry with its own
//! server would be another implementation chosen by [`open`] from the form of
//! the location; nothing outside this crate depends on how a registry works.
//!
//! A registry is only consulted when a dependency is *added* by name. The name
//! is resolved to a repository once and the repository is what gets written to
//! `oak.toml`, so installing never needs a registry.

mod error;
mod git_index;
mod location;

use oak_spec::{PackageName, RegistryEntry};

pub use error::RegistryError;
pub use git_index::GitIndex;
pub use location::{open, parse_location, Location};

/// The answer to a lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lookup {
    /// The package's entry, or `None` when the registry does not list it.
    pub entry: Option<RegistryEntry>,
    /// Something the user should know: the registry could not be updated and
    /// an older copy was used.
    pub warning: Option<String>,
}

/// Somewhere that knows package names.
pub trait Registry {
    /// Looks `name` up.
    fn lookup(&self, name: &PackageName) -> Result<Lookup, RegistryError>;
}
