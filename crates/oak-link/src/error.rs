use std::io;
use std::path::PathBuf;

use oak_tree::TreeError;

/// Why the modules directory could not be updated.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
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
    /// A directory Oak did not install is where a package should go.
    #[error("{} exists and was not installed by Oak; move it away to install the package", .0.display())]
    Occupied(PathBuf),
    /// The record of installed packages cannot be read.
    #[error("{}: {reason}; delete the file to start over", path.display())]
    BadState {
        /// The state file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
}
