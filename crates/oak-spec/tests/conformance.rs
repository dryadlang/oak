//! Runs the language-independent conformance suite in `spec/conformance/`.
//!
//! For `manifest/` and `lockfile/`: every file in `valid/` must parse, and every
//! file in `invalid/` starts with `# error: <code>` and must be rejected with
//! exactly that code. `tree-hash/vectors.toml` lists trees with their expected
//! hash. Other Oak clients can run the same files against their own code.

use std::fs;
use std::path::{Path, PathBuf};

use oak_spec::{FileDigest, Lockfile, Manifest, RegistryEntry, RegistryRoot, TreeEntry, TreeHash};

fn suite_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/conformance")
}

fn files_in(format: &str, kind: &str) -> Vec<(PathBuf, String)> {
    let dir = suite_dir().join(format).join(kind);
    let mut files: Vec<(PathBuf, String)> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .map(|path| {
            let text = fs::read_to_string(&path).unwrap();
            (path, text)
        })
        .collect();
    files.sort();
    files
}

/// Parses `text`, returning the error code if it is rejected.
type Parse = fn(&str) -> Result<(), &'static str>;

/// A format, how to parse it, and how many invalid examples the suite must have.
const FORMATS: &[(&str, Parse, usize)] = &[
    (
        "manifest",
        |text| Manifest::parse(text).map(drop).map_err(|e| e.code()),
        10,
    ),
    (
        "lockfile",
        |text| Lockfile::parse(text).map(drop).map_err(|e| e.code()),
        10,
    ),
    (
        "registry",
        |text| RegistryEntry::parse(text).map(drop).map_err(|e| e.code()),
        10,
    ),
    (
        "registry-root",
        |text| RegistryRoot::parse(text).map(drop).map_err(|e| e.code()),
        4,
    ),
];

#[test]
fn valid_files_parse() {
    for (format, parse, _) in FORMATS {
        let files = files_in(format, "valid");
        assert!(!files.is_empty(), "{format}");
        for (path, text) in files {
            assert_eq!(parse(&text), Ok(()), "{} should be valid", path.display());
        }
    }
}

#[test]
fn invalid_files_fail_with_their_declared_code() {
    for (format, parse, minimum) in FORMATS {
        let files = files_in(format, "invalid");
        assert!(files.len() >= *minimum, "{format}");
        for (path, text) in files {
            let expected = text
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("# error: "))
                .unwrap_or_else(|| panic!("{} has no `# error:` header", path.display()))
                .trim();
            assert_eq!(parse(&text), Err(expected), "{}", path.display());
        }
    }
}

#[test]
fn tree_hash_vectors() {
    let text = fs::read_to_string(suite_dir().join("tree-hash/vectors.toml")).unwrap();
    let document: toml::Table = text.parse().unwrap();
    let vectors = document["vector"].as_array().unwrap();
    assert!(vectors.len() >= 7);
    for vector in vectors {
        let name = vector["name"].as_str().unwrap();
        let entries: Vec<TreeEntry> = vector
            .get("file")
            .and_then(|files| files.as_array())
            .into_iter()
            .flatten()
            .map(|file| TreeEntry {
                path: file["path"].as_str().unwrap().to_owned(),
                executable: file["executable"].as_bool().unwrap(),
                digest: FileDigest::of(file["content"].as_str().unwrap().as_bytes()),
            })
            .collect();
        let expected = vector["expected"].as_str().unwrap();
        assert_eq!(
            TreeHash::compute(&entries).unwrap().to_string(),
            expected,
            "{name}"
        );
    }
}
