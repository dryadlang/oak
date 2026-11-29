use std::io;
use std::path::PathBuf;

use oak_link::LinkError;
use oak_resolve::ResolveError;
use oak_source::SourceError;
use oak_spec::{LockfileError, ManifestError, PackageName};

use crate::{EditError, ProviderFailure};
use oak_store::StoreError;

/// Why an installation failed.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// The project has no `oak.toml`.
    #[error("{} not found: run Oak in a project directory", .0.display())]
    NoManifest(PathBuf),
    /// `oak.toml` is invalid.
    #[error("{}: {error}", path.display())]
    Manifest {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        error: ManifestError,
    },
    /// `oak.lock` is invalid.
    #[error("{}: {error}; delete it to resolve again", path.display())]
    Lockfile {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        error: LockfileError,
    },
    /// `--locked` was asked for but there is no `oak.lock`.
    #[error("oak.lock does not exist, and --locked forbids creating it")]
    LockMissing,
    /// `--locked` was asked for but `oak.lock` no longer matches `oak.toml`.
    #[error("oak.lock is out of date with oak.toml ({0}), and --locked forbids updating it")]
    LockOutOfDate(String),
    /// Dependencies could not be resolved.
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    /// A package could not be fetched.
    #[error(transparent)]
    Source(#[from] SourceError),
    /// The store failed, or a fetched package does not match its checksum.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// `dryad_modules/` could not be updated.
    #[error(transparent)]
    Link(#[from] LinkError),
    /// The package to add could not be looked at.
    #[error(transparent)]
    Provider(#[from] ProviderFailure),
    /// `oak.toml` could not be edited.
    #[error(transparent)]
    Edit(#[from] EditError),
    /// There is no `oak.lock` to read.
    #[error("oak.lock does not exist: run `oak install` first")]
    NoLock,
    /// The package is not in `oak.lock`.
    #[error("{0} is not installed")]
    NotInstalled(PackageName),
    /// `oak init` found a project already.
    #[error("{} already exists", .0.display())]
    AlreadyExists(PathBuf),
    /// A filesystem operation failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
}
