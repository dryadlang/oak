//! Reads a directory as a package tree and computes its canonical hash (see
//! `oak_spec::tree_hash` for the algorithm).
//!
//! Rules, so that a tree means the same thing on every machine:
//! - only regular files are hashed; directories are implied by file paths and
//!   empty directories do not count;
//! - a symbolic link, socket, device or other special file is an error, because
//!   a link could point outside the package;
//! - a file name that is not UTF-8 is an error;
//! - a `.git` entry directly in the root is ignored (checkouts carry one).

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use oak_spec::{FileDigest, HashError, TreeEntry, TreeHash};

/// Why a directory could not be hashed.
#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    /// Reading the directory or a file failed.
    #[error("{}: {source}", path.display())]
    Io {
        /// The path being read.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// A symbolic link was found.
    #[error("{}: symbolic links are not allowed in packages", .0.display())]
    Symlink(PathBuf),
    /// Something that is neither a regular file nor a directory.
    #[error("{}: only regular files and directories are allowed in packages", .0.display())]
    SpecialFile(PathBuf),
    /// A path that is not valid UTF-8.
    #[error("{}: file names must be valid UTF-8", .0.display())]
    NonUtf8(PathBuf),
    /// The collected entries could not be hashed.
    #[error(transparent)]
    Hash(#[from] HashError),
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> TreeError + '_ {
    move |source| TreeError::Io {
        path: path.to_owned(),
        source,
    }
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o100 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &fs::Metadata) -> bool {
    false
}

/// The regular files below `root`, as tree entries.
pub fn read_entries(root: &Path) -> Result<Vec<TreeEntry>, TreeError> {
    let mut entries = Vec::new();
    let mut pending = vec![(root.to_owned(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for item in fs::read_dir(&dir).map_err(io_error(&dir))? {
            let item = item.map_err(io_error(&dir))?;
            let path = item.path();
            let file_name = item.file_name();
            let name = file_name
                .to_str()
                .ok_or_else(|| TreeError::NonUtf8(path.clone()))?;
            if prefix.is_empty() && name == ".git" {
                continue;
            }
            let relative = format!("{prefix}{name}");
            let metadata = fs::symlink_metadata(&path).map_err(io_error(&path))?;
            let kind = metadata.file_type();
            if kind.is_symlink() {
                return Err(TreeError::Symlink(path));
            } else if kind.is_dir() {
                pending.push((path, format!("{relative}/")));
            } else if kind.is_file() {
                let file = File::open(&path).map_err(io_error(&path))?;
                let digest = FileDigest::of_reader(file).map_err(io_error(&path))?;
                entries.push(TreeEntry {
                    path: relative,
                    executable: is_executable(&metadata),
                    digest,
                });
            } else {
                return Err(TreeError::SpecialFile(path));
            }
        }
    }
    Ok(entries)
}

/// The canonical hash of the directory `root`.
pub fn hash_dir(root: &Path) -> Result<TreeHash, TreeError> {
    Ok(TreeHash::compute(&read_entries(root)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use tempfile::TempDir;

    fn write(root: &Path, path: &str, content: &str) {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, content).unwrap();
    }

    fn entry(path: &str, executable: bool, content: &str) -> TreeEntry {
        TreeEntry {
            path: path.into(),
            executable,
            digest: FileDigest::of(content.as_bytes()),
        }
    }

    #[test]
    fn a_directory_hashes_like_its_entries() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "a.dyd", "one");
        write(dir.path(), "src/deep/b.dyd", "two");
        let expected = TreeHash::compute(&[
            entry("a.dyd", false, "one"),
            entry("src/deep/b.dyd", false, "two"),
        ]);
        assert_eq!(hash_dir(dir.path()).unwrap(), expected.unwrap());
    }

    #[test]
    fn the_executable_bit_counts() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "run", "x");
        let plain = hash_dir(dir.path()).unwrap();
        fs::set_permissions(dir.path().join("run"), fs::Permissions::from_mode(0o755)).unwrap();
        let executable = hash_dir(dir.path()).unwrap();
        assert_ne!(plain, executable);
        assert_eq!(
            executable,
            TreeHash::compute(&[entry("run", true, "x")]).unwrap()
        );
    }

    #[test]
    fn the_root_git_entry_is_ignored_but_nested_ones_count() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "a", "1");
        let without = hash_dir(dir.path()).unwrap();
        write(dir.path(), ".git/HEAD", "ref");
        assert_eq!(hash_dir(dir.path()).unwrap(), without);
        write(dir.path(), "sub/.git/HEAD", "ref");
        assert_ne!(hash_dir(dir.path()).unwrap(), without);
    }

    #[test]
    fn empty_directories_do_not_count() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "a", "1");
        let before = hash_dir(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("empty/deeper")).unwrap();
        assert_eq!(hash_dir(dir.path()).unwrap(), before);
    }

    #[test]
    fn symlinks_are_rejected_even_when_they_point_inside() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "a", "1");
        symlink("a", dir.path().join("link")).unwrap();
        assert!(matches!(hash_dir(dir.path()), Err(TreeError::Symlink(p)) if p.ends_with("link")));
    }

    #[test]
    fn special_files_are_rejected() {
        let dir = TempDir::new().unwrap();
        let socket = dir.path().join("sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert!(matches!(hash_dir(dir.path()), Err(TreeError::SpecialFile(p)) if p == socket));
    }

    #[test]
    fn non_utf8_names_are_rejected() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(OsStr::from_bytes(b"bad\xff")), "x").unwrap();
        assert!(matches!(hash_dir(dir.path()), Err(TreeError::NonUtf8(_))));
    }

    #[test]
    fn a_missing_directory_is_an_io_error() {
        let error = hash_dir(Path::new("/nonexistent/oak-test")).unwrap_err();
        assert!(matches!(error, TreeError::Io { .. }));
        assert!(error.to_string().contains("/nonexistent/oak-test"));
    }

    #[test]
    fn an_empty_directory_has_the_hash_of_no_entries() {
        let dir = TempDir::new().unwrap();
        assert_eq!(
            hash_dir(dir.path()).unwrap(),
            TreeHash::compute(&[]).unwrap()
        );
    }
}
