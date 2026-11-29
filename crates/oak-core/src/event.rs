use oak_spec::PackageName;
use semver::Version;

/// Something that happened during an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A package name is being looked up in the registry.
    LookingUp {
        /// The package.
        name: PackageName,
    },
    /// Something worth knowing that did not stop the operation.
    Warning {
        /// What happened.
        message: String,
    },
    /// Dependencies are being resolved (the lockfile is missing or stale, or an
    /// update was asked for).
    Resolving,
    /// `oak.lock` was written.
    LockWritten,
    /// A package is about to be fetched into the store. Only sent for packages
    /// the store does not have yet.
    Fetching {
        /// The package.
        name: PackageName,
        /// Its version.
        version: Version,
        /// Which fetch this is, from 1.
        position: usize,
        /// How many fetches there will be.
        total: usize,
    },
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
    /// `dryad_modules/` is about to be brought up to date.
    Linking,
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
