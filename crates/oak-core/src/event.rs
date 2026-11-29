use oak_spec::PackageName;
use semver::Version;

/// Something that happened during an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Dependencies are being resolved (the lockfile is missing or stale, or an
    /// update was asked for).
    Resolving,
    /// `oak.lock` was written.
    LockWritten,
    /// A package is now in the store.
    Stored {
        /// The package.
        name: PackageName,
        /// Its version.
        version: Version,
        /// It was already there, so nothing was fetched.
        cached: bool,
    },
    /// A damaged store entry was deleted and fetched again.
    Repaired {
        /// The package.
        name: PackageName,
    },
    /// A package was installed or replaced in `dryad_modules/`.
    Linked {
        /// The package.
        name: PackageName,
        /// Its version.
        version: Version,
    },
    /// A package that Oak had installed was removed from `dryad_modules/`.
    Removed {
        /// The package.
        name: PackageName,
    },
}
