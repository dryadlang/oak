//! Oak's store: fetched package trees, addressed by their canonical tree hash.
//!
//! ```text
//! <root>/
//!   store/sha256/<64 hex digits>/   one package tree per hash, read-only
//!   tmp/                            where trees are built before they are moved in
//! ```
//!
//! Because the name is the hash of the content, an entry can be shared by every
//! project, never goes stale, and can be checked at any time ([`Store::verify`]).
//! Entries appear atomically: a tree is fetched and hashed in `tmp/`, then renamed
//! into place, so a reader never sees a half-written package and two processes
//! adding the same package do not conflict.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use oak_source::{Source, SourceError};
use oak_spec::{LockedSource, TreeHash};
use oak_tree::TreeError;

/// Why a store operation failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// A filesystem operation failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// Neither `OAK_HOME` nor `HOME` is set, so there is no default location.
    #[error("cannot locate the Oak home: set OAK_HOME or HOME")]
    NoHome,
    /// Fetching the package failed.
    #[error(transparent)]
    Source(#[from] SourceError),
    /// The fetched tree could not be hashed.
    #[error(transparent)]
    Tree(#[from] TreeError),
    /// The fetched files do not match the hash the lockfile expects.
    #[error("checksum mismatch for {pin}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        /// What was fetched.
        pin: LockedSource,
        /// The hash the lockfile records.
        expected: TreeHash,
        /// The hash of what was fetched.
        actual: TreeHash,
    },
    /// The store has no entry with this hash.
    #[error("{0} is not in the store")]
    Missing(TreeHash),
    /// An entry's files no longer match its name.
    #[error("store entry {expected} is corrupt: its files hash to {actual}")]
    Corrupt {
        /// The hash the entry is named by.
        expected: TreeHash,
        /// The hash of the files now.
        actual: TreeHash,
    },
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_owned(),
        source,
    }
}

/// The Oak home: `OAK_HOME` if set and non-empty, else `$HOME/.oak`.
fn home_from(oak_home: Option<OsString>, home: Option<OsString>) -> Result<PathBuf, StoreError> {
    match (
        oak_home.filter(|v| !v.is_empty()),
        home.filter(|v| !v.is_empty()),
    ) {
        (Some(oak_home), _) => Ok(PathBuf::from(oak_home)),
        (None, Some(home)) => Ok(PathBuf::from(home).join(".oak")),
        (None, None) => Err(StoreError::NoHome),
    }
}

/// A store rooted in a directory.
#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// The default Oak home (see [`Store::default_root`]) as a store.
    pub fn open_default() -> Result<Self, StoreError> {
        Self::open(Self::default_root()?)
    }

    /// `OAK_HOME`, or `~/.oak`.
    pub fn default_root() -> Result<PathBuf, StoreError> {
        home_from(std::env::var_os("OAK_HOME"), std::env::var_os("HOME"))
    }

    /// Opens the store in `root`, creating its directories.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let store = Self { root: root.into() };
        for dir in [store.entries_dir(), store.tmp_dir()] {
            fs::create_dir_all(&dir).map_err(io_error(&dir))?;
        }
        Ok(store)
    }

    /// The directory the store lives in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn entries_dir(&self) -> PathBuf {
        self.root.join("store").join("sha256")
    }

    fn tmp_dir(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// Where the entry for `hash` is (or would be).
    pub fn entry_path(&self, hash: &TreeHash) -> PathBuf {
        self.entries_dir().join(hash.hex())
    }

    /// Whether an entry for `hash` exists. It does not check the files; see
    /// [`Store::verify`].
    pub fn contains(&self, hash: &TreeHash) -> bool {
        self.entry_path(hash).is_dir()
    }

    /// Makes sure the package `pin` is in the store and returns its hash.
    ///
    /// With `expected` (from a lockfile): if that entry exists nothing is
    /// fetched, and otherwise what is fetched must hash to it or nothing is
    /// stored. Without it, whatever is fetched is stored under its own hash.
    pub fn fetch(
        &self,
        source: &dyn Source,
        pin: &LockedSource,
        expected: Option<&TreeHash>,
    ) -> Result<TreeHash, StoreError> {
        if let Some(hash) = expected.filter(|hash| self.contains(hash)) {
            return Ok(*hash);
        }
        let scratch = tempfile::Builder::new()
            .prefix("fetch-")
            .tempdir_in(self.tmp_dir())
            .map_err(io_error(&self.tmp_dir()))?;
        source.fetch(pin, scratch.path())?;
        let actual = oak_tree::hash_dir(scratch.path())?;
        if let Some(expected) = expected.filter(|expected| *expected != &actual) {
            return Err(StoreError::ChecksumMismatch {
                pin: pin.clone(),
                expected: *expected,
                actual,
            });
        }
        self.insert(scratch.path(), &actual)?;
        Ok(actual)
    }

    /// Moves a finished tree into place, unless an entry already exists.
    fn insert(&self, tree: &Path, hash: &TreeHash) -> Result<(), StoreError> {
        let target = self.entry_path(hash);
        match fs::rename(tree, &target) {
            Ok(()) => set_read_only(&target),
            // Someone else stored the same content first: that is the same entry.
            Err(_) if self.contains(hash) => Ok(()),
            Err(source) => Err(StoreError::Io {
                path: target,
                source,
            }),
        }
    }

    /// Re-hashes the entry's files and returns its path if they still match the
    /// hash it is named by.
    pub fn verify(&self, hash: &TreeHash) -> Result<PathBuf, StoreError> {
        let path = self.entry_path(hash);
        if !path.is_dir() {
            return Err(StoreError::Missing(*hash));
        }
        let actual = oak_tree::hash_dir(&path)?;
        match actual == *hash {
            true => Ok(path),
            false => Err(StoreError::Corrupt {
                expected: *hash,
                actual,
            }),
        }
    }

    /// The hashes of every entry, in order.
    pub fn list(&self) -> Result<Vec<TreeHash>, StoreError> {
        let dir = self.entries_dir();
        let mut hashes: Vec<TreeHash> = fs::read_dir(&dir)
            .map_err(io_error(&dir))?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                format!("sha256:{}", entry.file_name().to_str()?)
                    .parse()
                    .ok()
            })
            .collect();
        hashes.sort();
        Ok(hashes)
    }

    /// Deletes an entry. Returns whether there was one.
    pub fn remove(&self, hash: &TreeHash) -> Result<bool, StoreError> {
        let path = self.entry_path(hash);
        if !path.is_dir() {
            return Ok(false);
        }
        set_writable(&path)?;
        fs::remove_dir_all(&path).map_err(io_error(&path))?;
        Ok(true)
    }
}

/// `root` and everything below it, parents before their children.
fn paths_below(root: &Path) -> Result<Vec<PathBuf>, StoreError> {
    let mut all = vec![root.to_owned()];
    let mut next = 0;
    while let Some(dir) = all.get(next).cloned() {
        next += 1;
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&dir).map_err(io_error(&dir))? {
            all.push(entry.map_err(io_error(&dir))?.path());
        }
    }
    Ok(all)
}

#[cfg(unix)]
fn change_mode(path: &Path, change: impl Fn(u32) -> u32) -> Result<(), StoreError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::symlink_metadata(path)
        .map_err(io_error(path))?
        .permissions()
        .mode();
    fs::set_permissions(path, fs::Permissions::from_mode(change(mode))).map_err(io_error(path))
}

#[cfg(not(unix))]
fn change_mode(_: &Path, _: impl Fn(u32) -> u32) -> Result<(), StoreError> {
    Ok(())
}

/// Removes write permission from the whole entry, so an installed package
/// cannot be changed by accident.
fn set_read_only(root: &Path) -> Result<(), StoreError> {
    paths_below(root)?
        .iter()
        .try_for_each(|path| change_mode(path, |mode| mode & !0o222))
}

/// Gives the owner write permission back, so the entry can be deleted.
fn set_writable(root: &Path) -> Result<(), StoreError> {
    paths_below(root)?
        .iter()
        .try_for_each(|path| change_mode(path, |mode| mode | 0o200))
}

#[cfg(test)]
mod tests;
