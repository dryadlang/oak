//! The resolver's [`Provider`], backed by git sources and the store.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use oak_resolve::{Candidate, Metadata, Provider, ProviderError};
use oak_source::{GitOptions, GitSource, SourceError};
use oak_spec::{Dependency, LockedSource, Manifest, ManifestError, PackageName, Source, TreeHash};
use oak_store::{Store, StoreError};
use semver::Version;

use crate::Project;

/// Why a package could not be looked at.
#[derive(Debug, thiserror::Error)]
pub enum ProviderFailure {
    /// The package has no `oak.toml`.
    #[error("{what} has no oak.toml, so it is not an Oak package")]
    NoManifest {
        /// Where the package is.
        what: String,
    },
    /// The package's `oak.toml` is invalid.
    #[error("{what}: oak.toml: {error}")]
    InvalidManifest {
        /// Where the package is.
        what: String,
        /// What is wrong.
        error: ManifestError,
    },
    /// The package calls itself something other than the dependency key.
    #[error("{what} is named {found} in its oak.toml, but it is used as {expected}")]
    NameMismatch {
        /// Where the package is.
        what: String,
        /// The name it was asked for under.
        expected: PackageName,
        /// The name it declares.
        found: PackageName,
    },
    /// The tag says one version and the package declares another.
    #[error("{what} declares version {found} in its oak.toml, but is tagged {expected}")]
    VersionMismatch {
        /// Where the package is.
        what: String,
        /// The version the tag names.
        expected: Version,
        /// The version it declares.
        found: Version,
    },
    /// A package other than the project depends on a local directory.
    #[error("{package} depends on {dependency} by path: only the project itself may use path dependencies")]
    TransitivePath {
        /// The package that asks.
        package: PackageName,
        /// The dependency.
        dependency: PackageName,
    },
    /// A filesystem operation failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path involved.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// Fetching failed.
    #[error(transparent)]
    Source(#[from] SourceError),
    /// The store failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Answers the resolver's questions by asking git and reading packages from the
/// store.
pub struct SourceProvider<'a> {
    project: &'a Project,
    store: &'a Store,
    git: &'a GitOptions,
    sources: RefCell<BTreeMap<String, GitSource>>,
    stored: RefCell<BTreeMap<String, TreeHash>>,
}

impl<'a> SourceProvider<'a> {
    /// A provider for `project`, fetching into `store` with `git`.
    pub fn new(project: &'a Project, store: &'a Store, git: &'a GitOptions) -> Self {
        Self {
            project,
            store,
            git,
            sources: RefCell::default(),
            stored: RefCell::default(),
        }
    }

    fn git_source(&self, url: &str) -> Result<GitSource, ProviderFailure> {
        if let Some(source) = self.sources.borrow().get(url) {
            return Ok(source.clone());
        }
        let source = GitSource::with_options(url, self.git.clone())?;
        self.sources
            .borrow_mut()
            .insert(url.to_owned(), source.clone());
        Ok(source)
    }

    /// Puts a git package in the store (once) and returns its tree hash.
    fn store_git(&self, url: &str, pin: &LockedSource) -> Result<TreeHash, ProviderFailure> {
        let key = pin.to_string();
        if let Some(hash) = self.stored.borrow().get(&key) {
            return Ok(*hash);
        }
        let hash = self.store.fetch(&self.git_source(url)?, pin, None)?;
        self.stored.borrow_mut().insert(key, hash);
        Ok(hash)
    }

    /// The manifest of a candidate, with where it was read from.
    fn read(&self, pin: &LockedSource) -> Result<(Manifest, Option<TreeHash>), ProviderFailure> {
        match pin {
            LockedSource::Git { url, .. } => {
                let hash = self.store_git(url, pin)?;
                let manifest = read_manifest(&self.store.entry_path(&hash), &pin.to_string())?;
                Ok((manifest, Some(hash)))
            }
            LockedSource::Path(path) => {
                let manifest = read_manifest(&self.project.dir().join(path), &pin.to_string())?;
                Ok((manifest, None))
            }
        }
    }
}

/// Reads and validates `<dir>/oak.toml`.
fn read_manifest(dir: &Path, what: &str) -> Result<Manifest, ProviderFailure> {
    let path = dir.join("oak.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(ProviderFailure::NoManifest {
                what: what.to_owned(),
            });
        }
        Err(source) => return Err(ProviderFailure::Io { path, source }),
    };
    Manifest::parse(&text).map_err(|error| ProviderFailure::InvalidManifest {
        what: what.to_owned(),
        error,
    })
}

impl Provider for SourceProvider<'_> {
    fn candidates(
        &self,
        _name: &PackageName,
        source: &Source,
    ) -> Result<Vec<Candidate>, ProviderError> {
        match source {
            Source::Path(path) => {
                let pin = LockedSource::Path(path.clone());
                let (manifest, _) = self.read(&pin)?;
                Ok(vec![Candidate {
                    version: manifest.package.version,
                    pin,
                }])
            }
            Source::Git { url, selector } => {
                let found = match self.git_source(url)?.select(selector) {
                    Ok(found) => found,
                    Err(SourceError::NotFound(_)) => return Ok(Vec::new()),
                    Err(error) => return Err(ProviderFailure::from(error).into()),
                };
                let mut candidates = Vec::new();
                for candidate in found {
                    // A version tag names the version; anything else has to be
                    // looked at to find out.
                    let version = match candidate.version {
                        Some(version) => version,
                        None => self.read(&candidate.pin)?.0.package.version,
                    };
                    candidates.push(Candidate {
                        version,
                        pin: candidate.pin,
                    });
                }
                Ok(candidates)
            }
        }
    }

    fn metadata(
        &self,
        name: &PackageName,
        candidate: &Candidate,
    ) -> Result<Metadata, ProviderError> {
        let what = candidate.pin.to_string();
        let (manifest, checksum) = self.read(&candidate.pin)?;
        if &manifest.package.name != name {
            return Err(ProviderFailure::NameMismatch {
                what,
                expected: name.clone(),
                found: manifest.package.name,
            }
            .into());
        }
        if manifest.package.version != candidate.version {
            return Err(ProviderFailure::VersionMismatch {
                what,
                expected: candidate.version.clone(),
                found: manifest.package.version,
            }
            .into());
        }
        if let Some((dependency, _)) = manifest
            .dependencies
            .iter()
            .find(|(_, d)| matches!(d.source, Source::Path(_)))
        {
            return Err(ProviderFailure::TransitivePath {
                package: name.clone(),
                dependency: dependency.clone(),
            }
            .into());
        }
        let dependencies: BTreeMap<PackageName, Dependency> = manifest.dependencies;
        Ok(Metadata {
            dependencies,
            checksum,
        })
    }
}
