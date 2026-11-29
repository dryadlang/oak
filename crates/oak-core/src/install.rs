use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use oak_link::{CopyLinker, LinkEntry, Linker};
use oak_registry::Registry;
use oak_resolve::{resolve, Options};
use oak_source::{GitOptions, GitSource};
use oak_spec::{LockedPackage, LockedSource, Lockfile, Manifest, PackageName, TreeHash};
use oak_store::{Store, StoreError};

use crate::provider::SourceProvider;
use crate::{Event, InstallError, Project};

/// How an installation treats the lockfile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Use the lockfile while it matches the manifest; otherwise resolve
    /// (keeping the locked versions where they still fit) and rewrite it.
    Normal,
    /// Never change the lockfile: fail if it is missing or out of date.
    Locked,
    /// Ignore the locked versions and take the newest allowed.
    Update,
}

/// What an installation did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// `oak.lock` was written.
    pub lock_written: bool,
    /// Packages in the lockfile.
    pub packages: usize,
    /// Packages that had to be fetched.
    pub fetched: usize,
    /// Packages that were already in the store.
    pub cached: usize,
    /// Packages installed or replaced in `dryad_modules/`.
    pub linked: usize,
    /// Packages removed from `dryad_modules/`.
    pub removed: usize,
}

/// Installs a project's dependencies.
pub struct Installer {
    pub(crate) project: Project,
    pub(crate) store: Store,
    pub(crate) git: GitOptions,
    pub(crate) registry: Option<Box<dyn Registry>>,
    linker: Box<dyn Linker>,
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> InstallError + '_ {
    move |source| InstallError::Io {
        path: path.to_owned(),
        source,
    }
}

/// What the lockfile should say the manifest asked for.
fn requirements(manifest: &Manifest) -> BTreeMap<PackageName, String> {
    manifest
        .dependencies
        .iter()
        .map(|(name, dependency)| (name.clone(), dependency.source.to_string()))
        .collect()
}

/// Why `lock` no longer matches the manifest, or `None` when it does.
fn staleness(lock: &Lockfile, manifest: &Manifest) -> Option<String> {
    let wanted = requirements(manifest);
    let changed = wanted
        .keys()
        .chain(lock.requires.keys())
        .find(|name| wanted.get(*name) != lock.requires.get(*name))?;
    Some(format!("{changed} changed"))
}

impl Installer {
    /// An installer for `project` using `store`, copying packages into place.
    pub fn new(project: Project, store: Store) -> Self {
        Self {
            project,
            store,
            git: GitOptions::default(),
            registry: None,
            linker: Box::new(CopyLinker),
        }
    }

    /// Runs git with `options` (allowed transports, extra configuration).
    #[must_use]
    pub fn with_git_options(mut self, options: GitOptions) -> Self {
        self.git = options;
        self
    }

    /// Looks package names up in `registry` when a dependency is added by name.
    /// Installing never consults it.
    #[must_use]
    pub fn with_registry(mut self, registry: Box<dyn Registry>) -> Self {
        self.registry = Some(registry);
        self
    }

    /// Builds `dryad_modules/` with `linker` instead of copying.
    #[must_use]
    pub fn with_linker(mut self, linker: Box<dyn Linker>) -> Self {
        self.linker = linker;
        self
    }

    pub(crate) fn read_manifest(&self) -> Result<Manifest, InstallError> {
        let path = self.project.manifest_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Err(InstallError::NoManifest(path))
            }
            Err(error) => {
                return Err(InstallError::Io {
                    path,
                    source: error,
                })
            }
        };
        Manifest::parse(&text).map_err(|error| InstallError::Manifest { path, error })
    }

    pub(crate) fn read_lock(&self) -> Result<Option<Lockfile>, InstallError> {
        let path = self.project.lock_path();
        match fs::read_to_string(&path) {
            Ok(text) => Lockfile::parse(&text)
                .map(Some)
                .map_err(|error| InstallError::Lockfile { path, error }),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(InstallError::Io {
                path,
                source: error,
            }),
        }
    }

    /// Writes the lockfile if its text changed. Returns whether it did.
    fn write_lock(&self, lock: &Lockfile) -> Result<bool, InstallError> {
        let path = self.project.lock_path();
        let text = lock.to_toml();
        if fs::read_to_string(&path).is_ok_and(|current| current == text) {
            return Ok(false);
        }
        let temporary = path.with_extension("lock.tmp");
        fs::write(&temporary, text).map_err(io_error(&temporary))?;
        fs::rename(&temporary, &path).map_err(io_error(&path))?;
        Ok(true)
    }

    /// The lockfile to install from, and whether it is new.
    fn plan(
        &self,
        manifest: &Manifest,
        existing: Option<Lockfile>,
        mode: Mode,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<(Lockfile, bool), InstallError> {
        let current = existing
            .as_ref()
            .filter(|lock| staleness(lock, manifest).is_none());
        match (mode, existing.as_ref(), current) {
            (Mode::Locked, None, _) => return Err(InstallError::LockMissing),
            (Mode::Locked, Some(lock), None) => {
                let reason = staleness(lock, manifest).unwrap_or_default();
                return Err(InstallError::LockOutOfDate(reason));
            }
            (Mode::Normal | Mode::Locked, _, Some(lock)) => return Ok((lock.clone(), false)),
            _ => {}
        }
        on_event(Event::Resolving);
        let provider = SourceProvider::new(&self.project, &self.store, &self.git);
        let preferred = match mode {
            Mode::Update => None,
            _ => existing.as_ref(),
        };
        let resolution = resolve(
            manifest,
            &provider,
            &Options {
                locked: preferred,
                ..Options::default()
            },
        )?;
        Ok((resolution.into_lockfile()?, true))
    }

    /// Makes sure a locked git package is in the store with the recorded hash,
    /// repairing a damaged entry. Returns whether it had to be repaired.
    fn ensure_stored(
        &self,
        name: &PackageName,
        package: &LockedPackage,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<bool, InstallError> {
        let (LockedSource::Git { url, .. }, Some(checksum)) = (&package.source, package.checksum)
        else {
            return Ok(false);
        };
        let mut repaired = false;
        if self.store.contains(&checksum) {
            match self.store.verify(&checksum) {
                Ok(_) => {}
                Err(StoreError::Corrupt { .. }) => {
                    self.store.remove(&checksum)?;
                    on_event(Event::Repaired { name: name.clone() });
                    repaired = true;
                }
                Err(error) => return Err(error.into()),
            }
        }
        let source = GitSource::with_options(url.clone(), self.git.clone())?;
        self.store
            .fetch(&source, &package.source, Some(&checksum))?;
        Ok(repaired)
    }

    /// The directory to install a locked package from.
    fn link_entry(&self, name: &PackageName, package: &LockedPackage) -> LinkEntry {
        match (&package.source, package.checksum) {
            (LockedSource::Path(path), _) => LinkEntry {
                name: name.clone(),
                fingerprint: package.source.to_string(),
                source_dir: self.project.dir().join(path),
                mutable: true,
            },
            (LockedSource::Git { .. }, checksum) => {
                let hash = checksum.expect("a locked git package has a checksum");
                LinkEntry {
                    name: name.clone(),
                    fingerprint: hash.to_string(),
                    source_dir: self.store.entry_path(&hash),
                    mutable: false,
                }
            }
        }
    }

    /// Makes `dryad_modules/` match `oak.toml`.
    pub fn install(
        &self,
        mode: Mode,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<Report, InstallError> {
        let manifest = self.read_manifest()?;
        let existing = self.read_lock()?;
        // What the store held before this run, so packages fetched while
        // resolving still count as fetched.
        let before: BTreeSet<TreeHash> = self.store.list()?.into_iter().collect();
        let (lock, is_new) = self.plan(&manifest, existing, mode, on_event)?;
        let mut report = Report {
            packages: lock.packages.len(),
            ..Report::default()
        };
        if is_new {
            report.lock_written = self.write_lock(&lock)?;
            if report.lock_written {
                on_event(Event::LockWritten);
            }
        }

        let missing: BTreeSet<&PackageName> = lock
            .packages
            .iter()
            .filter(|(_, package)| package.checksum.is_some_and(|hash| !before.contains(&hash)))
            .map(|(name, _)| name)
            .collect();
        let mut position = 0;
        for (name, package) in &lock.packages {
            if missing.contains(name) {
                position += 1;
                on_event(Event::Fetching {
                    name: name.clone(),
                    version: package.version.clone(),
                    position,
                    total: missing.len(),
                });
            }
            let repaired = self.ensure_stored(name, package, on_event)?;
            let Some(checksum) = package.checksum else {
                continue;
            };
            let cached = before.contains(&checksum) && !repaired;
            match cached {
                true => report.cached += 1,
                false => report.fetched += 1,
            }
            on_event(Event::Stored {
                name: name.clone(),
                version: package.version.clone(),
                cached,
            });
        }

        let entries: Vec<LinkEntry> = lock
            .packages
            .iter()
            .map(|(name, package)| self.link_entry(name, package))
            .collect();
        on_event(Event::Linking);
        let linked = self.linker.sync(&self.project.modules_dir(), &entries)?;
        report.linked = linked.linked.len();
        report.removed = linked.removed.len();
        for name in linked.linked {
            let version = lock.packages[&name].version.clone();
            on_event(Event::Linked { name, version });
        }
        for name in linked.removed {
            on_event(Event::Removed { name });
        }
        Ok(report)
    }
}
