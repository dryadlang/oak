use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use oak_spec::PackageName;
use tempfile::TempDir;

use crate::state::STATE_FILE;
use crate::{CopyLinker, LinkEntry, LinkError, Linker};

fn name(text: &str) -> PackageName {
    text.parse().unwrap()
}

fn write(root: &Path, path: &str, content: &str) {
    let full = root.join(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, content).unwrap();
}

fn read(root: &Path, path: &str) -> String {
    fs::read_to_string(root.join(path)).unwrap()
}

/// A project with a modules directory, and a place to keep package sources.
struct Project {
    dir: TempDir,
}

impl Project {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
        }
    }

    fn modules(&self) -> std::path::PathBuf {
        self.dir.path().join("dryad_modules")
    }

    /// A source tree for a package, returned as a link entry.
    fn entry(&self, package: &str, fingerprint: &str, files: &[(&str, &str)]) -> LinkEntry {
        let source = self
            .dir
            .path()
            .join("sources")
            .join(format!("{package}-{fingerprint}").replace('/', "_"));
        for (path, content) in files {
            write(&source, path, content);
        }
        LinkEntry {
            name: name(package),
            fingerprint: fingerprint.to_owned(),
            source_dir: source,
            mutable: false,
        }
    }

    fn sync(&self, entries: &[LinkEntry]) -> Result<crate::LinkReport, LinkError> {
        CopyLinker.sync(&self.modules(), entries)
    }
}

fn names(list: &[PackageName]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn packages_are_copied_to_their_names() {
    let project = Project::new();
    let math = project.entry(
        "@acme/math",
        "h1",
        &[
            ("math.dyd", "export let pi = 3;"),
            ("src/util.dyd", "// util"),
        ],
    );
    let plain = project.entry("plain", "h2", &[("plain.dyd", "x")]);
    let report = project.sync(&[math, plain]).unwrap();
    assert_eq!(names(&report.linked), ["@acme/math", "plain"]);
    assert!(report.unchanged.is_empty() && report.removed.is_empty());
    let modules = project.modules();
    assert_eq!(read(&modules, "@acme/math/src/util.dyd"), "// util");
    assert_eq!(read(&modules, "plain/plain.dyd"), "x");
    let state = read(&modules, STATE_FILE);
    assert!(
        state.contains("\"@acme/math\" = \"h1\"") && state.contains("plain = \"h2\""),
        "{state}"
    );
}

#[test]
fn an_up_to_date_package_is_left_alone() {
    let project = Project::new();
    let entry = project.entry("a", "h1", &[("a.dyd", "1")]);
    project.sync(std::slice::from_ref(&entry)).unwrap();
    // A file only an untouched install would still have.
    write(&project.modules(), "a/marker", "still here");
    let report = project.sync(&[entry]).unwrap();
    assert_eq!(names(&report.unchanged), ["a"]);
    assert!(report.linked.is_empty());
    assert_eq!(read(&project.modules(), "a/marker"), "still here");
}

#[test]
fn a_changed_fingerprint_replaces_the_package_completely() {
    let project = Project::new();
    project
        .sync(&[project.entry("a", "h1", &[("old.dyd", "1"), ("keep.dyd", "1")])])
        .unwrap();
    let report = project
        .sync(&[project.entry("a", "h2", &[("keep.dyd", "2"), ("new.dyd", "2")])])
        .unwrap();
    assert_eq!(names(&report.linked), ["a"]);
    let modules = project.modules();
    assert_eq!(read(&modules, "a/keep.dyd"), "2");
    assert!(modules.join("a/new.dyd").exists());
    assert!(
        !modules.join("a/old.dyd").exists(),
        "files of the previous version must not remain"
    );
    assert!(read(&modules, STATE_FILE).contains("a = \"h2\""));
}

#[test]
fn mutable_sources_are_copied_every_time() {
    let project = Project::new();
    let mut entry = project.entry("local", "path:../local", &[("local.dyd", "v1")]);
    entry.mutable = true;
    project.sync(std::slice::from_ref(&entry)).unwrap();
    write(&entry.source_dir, "local.dyd", "v2");
    let report = project.sync(&[entry]).unwrap();
    assert_eq!(names(&report.linked), ["local"]);
    assert_eq!(read(&project.modules(), "local/local.dyd"), "v2");
}

#[test]
fn a_deleted_installed_directory_is_installed_again() {
    let project = Project::new();
    let entry = project.entry("a", "h1", &[("a.dyd", "1")]);
    project.sync(std::slice::from_ref(&entry)).unwrap();
    fs::remove_dir_all(project.modules().join("a")).unwrap();
    assert_eq!(names(&project.sync(&[entry]).unwrap().linked), ["a"]);
    assert_eq!(read(&project.modules(), "a/a.dyd"), "1");
}

#[test]
fn packages_no_longer_wanted_are_removed_with_empty_vendor_directories() {
    let project = Project::new();
    let one = project.entry("@acme/one", "h1", &[("one.dyd", "1")]);
    let two = project.entry("@acme/two", "h2", &[("two.dyd", "2")]);
    let solo = project.entry("@solo/pkg", "h3", &[("pkg.dyd", "3")]);
    project.sync(&[one.clone(), two, solo]).unwrap();
    let report = project.sync(&[one]).unwrap();
    assert_eq!(names(&report.removed), ["@acme/two", "@solo/pkg"]);
    let modules = project.modules();
    assert!(modules.join("@acme/one").is_dir());
    assert!(!modules.join("@acme/two").exists());
    assert!(
        !modules.join("@solo").exists(),
        "an empty vendor directory goes with its last package"
    );
    assert!(
        modules.join("@acme").exists(),
        "a vendor directory that still has packages stays"
    );
    assert!(!read(&modules, STATE_FILE).contains("two"));
}

#[test]
fn what_oak_did_not_install_is_never_touched() {
    let project = Project::new();
    let modules = project.modules();
    write(&modules, "foreign/lib.dyd", "mine");
    write(&modules, "stray.txt", "mine");
    write(&modules, "@acme/foreign/lib.dyd", "mine");
    let a = project.entry("a", "h1", &[("a.dyd", "1")]);
    project.sync(&[a]).unwrap();
    project.sync(&[]).unwrap();
    assert_eq!(read(&modules, "foreign/lib.dyd"), "mine");
    assert_eq!(read(&modules, "stray.txt"), "mine");
    assert_eq!(read(&modules, "@acme/foreign/lib.dyd"), "mine");
    assert!(!modules.join("a").exists());
}

#[test]
fn installing_over_a_directory_oak_did_not_create_is_refused() {
    let project = Project::new();
    write(&project.modules(), "a/precious.dyd", "mine");
    let error = project
        .sync(&[project.entry("a", "h1", &[("a.dyd", "1")])])
        .unwrap_err();
    assert!(
        matches!(&error, LinkError::Occupied(path) if path.ends_with("dryad_modules/a")),
        "{error}"
    );
    assert_eq!(read(&project.modules(), "a/precious.dyd"), "mine");
}

#[test]
fn a_failed_install_leaves_the_previous_version_in_place() {
    let project = Project::new();
    project
        .sync(&[project.entry("a", "h1", &[("a.dyd", "good")])])
        .unwrap();
    let bad = project.entry("a", "h2", &[("a.dyd", "new")]);
    std::os::unix::fs::symlink("a.dyd", bad.source_dir.join("link")).unwrap();
    let error = project.sync(&[bad]).unwrap_err();
    assert!(matches!(error, LinkError::Tree(_)), "{error}");
    assert_eq!(read(&project.modules(), "a/a.dyd"), "good");
    assert!(read(&project.modules(), STATE_FILE).contains("a = \"h1\""));
    let leftovers: Vec<_> = fs::read_dir(project.modules())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(".oak-tmp-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn scratch_directories_from_an_interrupted_run_are_cleared() {
    let project = Project::new();
    write(&project.modules(), ".oak-tmp-crashed/half.dyd", "partial");
    project.sync(&[]).unwrap();
    assert!(!project.modules().join(".oak-tmp-crashed").exists());
}

#[test]
fn copies_are_writable_and_keep_the_executable_bit() {
    let project = Project::new();
    let entry = project.entry("a", "h1", &[("a.dyd", "1"), ("bin/run", "#!/bin/sh\n")]);
    let run = entry.source_dir.join("bin/run");
    fs::set_permissions(&run, fs::Permissions::from_mode(0o555)).unwrap();
    oak_tree::make_read_only(&entry.source_dir).unwrap();
    project.sync(std::slice::from_ref(&entry)).unwrap();
    oak_tree::make_writable(&entry.source_dir).unwrap();
    let modules = project.modules();
    let mode = |path: &str| {
        fs::metadata(modules.join(path))
            .unwrap()
            .permissions()
            .mode()
    };
    assert_ne!(mode("a/a.dyd") & 0o200, 0, "files are writable");
    assert_ne!(mode("a") & 0o200, 0, "directories are writable");
    assert_ne!(mode("a/bin/run") & 0o100, 0, "executable bit kept");
    fs::write(modules.join("a/a.dyd"), "patched").unwrap();
}

#[test]
fn a_damaged_state_file_is_reported_and_nothing_is_deleted() {
    let project = Project::new();
    let modules = project.modules();
    write(&project.dir.path().join("outside"), "keep.txt", "keep");
    for (text, reason) in [
        ("not toml [", "expected"),
        (
            "[packages]\n\"../../outside\" = \"x\"\n",
            "not a package name",
        ),
        ("surprise = 1\n", "unknown field"),
    ] {
        write(&modules, STATE_FILE, text);
        let error = project.sync(&[]).unwrap_err();
        assert!(
            matches!(&error, LinkError::BadState { reason: r, .. } if r.contains(reason)),
            "{text}: {error}"
        );
        assert!(error.to_string().contains("delete the file"));
    }
    assert_eq!(
        read(&project.dir.path().join("outside"), "keep.txt"),
        "keep"
    );
}

#[test]
fn an_unreadable_modules_directory_is_an_io_error() {
    let project = Project::new();
    write(
        project.dir.path(),
        "dryad_modules",
        "a file, not a directory",
    );
    assert!(matches!(project.sync(&[]), Err(LinkError::Io { .. })));
}

#[test]
fn a_missing_source_is_an_error() {
    let project = Project::new();
    let mut entry = project.entry("a", "h1", &[("a.dyd", "1")]);
    entry.source_dir = project.dir.path().join("nowhere");
    assert!(matches!(project.sync(&[entry]), Err(LinkError::Tree(_))));
}
