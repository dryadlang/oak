//! Changing the project: `oak init`, `oak add`, `oak remove`, and reading the
//! lockfile for `oak tree` and `oak why`.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use oak_spec::{Lockfile, PackageName};
use semver::Version;

use crate::edit::{self, new_manifest};
use crate::{Event, InstallError, Installer, Mode, Origin, Project, Report, SourceProvider};

/// What `oak add` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    /// The package.
    pub name: PackageName,
    /// The version that was found.
    pub version: Version,
    /// An existing dependency of the same name was replaced.
    pub replaced: bool,
    /// The installation that followed.
    pub report: Report,
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> InstallError + '_ {
    move |source| InstallError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Writes `text` to `path` through a temporary file, so the file is never half
/// written.
fn write_atomically(path: &Path, text: &str) -> Result<(), InstallError> {
    let scratch = path.with_extension("toml.oak-new");
    fs::write(&scratch, text).map_err(io_error(&scratch))?;
    fs::rename(&scratch, path).map_err(io_error(path))
}

/// Creates `oak.toml` in `project` for a package called `name`.
pub fn init(project: &Project, name: &PackageName) -> Result<(), InstallError> {
    let path = project.manifest_path();
    if path.exists() {
        return Err(InstallError::AlreadyExists(path));
    }
    fs::create_dir_all(project.dir()).map_err(io_error(project.dir()))?;
    write_atomically(&path, &new_manifest(name))
}

/// Reads `oak.lock`.
pub fn read_lock(project: &Project) -> Result<Lockfile, InstallError> {
    let path = project.lock_path();
    let text = fs::read_to_string(&path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => InstallError::NoLock,
        _ => InstallError::Io {
            path: path.clone(),
            source: error,
        },
    })?;
    Lockfile::parse(&text).map_err(|error| InstallError::Lockfile { path, error })
}

impl Installer {
    fn manifest_text(&self) -> Result<String, InstallError> {
        let path = self.project.manifest_path();
        fs::read_to_string(&path).map_err(|error| match error.kind() {
            ErrorKind::NotFound => InstallError::NoManifest(path),
            _ => InstallError::Io {
                path: self.project.manifest_path(),
                source: error,
            },
        })
    }

    /// Writes `text` as the manifest and installs. If installing fails, the
    /// manifest goes back to `original`, so a failed command changes nothing.
    fn change_manifest(
        &self,
        original: &str,
        text: &str,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<Report, InstallError> {
        let path = self.project.manifest_path();
        write_atomically(&path, text)?;
        self.install(Mode::Normal, on_event).inspect_err(|_| {
            // Best effort: the original error is the one worth reporting.
            let _ = write_atomically(&path, original);
        })
    }

    /// Adds a dependency to `oak.toml` and installs it.
    pub fn add(
        &self,
        origin: &Origin,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<Added, InstallError> {
        let original = self.manifest_text()?;
        let found = SourceProvider::new(&self.project, &self.store, &self.git).find(origin)?;
        let (text, replaced) = edit::add_dependency(&original, &found.name, &found.source)?;
        let report = self.change_manifest(&original, &text, on_event)?;
        Ok(Added {
            name: found.name,
            version: found.version,
            replaced,
            report,
        })
    }

    /// Removes a dependency from `oak.toml` and from `dryad_modules/`.
    pub fn remove(
        &self,
        name: &PackageName,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<Report, InstallError> {
        let original = self.manifest_text()?;
        let text = edit::remove_dependency(&original, name)?;
        self.change_manifest(&original, &text, on_event)
    }
}
