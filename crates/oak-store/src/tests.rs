use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use oak_source::{PathSource, Source, SourceError};
use oak_spec::{FileDigest, LockedSource, TreeEntry, TreeHash};
use tempfile::TempDir;

use super::*;

/// A source that writes fixed files and counts how often it is asked.
struct Fake {
    files: Vec<(&'static str, &'static str)>,
    calls: Cell<u32>,
}

impl Fake {
    fn new(files: &[(&'static str, &'static str)]) -> Self {
        Self {
            files: files.to_vec(),
            calls: Cell::new(0),
        }
    }
}

impl Source for Fake {
    fn fetch(&self, _: &LockedSource, dest: &Path) -> Result<(), SourceError> {
        self.calls.set(self.calls.get() + 1);
        for (path, content) in &self.files {
            let full = dest.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, content).unwrap();
        }
        Ok(())
    }
}

struct Failing;

impl Source for Failing {
    fn fetch(&self, _: &LockedSource, _: &Path) -> Result<(), SourceError> {
        Err(SourceError::NotFound("everything".into()))
    }
}

fn pin() -> LockedSource {
    LockedSource::Git {
        url: "https://h/x".into(),
        commit: "a".repeat(40),
    }
}

fn store() -> (TempDir, Store) {
    let dir = TempDir::new().unwrap();
    let store = Store::open(dir.path().join("home")).unwrap();
    (dir, store)
}

fn hash_of(files: &[(&str, &str)]) -> TreeHash {
    let entries: Vec<TreeEntry> = files
        .iter()
        .map(|(path, content)| TreeEntry {
            path: (*path).to_owned(),
            executable: false,
            digest: FileDigest::of(content.as_bytes()),
        })
        .collect();
    TreeHash::compute(&entries).unwrap()
}

const FILES: &[(&str, &str)] = &[
    ("lib.dyd", "export let x = 1;"),
    ("src/util.dyd", "// util"),
];

fn scratch_is_empty(store: &Store) -> bool {
    fs::read_dir(store.tmp_dir()).unwrap().next().is_none()
}

#[test]
fn fetching_stores_the_tree_under_its_hash() {
    let (_dir, store) = store();
    let hash = store.fetch(&Fake::new(FILES), &pin(), None).unwrap();
    assert_eq!(hash, hash_of(FILES));
    let entry = store.entry_path(&hash);
    assert!(entry.ends_with(format!("store/sha256/{}", hash.hex())));
    assert_eq!(
        fs::read_to_string(entry.join("src/util.dyd")).unwrap(),
        "// util"
    );
    assert!(store.contains(&hash));
    assert_eq!(store.verify(&hash).unwrap(), entry);
    assert!(scratch_is_empty(&store));
}

#[test]
fn entries_are_read_only() {
    let (_dir, store) = store();
    let hash = store.fetch(&Fake::new(FILES), &pin(), None).unwrap();
    let entry = store.entry_path(&hash);
    for path in [
        entry.clone(),
        entry.join("lib.dyd"),
        entry.join("src"),
        entry.join("src/util.dyd"),
    ] {
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o222, 0, "{} is writable", path.display());
    }
    assert_ne!(
        fs::metadata(entry.join("lib.dyd"))
            .unwrap()
            .permissions()
            .mode()
            & 0o400,
        0
    );
}

#[test]
fn a_known_hash_is_a_cache_hit_that_fetches_nothing() {
    let (_dir, store) = store();
    let source = Fake::new(FILES);
    let hash = store.fetch(&source, &pin(), None).unwrap();
    assert_eq!(source.calls.get(), 1);
    assert_eq!(store.fetch(&source, &pin(), Some(&hash)).unwrap(), hash);
    assert_eq!(source.calls.get(), 1);
}

#[test]
fn an_expected_hash_that_is_not_stored_is_fetched_and_checked() {
    let (_dir, store) = store();
    let source = Fake::new(FILES);
    let expected = hash_of(FILES);
    assert_eq!(
        store.fetch(&source, &pin(), Some(&expected)).unwrap(),
        expected
    );
    assert_eq!(source.calls.get(), 1);
    assert!(store.contains(&expected));
}

#[test]
fn a_mismatch_stores_nothing_and_leaves_no_scratch() {
    let (_dir, store) = store();
    let expected = hash_of(&[("other", "content")]);
    let error = store
        .fetch(&Fake::new(FILES), &pin(), Some(&expected))
        .unwrap_err();
    match error {
        StoreError::ChecksumMismatch {
            expected: e,
            actual,
            ..
        } => {
            assert_eq!(e, expected);
            assert_eq!(actual, hash_of(FILES));
        }
        other => panic!("{other}"),
    }
    assert!(store.list().unwrap().is_empty());
    assert!(scratch_is_empty(&store));
}

#[test]
fn source_failures_surface_and_leave_no_scratch() {
    let (_dir, store) = store();
    assert!(matches!(
        store.fetch(&Failing, &pin(), None),
        Err(StoreError::Source(_))
    ));
    assert!(scratch_is_empty(&store));
}

#[test]
fn tree_rule_violations_surface() {
    let (dir, store) = store();
    let package = dir.path().join("pkg");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("a"), "1").unwrap();
    std::os::unix::fs::symlink("a", package.join("link")).unwrap();
    let source = PathSource::new(&package);
    assert!(matches!(
        store.fetch(&source, &source.pin(), None),
        Err(StoreError::Source(_))
    ));
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn identical_content_from_different_pins_is_one_entry() {
    let (_dir, store) = store();
    let other = LockedSource::Git {
        url: "https://h/y".into(),
        commit: "b".repeat(40),
    };
    let first = store.fetch(&Fake::new(FILES), &pin(), None).unwrap();
    let second = store.fetch(&Fake::new(FILES), &other, None).unwrap();
    assert_eq!(first, second);
    assert_eq!(store.list().unwrap(), vec![first]);
    assert!(scratch_is_empty(&store));
}

#[test]
fn concurrent_fetches_of_the_same_package_all_succeed() {
    let (_dir, store) = store();
    let hashes: Vec<TreeHash> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| store.fetch(&Fake::new(FILES), &pin(), None).unwrap()))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(hashes.iter().all(|h| *h == hashes[0]));
    assert_eq!(store.list().unwrap().len(), 1);
    assert_eq!(
        store.verify(&hashes[0]).unwrap(),
        store.entry_path(&hashes[0])
    );
    assert!(scratch_is_empty(&store));
}

#[test]
fn verify_detects_missing_and_tampered_entries() {
    let (_dir, store) = store();
    let hash = store.fetch(&Fake::new(FILES), &pin(), None).unwrap();
    let absent = hash_of(&[("nothing", "here")]);
    assert!(matches!(store.verify(&absent), Err(StoreError::Missing(h)) if h == absent));

    let file = store.entry_path(&hash).join("lib.dyd");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&file, "tampered").unwrap();
    match store.verify(&hash).unwrap_err() {
        StoreError::Corrupt { expected, actual } => {
            assert_eq!(expected, hash);
            assert_ne!(actual, hash);
        }
        other => panic!("{other}"),
    }
}

#[test]
fn list_is_sorted_and_ignores_strays() {
    let (_dir, store) = store();
    let a = store
        .fetch(&Fake::new(&[("a", "1")]), &pin(), None)
        .unwrap();
    let b = store
        .fetch(&Fake::new(&[("b", "2")]), &pin(), None)
        .unwrap();
    fs::create_dir(store.entries_dir().join("not-a-hash")).unwrap();
    let mut expected = vec![a, b];
    expected.sort();
    assert_eq!(store.list().unwrap(), expected);
}

#[test]
fn remove_deletes_read_only_entries() {
    let (_dir, store) = store();
    let hash = store.fetch(&Fake::new(FILES), &pin(), None).unwrap();
    assert!(store.remove(&hash).unwrap());
    assert!(!store.contains(&hash));
    assert!(!store.remove(&hash).unwrap());
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn opening_creates_the_layout_and_is_repeatable() {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("a/b/home");
    let store = Store::open(&root).unwrap();
    assert!(root.join("store/sha256").is_dir() && root.join("tmp").is_dir());
    assert_eq!(store.root(), root);
    Store::open(&root).unwrap();
}

#[test]
fn opening_under_a_file_is_an_io_error() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("file"), "x").unwrap();
    let error = Store::open(dir.path().join("file/home")).unwrap_err();
    assert!(matches!(error, StoreError::Io { .. }));
}

#[test]
fn the_home_comes_from_oak_home_then_home() {
    let os = |s: &str| Some(OsString::from(s));
    assert_eq!(
        home_from(os("/oak"), os("/home/u")).unwrap(),
        Path::new("/oak")
    );
    assert_eq!(
        home_from(None, os("/home/u")).unwrap(),
        Path::new("/home/u/.oak")
    );
    assert_eq!(
        home_from(os(""), os("/home/u")).unwrap(),
        Path::new("/home/u/.oak")
    );
    assert!(matches!(home_from(None, None), Err(StoreError::NoHome)));
    assert!(matches!(home_from(os(""), os("")), Err(StoreError::NoHome)));
}

#[test]
fn a_moved_tree_that_already_exists_is_not_an_error() {
    let (dir, store) = store();
    let hash = store.fetch(&Fake::new(FILES), &pin(), None).unwrap();
    let again = dir.path().join("again");
    fs::create_dir_all(again.join("src")).unwrap();
    fs::write(again.join("lib.dyd"), FILES[0].1).unwrap();
    fs::write(again.join("src/util.dyd"), FILES[1].1).unwrap();
    store.insert(&again, &hash).unwrap();
}

#[test]
fn a_rename_that_fails_for_another_reason_is_reported() {
    let (dir, store) = store();
    let missing = dir.path().join("does-not-exist");
    let hash = hash_of(&[("x", "y")]);
    assert!(matches!(
        store.insert(&missing, &hash),
        Err(StoreError::Io { .. })
    ));
}
