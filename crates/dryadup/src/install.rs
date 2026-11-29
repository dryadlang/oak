//! Installing, updating and listing versions.

use std::fs;

use semver::Version;

use crate::checksum;
use crate::error::io;
use crate::release::{pick, Selector, CHECKSUMS_ASSET};
use crate::unpack::unpack;
use crate::{Component, Error, Home, Source, Target};

/// Archives are bounded so a wrong URL cannot fill the disk.
const MAX_ARCHIVE_BYTES: u64 = 512 << 20;
const MAX_CHECKSUMS_BYTES: u64 = 1 << 20;

/// What to install.
#[derive(Debug, Clone)]
pub struct Request {
    /// The tool.
    pub component: Component,
    /// Which version.
    pub selector: Selector,
    /// Whether `latest` may be a pre-release.
    pub allow_prerelease: bool,
    /// Whether the version becomes the one on `PATH`.
    pub activate: bool,
}

impl Request {
    /// The newest stable version of `component`, made active.
    pub fn latest(component: Component) -> Self {
        Self {
            component,
            selector: Selector::Latest,
            allow_prerelease: false,
            activate: true,
        }
    }
}

/// Steps worth showing to someone waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The version to install has been chosen.
    Resolved {
        /// The tool.
        component: Component,
        /// The version.
        version: Version,
        /// It is already installed, so nothing is downloaded.
        cached: bool,
    },
    /// Bytes of an archive received so far.
    Downloading {
        /// The file.
        name: String,
        /// Bytes received.
        bytes: u64,
    },
    /// The archive's checksum is being checked.
    Verifying,
    /// The archive is being unpacked.
    Unpacking,
    /// The version is now the active one.
    Activated {
        /// The tool.
        component: Component,
        /// The version.
        version: Version,
    },
}

/// What an installation did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The tool.
    pub component: Component,
    /// The version.
    pub version: Version,
    /// The version was downloaded now (otherwise it was already there).
    pub downloaded: bool,
    /// The version is now active.
    pub activated: bool,
}

fn not_found(request: &Request, target: &Target) -> Error {
    let Request {
        component,
        selector,
        ..
    } = request;
    match selector {
        Selector::Latest => Error::NotFound(format!(
            "there is no release of {component} for {} yet",
            target.name()
        )),
        Selector::Exact(version) => Error::NotFound(format!(
            "{component} {version} has no release for {}; see `dryadup list --remote {component}`",
            target.name()
        )),
    }
}

/// Installs what `request` asks for. A version that is already installed is
/// not downloaded again.
pub fn install(
    home: &Home,
    source: &dyn Source,
    target: &Target,
    request: &Request,
    on_event: &mut dyn FnMut(Event),
) -> Result<Outcome, Error> {
    let component = request.component;
    let releases = source.releases(component)?;
    let release = pick(
        &releases,
        component,
        target,
        &request.selector,
        request.allow_prerelease,
    )
    .ok_or_else(|| not_found(request, target))?;
    let version = release.version.clone();
    let cached = home.is_installed(component, &version);
    on_event(Event::Resolved {
        component,
        version: version.clone(),
        cached,
    });

    if !cached {
        let archive = release
            .archive(component, target)
            .expect("pick only returns releases with an archive");
        let sums = release
            .asset(CHECKSUMS_ASSET)
            .ok_or_else(|| Error::NoChecksum(archive.name.clone()))?;
        let sums = source.download(&sums.url, MAX_CHECKSUMS_BYTES, &mut |_| {})?;
        let name = archive.name.clone();
        let bytes = source.download(&archive.url, MAX_ARCHIVE_BYTES, &mut |received| {
            on_event(Event::Downloading {
                name: name.clone(),
                bytes: received,
            });
        })?;
        on_event(Event::Verifying);
        checksum::verify(&bytes, &archive.name, &String::from_utf8_lossy(&sums))?;
        on_event(Event::Unpacking);
        place(home, component, &version, &archive.name, &bytes)?;
    }

    if request.activate {
        home.activate(component, &version)?;
        on_event(Event::Activated {
            component,
            version: version.clone(),
        });
    }
    Ok(Outcome {
        component,
        version,
        downloaded: !cached,
        activated: request.activate,
    })
}

/// Unpacks into scratch space on the same filesystem and renames into place,
/// so a version directory is either complete or absent.
fn place(
    home: &Home,
    component: Component,
    version: &Version,
    name: &str,
    bytes: &[u8],
) -> Result<(), Error> {
    let scratch_root = home.tmp();
    fs::create_dir_all(&scratch_root).map_err(io(&scratch_root))?;
    let scratch = tempfile::Builder::new()
        .prefix("unpack-")
        .tempdir_in(&scratch_root)
        .map_err(io(&scratch_root))?;
    let content = scratch.path().join("content");
    unpack(name, bytes, &content)?;
    let executable = content.join("bin").join(component.executable());
    if !executable.is_file() {
        return Err(Error::NotARelease {
            component,
            version: version.clone(),
            executable: component.executable(),
        });
    }
    let dest = home.version_dir(component, version);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(io(parent))?;
    }
    // A directory here is the remains of an interrupted install: is_installed
    // said the version is absent.
    if dest.exists() {
        fs::remove_dir_all(&dest).map_err(io(&dest))?;
    }
    fs::rename(&content, &dest).map_err(io(&dest))
}

/// What an update found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Updated {
    /// Already on the newest version.
    UpToDate(Version),
    /// Moved to a newer version.
    Moved {
        /// The version in use before, if any.
        from: Option<Version>,
        /// What was installed.
        outcome: Outcome,
    },
}

/// Moves `component` to its newest version. With nothing installed it installs.
pub fn update(
    home: &Home,
    source: &dyn Source,
    target: &Target,
    component: Component,
    allow_prerelease: bool,
    on_event: &mut dyn FnMut(Event),
) -> Result<Updated, Error> {
    let from = home.active(component);
    let releases = source.releases(component)?;
    let latest = pick(
        &releases,
        component,
        target,
        &Selector::Latest,
        allow_prerelease,
    )
    .ok_or_else(|| {
        not_found(
            &Request {
                allow_prerelease,
                ..Request::latest(component)
            },
            target,
        )
    })?
    .version
    .clone();
    if from.as_ref().is_some_and(|current| *current >= latest) {
        return Ok(Updated::UpToDate(from.expect("checked above")));
    }
    let request = Request {
        selector: Selector::Exact(latest),
        allow_prerelease,
        ..Request::latest(component)
    };
    let outcome = install(home, source, target, &request, on_event)?;
    Ok(Updated::Moved { from, outcome })
}

/// The versions of `component` that can be installed on `target`, newest first.
pub fn available(
    source: &dyn Source,
    target: &Target,
    component: Component,
    allow_prerelease: bool,
) -> Result<Vec<Version>, Error> {
    Ok(source
        .releases(component)?
        .into_iter()
        .filter(|release| release.archive(component, target).is_some())
        .filter(|release| allow_prerelease || !release.is_prerelease())
        .map(|release| release.version)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{release_archive, FakeSource};

    fn target() -> Target {
        Target::from_parts("linux", "x86_64").unwrap()
    }

    fn setup() -> (tempfile::TempDir, Home) {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::new(dir.path());
        (dir, home)
    }

    fn run(
        home: &Home,
        source: &FakeSource,
        request: &Request,
    ) -> Result<(Outcome, Vec<Event>), Error> {
        let mut events = Vec::new();
        install(home, source, &target(), request, &mut |event| {
            events.push(event)
        })
        .map(|o| (o, events))
    }

    fn exact(component: Component, version: &str) -> Request {
        Request {
            selector: Selector::Exact(version.parse().unwrap()),
            ..Request::latest(component)
        }
    }

    #[test]
    fn the_newest_stable_version_is_downloaded_checked_unpacked_and_activated() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source
            .publish(Component::Dryad, "1.0.0", &target())
            .publish(Component::Dryad, "1.1.0", &target())
            .publish(Component::Dryad, "2.0.0-rc.1", &target());
        let (outcome, events) = run(&home, &source, &Request::latest(Component::Dryad)).unwrap();
        assert_eq!(outcome.version.to_string(), "1.1.0");
        assert!(outcome.downloaded && outcome.activated);
        assert_eq!(
            home.active(Component::Dryad),
            Some("1.1.0".parse().unwrap())
        );
        let live = home.bin().join("dryad");
        assert_eq!(fs::read_to_string(live).unwrap(), "dryad 1.1.0");
        assert!(matches!(events[0], Event::Resolved { cached: false, .. }));
        assert!(events.contains(&Event::Verifying) && events.contains(&Event::Unpacking));
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::Downloading { bytes, .. } if *bytes > 0)));
        assert!(matches!(events.last(), Some(Event::Activated { .. })));
        assert!(home
            .version_dir(Component::Dryad, &"1.1.0".parse().unwrap())
            .join("LICENSE")
            .is_file());
    }

    #[test]
    fn an_installed_version_is_not_downloaded_again_but_can_be_switched_to() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source.publish(Component::Oak, "0.1.0", &target()).publish(
            Component::Oak,
            "0.2.0",
            &target(),
        );
        run(&home, &source, &exact(Component::Oak, "0.1.0")).unwrap();
        run(&home, &source, &exact(Component::Oak, "0.2.0")).unwrap();
        let before = source.requested.borrow().len();
        let (outcome, events) = run(&home, &source, &exact(Component::Oak, "0.1.0")).unwrap();
        assert!(!outcome.downloaded);
        assert_eq!(
            source.requested.borrow().len(),
            before,
            "nothing was fetched"
        );
        assert!(matches!(events[0], Event::Resolved { cached: true, .. }));
        assert_eq!(home.active(Component::Oak), Some("0.1.0".parse().unwrap()));
    }

    #[test]
    fn installing_without_activating_leaves_the_active_version_alone() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source.publish(Component::Oak, "0.1.0", &target()).publish(
            Component::Oak,
            "0.2.0",
            &target(),
        );
        run(&home, &source, &exact(Component::Oak, "0.1.0")).unwrap();
        let request = Request {
            activate: false,
            ..exact(Component::Oak, "0.2.0")
        };
        let (outcome, events) = run(&home, &source, &request).unwrap();
        assert!(outcome.downloaded && !outcome.activated);
        assert!(!events.iter().any(|e| matches!(e, Event::Activated { .. })));
        assert_eq!(home.active(Component::Oak), Some("0.1.0".parse().unwrap()));
        assert!(home.is_installed(Component::Oak, &"0.2.0".parse().unwrap()));
    }

    #[test]
    fn prereleases_are_only_chosen_when_asked_for() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source
            .publish(Component::Dryad, "1.0.0", &target())
            .publish(Component::Dryad, "2.0.0-rc.1", &target());
        let request = Request {
            allow_prerelease: true,
            ..Request::latest(Component::Dryad)
        };
        assert_eq!(
            run(&home, &source, &request).unwrap().0.version.to_string(),
            "2.0.0-rc.1"
        );
        assert_eq!(
            run(&home, &source, &exact(Component::Dryad, "1.0.0"))
                .unwrap()
                .0
                .version
                .to_string(),
            "1.0.0"
        );
    }

    #[test]
    fn a_version_that_does_not_exist_for_this_platform_says_so() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        let mac = Target::from_parts("macos", "aarch64").unwrap();
        source.publish(Component::Dryad, "1.0.0", &mac);
        for request in [
            Request::latest(Component::Dryad),
            exact(Component::Dryad, "1.0.0"),
            exact(Component::Dryad, "9.9.9"),
        ] {
            let error = run(&home, &source, &request).unwrap_err();
            assert!(matches!(error, Error::NotFound(_)), "{error}");
            assert!(error.to_string().contains("x86_64-linux"), "{error}");
        }
        assert!(run(&home, &source, &exact(Component::Dryad, "1.0.0"))
            .unwrap_err()
            .to_string()
            .contains("dryadup list --remote dryad"));
        assert!(home.installed(Component::Dryad).unwrap().is_empty());
    }

    #[test]
    fn a_wrong_checksum_installs_nothing() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        let archive = release_archive(Component::Dryad, "1.0.0", &target());
        source.publish_files(Component::Dryad, "1.0.0", &target(), archive, false);
        let error = run(&home, &source, &Request::latest(Component::Dryad)).unwrap_err();
        assert!(matches!(error, Error::ChecksumMismatch { .. }), "{error}");
        assert!(home.installed(Component::Dryad).unwrap().is_empty());
        assert_eq!(home.active(Component::Dryad), None);
        assert!(!home.bin().join("dryad").exists());
    }

    #[test]
    fn a_release_without_checksums_is_refused() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source
            .publish(Component::Oak, "0.1.0", &target())
            .without_checksums(Component::Oak, "0.1.0");
        let error = run(&home, &source, &Request::latest(Component::Oak)).unwrap_err();
        assert!(matches!(error, Error::NoChecksum(_)), "{error}");
        assert!(home.installed(Component::Oak).unwrap().is_empty());
    }

    #[test]
    fn an_archive_without_the_executable_is_not_a_release() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        let archive =
            crate::testing::tarball(&[("t/", b'5', "", 0o755), ("t/README", b'0', "hi", 0o644)]);
        source.publish_files(Component::Oak, "0.1.0", &target(), archive, true);
        let error = run(&home, &source, &Request::latest(Component::Oak)).unwrap_err();
        assert!(matches!(error, Error::NotARelease { .. }), "{error}");
        assert!(home.installed(Component::Oak).unwrap().is_empty());
        assert_eq!(
            fs::read_dir(home.tmp()).unwrap().count(),
            0,
            "the scratch space is cleaned"
        );
    }

    #[test]
    fn an_unsafe_archive_installs_nothing() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        let archive = crate::testing::tarball(&[
            ("t/bin/oak", b'0', "x", 0o755),
            ("t/../../evil", b'0', "x", 0o644),
        ]);
        source.publish_files(Component::Oak, "0.1.0", &target(), archive, true);
        let error = run(&home, &source, &Request::latest(Component::Oak)).unwrap_err();
        assert!(matches!(error, Error::UnsafeArchive(_)), "{error}");
        assert!(home.installed(Component::Oak).unwrap().is_empty());
    }

    #[test]
    fn the_remains_of_an_interrupted_install_are_replaced() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source.publish(Component::Oak, "0.1.0", &target());
        let dir = home.version_dir(Component::Oak, &"0.1.0".parse().unwrap());
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::write(dir.join("half-written"), "x").unwrap();
        run(&home, &source, &Request::latest(Component::Oak)).unwrap();
        assert!(home.is_installed(Component::Oak, &"0.1.0".parse().unwrap()));
        assert!(!dir.join("half-written").exists());
    }

    #[test]
    fn updating_installs_the_newest_once_and_then_reports_up_to_date() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source.publish(Component::Oak, "0.1.0", &target());
        let update_oak = |home: &Home, source: &FakeSource| {
            update(home, source, &target(), Component::Oak, false, &mut |_| {})
        };

        let Updated::Moved { from, outcome } = update_oak(&home, &source).unwrap() else {
            panic!("expected a move")
        };
        assert_eq!(
            (from, outcome.version.to_string()),
            (None, "0.1.0".to_owned())
        );
        assert_eq!(
            update_oak(&home, &source).unwrap(),
            Updated::UpToDate("0.1.0".parse().unwrap())
        );

        source.publish(Component::Oak, "0.2.0", &target());
        let Updated::Moved { from, outcome } = update_oak(&home, &source).unwrap() else {
            panic!("expected a move")
        };
        assert_eq!(from, Some("0.1.0".parse().unwrap()));
        assert_eq!(outcome.version.to_string(), "0.2.0");
        assert_eq!(home.active(Component::Oak), Some("0.2.0".parse().unwrap()));
    }

    #[test]
    fn an_active_version_newer_than_the_latest_release_is_left_alone() {
        let (_dir, home) = setup();
        let mut source = FakeSource::default();
        source.publish(Component::Oak, "0.1.0", &target()).publish(
            Component::Oak,
            "0.3.0-rc.1",
            &target(),
        );
        run(
            &home,
            &source,
            &Request {
                allow_prerelease: true,
                ..Request::latest(Component::Oak)
            },
        )
        .unwrap();
        let result = update(
            &home,
            &source,
            &target(),
            Component::Oak,
            false,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(result, Updated::UpToDate("0.3.0-rc.1".parse().unwrap()));
    }

    #[test]
    fn updating_a_tool_with_no_release_for_the_platform_is_an_error() {
        let (_dir, home) = setup();
        let error = update(
            &home,
            &FakeSource::default(),
            &target(),
            Component::Dryad,
            false,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(matches!(error, Error::NotFound(_)), "{error}");
    }

    #[test]
    fn available_versions_exclude_prereleases_and_other_platforms() {
        let mut source = FakeSource::default();
        let mac = Target::from_parts("macos", "aarch64").unwrap();
        source
            .publish(Component::Dryad, "1.0.0", &target())
            .publish(Component::Dryad, "1.1.0-rc.1", &target())
            .publish(Component::Dryad, "2.0.0", &mac);
        let list = |pre| available(&source, &target(), Component::Dryad, pre).unwrap();
        assert_eq!(
            list(false)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["1.0.0"]
        );
        assert_eq!(
            list(true)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["1.1.0-rc.1", "1.0.0"]
        );
        assert!(available(&source, &target(), Component::Oak, true)
            .unwrap()
            .is_empty());
    }
}
