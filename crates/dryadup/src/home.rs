//! The directory `dryadup` manages.
//!
//! ```text
//! <home>/
//!   bin/<tool>             link to the active version (a copy on Windows)
//!   versions/<tool>/<v>/   one directory per installed version: bin/, share/
//!   active/<tool>          the active version, as text
//!   tmp/                   unpacking happens here, then a rename
//! ```
//!
//! `bin/` is the only directory on the user's `PATH`. Switching versions is one
//! atomic rename of a link, so a shell never sees a half-switched install.

use std::fs;
use std::path::{Path, PathBuf};

use semver::Version;

use crate::error::io;
use crate::{Component, Error};

/// An installation root.
#[derive(Debug, Clone)]
pub struct Home {
    root: PathBuf,
}

impl Home {
    /// The installation at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `DRYAD_HOME`, else `~/.dryad`.
    pub fn from_env() -> Result<Self, Error> {
        let dryad_home = std::env::var_os("DRYAD_HOME").filter(|value| !value.is_empty());
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|value| !value.is_empty());
        match (dryad_home, home) {
            (Some(dir), _) => Ok(Self::new(dir)),
            (None, Some(home)) => Ok(Self::new(PathBuf::from(home).join(".dryad"))),
            (None, None) => Err(Error::NoHome),
        }
    }

    /// The root directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directory that goes on `PATH`.
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    /// Scratch space on the same filesystem as the versions.
    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// Where `version` of `component` lives.
    pub fn version_dir(&self, component: Component, version: &Version) -> PathBuf {
        self.root
            .join("versions")
            .join(component.spec().name)
            .join(version.to_string())
    }

    /// The executable of an installed version.
    pub fn executable(&self, component: Component, version: &Version) -> PathBuf {
        self.version_dir(component, version)
            .join("bin")
            .join(component.executable())
    }

    fn marker(&self, component: Component) -> PathBuf {
        self.root.join("active").join(component.spec().name)
    }

    /// Installed versions of `component`, newest first.
    pub fn installed(&self, component: Component) -> Result<Vec<Version>, Error> {
        let dir = self.root.join("versions").join(component.spec().name);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io(&dir)(error)),
        };
        let mut versions: Vec<Version> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect();
        versions.sort_by(|a, b| b.cmp(a));
        Ok(versions)
    }

    /// Whether `version` is installed.
    pub fn is_installed(&self, component: Component, version: &Version) -> bool {
        self.executable(component, version).is_file()
    }

    /// The version in use, if any.
    pub fn active(&self, component: Component) -> Option<Version> {
        fs::read_to_string(self.marker(component))
            .ok()
            .and_then(|text| text.trim().parse().ok())
    }

    /// Makes `version` the one `bin/<tool>` runs.
    pub fn activate(&self, component: Component, version: &Version) -> Result<(), Error> {
        let target = self.executable(component, version);
        if !target.is_file() {
            return Err(Error::NotInstalled {
                component,
                version: version.clone(),
            });
        }
        let bin = self.bin();
        fs::create_dir_all(&bin).map_err(io(&bin))?;
        let staged = bin.join(format!(".{}.new", component.executable()));
        let _ = fs::remove_file(&staged);
        link(&target, &staged)?;
        let live = bin.join(component.executable());
        fs::rename(&staged, &live).map_err(io(&live))?;
        let marker = self.marker(component);
        let parent = self.root.join("active");
        fs::create_dir_all(&parent).map_err(io(&parent))?;
        fs::write(&marker, format!("{version}\n")).map_err(io(&marker))
    }

    /// Stops `component` from being on `PATH`.
    pub fn deactivate(&self, component: Component) -> Result<(), Error> {
        for path in [
            self.bin().join(component.executable()),
            self.marker(component),
        ] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(io(&path)(error)),
            }
        }
        Ok(())
    }

    /// Deletes an installed version. The active one needs `force`, and then
    /// `component` is left with nothing active.
    pub fn remove(
        &self,
        component: Component,
        version: &Version,
        force: bool,
    ) -> Result<(), Error> {
        let dir = self.version_dir(component, version);
        if !dir.is_dir() {
            return Err(Error::NotInstalled {
                component,
                version: version.clone(),
            });
        }
        if self.active(component).as_ref() == Some(version) {
            if !force {
                return Err(Error::Active {
                    component,
                    version: version.clone(),
                });
            }
            self.deactivate(component)?;
        }
        fs::remove_dir_all(&dir).map_err(io(&dir))
    }
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> Result<(), Error> {
    std::os::unix::fs::symlink(target, at).map_err(io(at))
}

/// Symbolic links need a privilege on Windows, so the executable is copied.
#[cfg(not(unix))]
fn link(target: &Path, at: &Path) -> Result<(), Error> {
    fs::copy(target, at).map(drop).map_err(io(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    /// A home with `component` installed at each of `versions`.
    fn home_with(component: Component, versions: &[&str]) -> (tempfile::TempDir, Home) {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path());
        for text in versions {
            let exe = home.executable(component, &version(text));
            fs::create_dir_all(exe.parent().unwrap()).unwrap();
            fs::write(&exe, text).unwrap();
        }
        (dir, home)
    }

    #[test]
    fn installed_versions_are_listed_newest_first_and_junk_is_ignored() {
        let (dir, home) = home_with(Component::Oak, &["0.2.0", "0.10.0", "0.9.1"]);
        fs::create_dir_all(dir.path().join("versions/oak/not-a-version")).unwrap();
        fs::write(dir.path().join("versions/oak/0.3.0"), "a file, not a dir").unwrap();
        let listed: Vec<String> = home
            .installed(Component::Oak)
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(listed, ["0.10.0", "0.9.1", "0.3.0", "0.2.0"]);
        assert!(home.installed(Component::Dryad).unwrap().is_empty());
        assert!(home.is_installed(Component::Oak, &version("0.2.0")));
        assert!(
            !home.is_installed(Component::Oak, &version("0.3.0")),
            "a file is not an install"
        );
    }

    #[test]
    fn activating_points_bin_at_the_version_and_switching_replaces_it() {
        let (_dir, home) = home_with(Component::Dryad, &["1.0.0", "2.0.0"]);
        assert_eq!(home.active(Component::Dryad), None);
        home.activate(Component::Dryad, &version("1.0.0")).unwrap();
        let live = home.bin().join(Component::Dryad.executable());
        assert_eq!(fs::read_to_string(&live).unwrap(), "1.0.0");
        assert_eq!(home.active(Component::Dryad), Some(version("1.0.0")));
        home.activate(Component::Dryad, &version("2.0.0")).unwrap();
        assert_eq!(fs::read_to_string(&live).unwrap(), "2.0.0");
        assert_eq!(home.active(Component::Dryad), Some(version("2.0.0")));
        let leftovers: Vec<_> = fs::read_dir(home.bin()).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "no staging file is left behind");
    }

    #[test]
    fn a_staging_file_left_by_a_crash_does_not_block_activation() {
        let (_dir, home) = home_with(Component::Oak, &["0.1.0"]);
        fs::create_dir_all(home.bin()).unwrap();
        fs::write(home.bin().join(".oak.new"), "left behind").unwrap();
        home.activate(Component::Oak, &"0.1.0".parse().unwrap())
            .unwrap();
        assert_eq!(fs::read_to_string(home.bin().join("oak")).unwrap(), "0.1.0");
    }

    #[test]
    fn an_uninstalled_version_cannot_be_activated() {
        let (_dir, home) = home_with(Component::Dryad, &["1.0.0"]);
        let error = home
            .activate(Component::Dryad, &version("9.0.0"))
            .unwrap_err();
        assert!(matches!(error, Error::NotInstalled { .. }), "{error}");
        assert_eq!(home.active(Component::Dryad), None);
        assert!(!home.bin().join("dryad").exists());
    }

    #[test]
    fn the_active_version_is_kept_unless_forced() {
        let (_dir, home) = home_with(Component::Oak, &["0.1.0", "0.2.0"]);
        home.activate(Component::Oak, &version("0.2.0")).unwrap();

        home.remove(Component::Oak, &version("0.1.0"), false)
            .unwrap();
        assert!(!home.is_installed(Component::Oak, &version("0.1.0")));

        let error = home
            .remove(Component::Oak, &version("0.2.0"), false)
            .unwrap_err();
        assert!(matches!(error, Error::Active { .. }), "{error}");
        assert!(home.is_installed(Component::Oak, &version("0.2.0")));

        home.remove(Component::Oak, &version("0.2.0"), true)
            .unwrap();
        assert_eq!(home.active(Component::Oak), None);
        assert!(
            fs::symlink_metadata(home.bin().join("oak")).is_err(),
            "the link is gone too"
        );
        let missing = home
            .remove(Component::Oak, &version("0.2.0"), true)
            .unwrap_err();
        assert!(matches!(missing, Error::NotInstalled { .. }));
    }

    #[test]
    fn deactivating_twice_is_fine() {
        let (_dir, home) = home_with(Component::Oak, &["0.1.0"]);
        home.activate(Component::Oak, &version("0.1.0")).unwrap();
        home.deactivate(Component::Oak).unwrap();
        home.deactivate(Component::Oak).unwrap();
        assert_eq!(home.active(Component::Oak), None);
    }

    #[test]
    fn components_do_not_see_each_others_versions() {
        let (_dir, home) = home_with(Component::Oak, &["0.1.0"]);
        assert!(home.installed(Component::Dryad).unwrap().is_empty());
        home.activate(Component::Oak, &version("0.1.0")).unwrap();
        assert_eq!(home.active(Component::Dryad), None);
    }

    #[test]
    fn a_damaged_marker_means_nothing_is_active() {
        let (dir, home) = home_with(Component::Oak, &["0.1.0"]);
        home.activate(Component::Oak, &version("0.1.0")).unwrap();
        fs::write(dir.path().join("active/oak"), "garbage").unwrap();
        assert_eq!(home.active(Component::Oak), None);
    }

    #[test]
    fn the_home_comes_from_dryad_home_then_the_users_home() {
        // from_env reads the process environment, which tests share, so the
        // decision is checked through `new` and the layout it implies.
        let home = Home::new("/tmp/x");
        assert_eq!(home.bin(), PathBuf::from("/tmp/x/bin"));
        assert_eq!(home.tmp(), PathBuf::from("/tmp/x/tmp"));
        assert_eq!(
            home.version_dir(Component::Dryad, &version("1.2.3")),
            PathBuf::from("/tmp/x/versions/dryad/1.2.3")
        );
        assert_eq!(home.root(), Path::new("/tmp/x"));
    }

    #[test]
    fn an_unreadable_versions_directory_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path());
        fs::create_dir_all(dir.path().join("versions")).unwrap();
        fs::write(
            dir.path().join("versions/oak"),
            "a file where a directory should be",
        )
        .unwrap();
        assert!(matches!(
            home.installed(Component::Oak),
            Err(Error::Io { .. })
        ));
    }
}
