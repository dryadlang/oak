use std::path::{Path, PathBuf};

/// A directory with an `oak.toml`.
#[derive(Debug, Clone)]
pub struct Project {
    dir: PathBuf,
}

impl Project {
    /// The project in `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The project directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `oak.toml`.
    pub fn manifest_path(&self) -> PathBuf {
        self.dir.join("oak.toml")
    }

    /// `oak.lock`.
    pub fn lock_path(&self) -> PathBuf {
        self.dir.join("oak.lock")
    }

    /// `dryad_modules/`, where the Dryad runtime looks for packages.
    pub fn modules_dir(&self) -> PathBuf {
        self.dir.join("dryad_modules")
    }
}
