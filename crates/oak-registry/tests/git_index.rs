//! `GitIndex` against real git repositories.
//!
//! The registry is a local repository standing in for
//! `https://example.test/registry`: git's `insteadOf` redirects the URL and the
//! `file` transport is allowed for these tests only.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use oak_registry::{open, GitIndex, Registry, RegistryError};
use oak_source::GitOptions;
use oak_spec::PackageName;
use tempfile::TempDir;

const URL: &str = "https://example.test/registry";

struct Remote {
    dir: TempDir,
}

impl Remote {
    fn git(&self, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(self.dir.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.test")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.test")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// A registry with a valid root and no packages.
    fn new() -> Self {
        let remote = Self {
            dir: TempDir::new().unwrap(),
        };
        remote.git(&["init", "--quiet", "--initial-branch=main"]);
        remote.file("registry.toml", "version = 1\n");
        remote
    }

    fn file(&self, path: &str, content: &str) {
        let full = self.dir.path().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&full);
        fs::write(full, content).unwrap();
        self.commit(path);
    }

    fn link(&self, path: &str, target: &str) {
        let full = self.dir.path().join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        symlink(target, full).unwrap();
        self.commit(path);
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
    }

    fn entry(&self, name: &str, repository: &str) {
        let path = oak_spec::registry_entry_path(&name.parse().unwrap());
        self.file(&path, &format!("repository = \"{repository}\"\n"));
    }

    fn index(&self, home: &Path) -> GitIndex {
        let options = GitOptions {
            allowed_protocols: "file".to_owned(),
            config: vec![(
                format!("url.file://{}.insteadOf", self.dir.path().display()),
                URL.to_owned(),
            )],
            ..GitOptions::default()
        };
        GitIndex::new(URL, home, options)
    }
}

fn name(text: &str) -> PackageName {
    text.parse().unwrap()
}

fn lookup(index: &GitIndex, package: &str) -> Result<oak_registry::Lookup, RegistryError> {
    index.lookup(&name(package))
}

#[test]
fn scoped_and_unscoped_packages_are_found() {
    let remote = Remote::new();
    remote.entry("@acme/math", "https://github.com/acme/math");
    remote.entry("geom", "https://example.com/geom.git");
    let home = TempDir::new().unwrap();
    let index = remote.index(home.path());
    let found = lookup(&index, "@acme/math").unwrap();
    assert_eq!(
        found.entry.unwrap().repository,
        "https://github.com/acme/math"
    );
    assert_eq!(found.warning, None);
    assert_eq!(
        lookup(&index, "geom").unwrap().entry.unwrap().repository,
        "https://example.com/geom.git"
    );
}

#[test]
fn a_package_that_is_not_listed_is_none_not_an_error() {
    let remote = Remote::new();
    remote.entry("@acme/math", "https://github.com/acme/math");
    let home = TempDir::new().unwrap();
    let index = remote.index(home.path());
    assert_eq!(lookup(&index, "@acme/other").unwrap().entry, None);
    assert_eq!(
        lookup(&index, "math").unwrap().entry,
        None,
        "the scope is part of the name"
    );
}

#[test]
fn a_new_instance_sees_what_was_added_since() {
    let remote = Remote::new();
    let home = TempDir::new().unwrap();
    assert_eq!(
        lookup(&remote.index(home.path()), "geom").unwrap().entry,
        None
    );
    remote.entry("geom", "https://example.com/geom");
    assert!(lookup(&remote.index(home.path()), "geom")
        .unwrap()
        .entry
        .is_some());
}

#[test]
fn one_instance_updates_only_once() {
    let remote = Remote::new();
    let home = TempDir::new().unwrap();
    let index = remote.index(home.path());
    assert_eq!(lookup(&index, "geom").unwrap().entry, None);
    remote.entry("geom", "https://example.com/geom");
    assert_eq!(
        lookup(&index, "geom").unwrap().entry,
        None,
        "no second fetch within a run"
    );
}

#[test]
fn an_unreachable_registry_falls_back_to_the_last_copy_with_a_warning() {
    let remote = Remote::new();
    remote.entry("geom", "https://example.com/geom");
    let home = TempDir::new().unwrap();
    lookup(&remote.index(home.path()), "geom").unwrap();

    let offline = {
        let options = GitOptions {
            allowed_protocols: "file".to_owned(),
            config: vec![(
                "url.file:///nonexistent/registry.insteadOf".into(),
                URL.into(),
            )],
            ..GitOptions::default()
        };
        GitIndex::new(URL, home.path(), options)
    };
    let found = lookup(&offline, "geom").unwrap();
    assert!(found.entry.is_some());
    let warning = found.warning.unwrap();
    assert!(
        warning.contains("could not update the registry")
            && warning.contains("last successful update"),
        "{warning}"
    );
}

#[test]
fn an_unreachable_registry_with_no_copy_is_an_error() {
    let home = TempDir::new().unwrap();
    let options = GitOptions {
        allowed_protocols: "file".to_owned(),
        config: vec![(
            "url.file:///nonexistent/registry.insteadOf".into(),
            URL.into(),
        )],
        ..GitOptions::default()
    };
    let error = lookup(&GitIndex::new(URL, home.path(), options), "geom").unwrap_err();
    assert!(
        matches!(&error, RegistryError::Unavailable { url, .. } if url == URL),
        "{error}"
    );
    assert!(
        error
            .to_string()
            .starts_with("cannot reach the registry https://example.test/registry:"),
        "{error}"
    );
}

#[test]
fn the_default_git_options_do_not_use_the_file_transport() {
    let remote = Remote::new();
    let home = TempDir::new().unwrap();
    let options = GitOptions {
        config: vec![(
            format!("url.file://{}.insteadOf", remote.dir.path().display()),
            URL.to_owned(),
        )],
        ..GitOptions::default()
    };
    let error = lookup(&GitIndex::new(URL, home.path(), options), "geom").unwrap_err();
    assert!(
        matches!(error, RegistryError::Unavailable { .. }),
        "{error}"
    );
}

#[test]
fn a_repository_without_a_root_file_is_not_a_registry() {
    let remote = Remote::new();
    remote.git(&["rm", "--quiet", "registry.toml"]);
    remote.commit("remove root");
    let home = TempDir::new().unwrap();
    let error = lookup(&remote.index(home.path()), "geom").unwrap_err();
    assert!(matches!(error, RegistryError::NotARegistry(_)), "{error}");
    assert!(error.to_string().contains("has no registry.toml"));
}

#[test]
fn a_registry_in_a_newer_format_is_refused() {
    let remote = Remote::new();
    remote.file("registry.toml", "version = 2\n");
    let home = TempDir::new().unwrap();
    let error = lookup(&remote.index(home.path()), "geom").unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("registry.toml in the registry: registry format version 2"),
        "{error}"
    );
}

#[test]
fn a_bad_entry_is_reported_with_its_path() {
    let remote = Remote::new();
    remote.file(
        "packages/g/geom.toml",
        "repository = \"http://example.com/geom\"\n",
    );
    let home = TempDir::new().unwrap();
    let error = lookup(&remote.index(home.path()), "geom").unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("packages/g/geom.toml in the registry: repository"),
        "{error}"
    );
    // Other packages are unaffected.
    assert_eq!(
        lookup(&remote.index(home.path()), "other").unwrap().entry,
        None
    );
}

#[test]
fn links_directories_and_oversized_files_are_not_entries() {
    let remote = Remote::new();
    remote.file("secret.txt", "repository = \"https://evil.test/x\"\n");
    remote.link("packages/g/geom.toml", "../../secret.txt");
    remote.file("packages/m/math.toml/inner", "x");
    remote.file(
        "packages/b/big.toml",
        &format!(
            "repository = \"https://example.com/b\"\n# {}\n",
            "x".repeat(20_000)
        ),
    );
    let home = TempDir::new().unwrap();
    let index = remote.index(home.path());
    for (package, expected) in [
        ("geom", "packages/g/geom.toml"),
        ("math", "packages/m/math.toml"),
        ("big", "packages/b/big.toml"),
    ] {
        let error = lookup(&index, package).unwrap_err();
        assert!(error.to_string().contains(expected), "{package}: {error}");
    }
    assert!(matches!(
        lookup(&index, "geom").unwrap_err(),
        RegistryError::NotAFile(_)
    ));
    assert!(matches!(
        lookup(&index, "math").unwrap_err(),
        RegistryError::NotAFile(_)
    ));
    assert!(matches!(
        lookup(&index, "big").unwrap_err(),
        RegistryError::TooLarge(_)
    ));
}

#[test]
fn open_chooses_the_kind_from_the_location() {
    let home = TempDir::new().unwrap();
    assert!(open(
        "git+https://example.test/registry",
        home.path(),
        GitOptions::default()
    )
    .is_ok());
    assert!(matches!(
        open(
            "sparse+https://example.test/registry",
            home.path(),
            GitOptions::default()
        )
        .err(),
        Some(RegistryError::UnsupportedKind { .. })
    ));
    assert!(matches!(
        open("nonsense", home.path(), GitOptions::default()).err(),
        Some(RegistryError::InvalidLocation(_))
    ));
}

#[test]
fn each_registry_has_its_own_local_copy() {
    let remote = Remote::new();
    remote.entry("geom", "https://example.com/geom");
    let home = TempDir::new().unwrap();
    lookup(&remote.index(home.path()), "geom").unwrap();
    let copies: Vec<_> = fs::read_dir(home.path().join("registry"))
        .unwrap()
        .collect();
    assert_eq!(copies.len(), 1);
}
