//! The canonical tree hash: one SHA-256 that identifies the files of a package.
//!
//! Only regular files count; directories are implied by paths. For each file
//! the inputs are its relative path, whether it is executable, and the SHA-256
//! of its content. The final hash is the SHA-256 of
//!
//! ```text
//! "oak-tree-v1\0"
//! then for every file, ordered by the bytes of its path:
//!   u64 big-endian length of path | path | 1 byte (1 if executable, else 0) | 32-byte content digest
//! ```
//!
//! and is written `sha256:<64 lowercase hex digits>`. Taking the content digest
//! first lets implementations hash files as streams.

use std::fmt;
use std::io::{self, Read};
use std::str::FromStr;

use sha2::{Digest, Sha256};

const DOMAIN: &[u8] = b"oak-tree-v1\0";
const PREFIX: &str = "sha256:";

/// Why a tree hash could not be computed or parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HashError {
    /// A path is empty, absolute, has an empty, `.` or `..` segment, or contains
    /// `\` or NUL.
    #[error("path is not a clean relative path: {0:?}")]
    BadPath(String),
    /// Two entries have the same path.
    #[error("duplicate path in tree: {0:?}")]
    Duplicate(String),
    /// Not `sha256:` followed by 64 lowercase hex digits.
    #[error("invalid checksum {0:?}: expected sha256: and 64 lowercase hex digits")]
    BadChecksum(String),
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    let is_digit = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if text.len() != 64 || !text.bytes().all(is_digit) {
        return None;
    }
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

/// SHA-256 of one file's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileDigest([u8; 32]);

impl FileDigest {
    /// Digest of bytes in memory.
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// Digest of a stream, read to its end.
    pub fn of_reader(mut reader: impl Read) -> io::Result<Self> {
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            match reader.read(&mut buffer)? {
                0 => return Ok(Self(hasher.finalize().into())),
                n => hasher.update(&buffer[..n]),
            }
        }
    }
}

/// One regular file of a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// Path relative to the package root, with `/` separators.
    pub path: String,
    /// Whether the owner-execute bit is set.
    pub executable: bool,
    /// Digest of the content.
    pub digest: FileDigest,
}

/// The canonical hash of a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TreeHash([u8; 32]);

fn clean_path(path: &str) -> bool {
    let bad_char = |c: char| c == '\\' || c == '\0';
    !path.is_empty()
        && !path.contains(bad_char)
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

impl TreeHash {
    /// The 64 lowercase hex digits, without the `sha256:` prefix. Used as a
    /// directory name by the store.
    pub fn hex(&self) -> String {
        hex(&self.0)
    }

    /// Hashes `entries`, in any order.
    pub fn compute(entries: &[TreeEntry]) -> Result<Self, HashError> {
        if let Some(entry) = entries.iter().find(|e| !clean_path(&e.path)) {
            return Err(HashError::BadPath(entry.path.clone()));
        }
        let mut sorted: Vec<&TreeEntry> = entries.iter().collect();
        sorted.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
        if let Some(pair) = sorted.windows(2).find(|w| w[0].path == w[1].path) {
            return Err(HashError::Duplicate(pair[0].path.clone()));
        }
        let mut hasher = Sha256::new();
        hasher.update(DOMAIN);
        for entry in sorted {
            hasher.update((entry.path.len() as u64).to_be_bytes());
            hasher.update(entry.path.as_bytes());
            hasher.update([u8::from(entry.executable)]);
            hasher.update(entry.digest.0);
        }
        Ok(Self(hasher.finalize().into()))
    }
}

impl fmt::Display for TreeHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{}", hex(&self.0))
    }
}

impl FromStr for TreeHash {
    type Err = HashError;

    fn from_str(text: &str) -> Result<Self, HashError> {
        text.strip_prefix(PREFIX)
            .and_then(unhex)
            .map(Self)
            .ok_or_else(|| HashError::BadChecksum(text.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, executable: bool, content: &str) -> TreeEntry {
        TreeEntry {
            path: path.into(),
            executable,
            digest: FileDigest::of(content.as_bytes()),
        }
    }

    #[test]
    fn the_order_of_entries_does_not_matter() {
        let a = [entry("a.dyd", false, "1"), entry("src/b.dyd", false, "2")];
        let b = [entry("src/b.dyd", false, "2"), entry("a.dyd", false, "1")];
        assert_eq!(TreeHash::compute(&a), TreeHash::compute(&b));
    }

    #[test]
    fn every_input_changes_the_hash() {
        let base = TreeHash::compute(&[entry("a", false, "x")]).unwrap();
        let variants = [
            vec![entry("b", false, "x")],
            vec![entry("a", true, "x")],
            vec![entry("a", false, "y")],
            vec![entry("a", false, "x"), entry("c", false, "")],
            vec![],
        ];
        for variant in variants {
            assert_ne!(TreeHash::compute(&variant).unwrap(), base, "{variant:?}");
        }
    }

    #[test]
    fn boundaries_between_fields_are_unambiguous() {
        let one = TreeHash::compute(&[entry("ab", false, "c")]).unwrap();
        let two = TreeHash::compute(&[entry("a", false, "bc")]).unwrap();
        assert_ne!(one, two);
    }

    #[test]
    fn bad_paths_and_duplicates_are_rejected() {
        for path in [
            "", "/abs", "a//b", "a/./b", "../x", "a/..", "a\\b", "a\0b", "a/",
        ] {
            assert_eq!(
                TreeHash::compute(&[entry(path, false, "")]),
                Err(HashError::BadPath(path.into())),
                "{path:?}"
            );
        }
        let twice = [entry("a", false, "1"), entry("a", true, "2")];
        assert_eq!(
            TreeHash::compute(&twice),
            Err(HashError::Duplicate("a".into()))
        );
    }

    #[test]
    fn checksums_round_trip() {
        let hash = TreeHash::compute(&[entry("a", false, "x")]).unwrap();
        let text = hash.to_string();
        assert!(text.starts_with("sha256:") && text.len() == 71);
        assert_eq!(text.parse::<TreeHash>(), Ok(hash));
    }

    #[test]
    fn hex_is_the_checksum_without_its_prefix() {
        let hash = TreeHash::compute(&[entry("a", false, "x")]).unwrap();
        assert_eq!(format!("sha256:{}", hash.hex()), hash.to_string());
        assert_eq!(hash.hex().len(), 64);
    }

    #[test]
    fn malformed_checksums_are_rejected() {
        let good = "0".repeat(64);
        let bad = [
            String::new(),
            format!("sha1:{good}"),
            format!("sha256:{}", &good[1..]),
            format!("sha256:{good}0"),
            format!("sha256:{}", "A".repeat(64)),
            format!("sha256:{}", "g".repeat(64)),
        ];
        for text in bad {
            assert_eq!(
                text.parse::<TreeHash>(),
                Err(HashError::BadChecksum(text.clone())),
                "{text}"
            );
        }
    }

    #[test]
    fn streams_hash_like_memory() {
        let bytes = vec![7u8; 200_000];
        assert_eq!(
            FileDigest::of_reader(&bytes[..]).unwrap(),
            FileDigest::of(&bytes)
        );
    }
}
