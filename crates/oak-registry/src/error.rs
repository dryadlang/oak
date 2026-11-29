use std::path::PathBuf;

use oak_source::SourceError;
use oak_spec::RegistryFormatError;

/// Why a registry could not answer.
#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    /// The location is not a URL Oak can use.
    #[error("invalid registry {0:?}: use an https://, ssh:// or user@host:path git URL")]
    InvalidLocation(String),
    /// A kind of registry this client does not implement.
    #[error("registry {location:?} is a {kind} registry, which this version of Oak cannot use")]
    UnsupportedKind {
        /// The location as given.
        location: String,
        /// The prefix that names the kind, for example `sparse`.
        kind: String,
    },
    /// The registry has no `registry.toml`.
    #[error("{0} is not an Oak registry: it has no registry.toml")]
    NotARegistry(String),
    /// A file of the registry is not valid.
    #[error("{file} in the registry: {error}")]
    Format {
        /// The file, relative to the registry root.
        file: String,
        /// What is wrong with it.
        error: RegistryFormatError,
    },
    /// A path that should be a plain file is a link, a directory or a submodule.
    #[error("{0} in the registry is not a regular file")]
    NotAFile(String),
    /// A file is bigger than any entry should be.
    #[error("{0} in the registry is too large")]
    TooLarge(String),
    /// The registry could not be fetched and there is no earlier copy.
    #[error("cannot reach the registry {url}: {reason}")]
    Unavailable {
        /// The registry.
        url: String,
        /// Why.
        reason: String,
    },
    /// Git failed on the local copy.
    #[error(transparent)]
    Git(#[from] SourceError),
    /// A filesystem operation failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
}
