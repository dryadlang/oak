//! Runs the language-independent conformance suite in `spec/conformance/`.
//!
//! `valid/*.toml` must parse. Each `invalid/*.toml` starts with `# error: <code>`
//! and must be rejected with exactly that code. Other Oak clients can run the
//! same files against their own implementation.

use std::fs;
use std::path::{Path, PathBuf};

use oak_spec::Manifest;

fn suite(kind: &str) -> Vec<(PathBuf, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/conformance/manifest")
        .join(kind);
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

#[test]
fn valid_manifests_parse() {
    let files = suite("valid");
    assert!(!files.is_empty());
    for (path, text) in files {
        if let Err(error) = Manifest::parse(&text) {
            panic!("{} should be valid: {error}", path.display());
        }
    }
}

#[test]
fn invalid_manifests_fail_with_their_declared_code() {
    let files = suite("invalid");
    assert!(files.len() > 10);
    for (path, text) in files {
        let expected = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("# error: "))
            .unwrap_or_else(|| panic!("{} has no `# error:` header", path.display()))
            .trim();
        match Manifest::parse(&text) {
            Ok(_) => panic!("{} should be rejected", path.display()),
            Err(error) => assert_eq!(error.code(), expected, "{}: {error}", path.display()),
        }
    }
}
