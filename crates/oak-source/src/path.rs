use std::fs;
use std::path::{Path, PathBuf};

use oak_spec::LockedSource;

use crate::{Source, SourceError};

/// A package in a local directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSource {
    root: PathBuf,
}

impl PathSource {
    /// A source for the package in `root`. The path is used as given, so the
    /// caller resolves relative paths against the manifest.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The pin for this directory.
    pub fn pin(&self) -> LockedSource {
        LockedSource::Path(self.root.clone())
    }
}

impl Source for PathSource {
    fn fetch(&self, pin: &LockedSource, dest: &Path) -> Result<(), SourceError> {
        if pin != &self.pin() {
            return Err(SourceError::PinMismatch {
                pin: pin.clone(),
                source_name: format!("path+{}", self.root.display()),
            });
        }
        let empty = fs::read_dir(dest)
            .map_err(|source| SourceError::Io {
                path: dest.to_owned(),
                source,
            })?
            .next()
            .is_none();
        if !empty {
            return Err(SourceError::DestinationNotEmpty(dest.to_owned()));
        }
        Ok(oak_tree::copy_tree(&self.root, dest)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn package() -> TempDir {
        let dir = TempDir::new().unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/a.dyd"), "one").unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git/HEAD"), "ref").unwrap();
        dir
    }

    #[test]
    fn fetching_copies_the_package_without_git_metadata() {
        let from = package();
        let source = PathSource::new(from.path());
        let to = TempDir::new().unwrap();
        source.fetch(&source.pin(), to.path()).unwrap();
        assert_eq!(
            fs::read_to_string(to.path().join("src/a.dyd")).unwrap(),
            "one"
        );
        assert!(!to.path().join(".git").exists());
    }

    #[test]
    fn a_pin_for_another_directory_is_refused() {
        let source = PathSource::new(package().keep());
        let other = LockedSource::Path("/elsewhere".into());
        let to = TempDir::new().unwrap();
        assert!(matches!(
            source.fetch(&other, to.path()),
            Err(SourceError::PinMismatch { .. })
        ));
        let git = LockedSource::Git {
            url: "https://h/x".into(),
            commit: "a".repeat(40),
        };
        assert!(matches!(
            source.fetch(&git, to.path()),
            Err(SourceError::PinMismatch { .. })
        ));
    }

    #[test]
    fn the_destination_must_be_empty_and_exist() {
        let from = package();
        let source = PathSource::new(from.path());
        let to = TempDir::new().unwrap();
        fs::write(to.path().join("old"), "x").unwrap();
        assert!(matches!(
            source.fetch(&source.pin(), to.path()),
            Err(SourceError::DestinationNotEmpty(_))
        ));
        let missing = to.path().join("missing");
        assert!(matches!(
            source.fetch(&source.pin(), &missing),
            Err(SourceError::Io { .. })
        ));
    }

    #[test]
    fn tree_rule_violations_surface() {
        let from = package();
        std::os::unix::fs::symlink("src", from.path().join("link")).unwrap();
        let source = PathSource::new(from.path());
        let to = TempDir::new().unwrap();
        assert!(matches!(
            source.fetch(&source.pin(), to.path()),
            Err(SourceError::Tree(_))
        ));
    }
}
