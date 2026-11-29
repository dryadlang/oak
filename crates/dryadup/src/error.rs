use std::path::PathBuf;

use semver::Version;

use crate::Component;

/// Why an operation failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// No releases are built for this operating system and architecture.
    #[error("there are no releases for {0}")]
    UnsupportedPlatform(String),
    /// The release list or a download could not be fetched.
    #[error("{what}: {reason}")]
    Network {
        /// What was being fetched.
        what: String,
        /// Why it failed.
        reason: String,
    },
    /// The release list is not what the server promised.
    #[error("the list of releases of {component} is not valid: {reason}")]
    BadReleaseList {
        /// The tool.
        component: Component,
        /// What is wrong.
        reason: String,
    },
    /// Nothing matches what was asked for.
    #[error("{0}")]
    NotFound(String),
    /// A release has no checksum for its archive.
    #[error("the release has no checksum for {0}; refusing to install it unchecked")]
    NoChecksum(String),
    /// The archive does not match its checksum.
    #[error("{name} does not match its checksum (expected {expected}, got {actual})")]
    ChecksumMismatch {
        /// The archive.
        name: String,
        /// The published digest.
        expected: String,
        /// The digest of what was downloaded.
        actual: String,
    },
    /// The archive holds something that must not be unpacked.
    #[error("unsafe archive: {0}")]
    UnsafeArchive(String),
    /// The archive unpacked, but is not a release of the tool.
    #[error("the archive of {component} {version} has no bin/{executable}")]
    NotARelease {
        /// The tool.
        component: Component,
        /// The version.
        version: Version,
        /// The executable that should be there.
        executable: String,
    },
    /// The version is not installed.
    #[error("{component} {version} is not installed")]
    NotInstalled {
        /// The tool.
        component: Component,
        /// The version.
        version: Version,
    },
    /// The version is the one in use.
    #[error(
        "{component} {version} is the active version; switch to another first, or pass --force"
    )]
    Active {
        /// The tool.
        component: Component,
        /// The version.
        version: Version,
    },
    /// A filesystem operation failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// A command was used wrongly.
    #[error("{0}")]
    Usage(String),
    /// The home directory cannot be found.
    #[error("cannot find a home directory: set DRYAD_HOME or HOME")]
    NoHome,
}

/// Wraps an I/O error with the path it concerns.
pub fn io(path: impl Into<PathBuf>) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.into();
    move |source| Error::Io { path, source }
}
