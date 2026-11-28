use std::io;
use std::path::PathBuf;

use oak_spec::LockedSource;
use oak_tree::TreeError;

/// Why a package could not be found or fetched.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// The `git` program could not be started.
    #[error("cannot run `{0}`: is git installed?")]
    GitNotFound(String),
    /// A git command failed.
    #[error("git {operation} failed: {stderr}")]
    GitFailed {
        /// The git subcommand, for example `ls-remote`.
        operation: &'static str,
        /// What git printed on its error stream.
        stderr: String,
    },
    /// The URL is not an accepted git URL.
    #[error("unsupported git URL {0:?}: use https://, ssh:// or user@host:path")]
    InvalidUrl(String),
    /// A tag, branch or revision is not an acceptable git reference.
    #[error("invalid {kind} {value:?}")]
    InvalidReference {
        /// `tag`, `branch` or `rev`.
        kind: &'static str,
        /// The rejected value.
        value: String,
    },
    /// The repository has no such tag, branch, revision or matching version.
    #[error("{0} not found")]
    NotFound(String),
    /// The pin belongs to a different source than the one asked to fetch it.
    #[error("{pin} is not provided by {source_name}")]
    PinMismatch {
        /// The pin that was asked for.
        pin: LockedSource,
        /// This source.
        source_name: String,
    },
    /// The destination directory has files in it.
    #[error("{} is not empty", .0.display())]
    DestinationNotEmpty(PathBuf),
    /// A filesystem operation failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The package tree broke a tree rule (symlink, special file, name).
    #[error(transparent)]
    Tree(#[from] TreeError),
}
