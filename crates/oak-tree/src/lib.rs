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

/// A regular file found by [`walk`].
struct Found<'a> {
    /// Where it is on disk.
    path: &'a Path,
    /// Its path relative to the root, with `/` separators.
    relative: &'a str,
    metadata: &'a fs::Metadata,
}

enum Kind {
    Symlink,
    Directory,
    File,
    Special,
}

fn classify(kind: fs::FileType) -> Kind {
    match (kind.is_symlink(), kind.is_dir(), kind.is_file()) {
        (true, _, _) => Kind::Symlink,
        (_, true, _) => Kind::Directory,
        (_, _, true) => Kind::File,
        _ => Kind::Special,
    }
}

/// Calls `on_file` for every regular file below `root`, applying the tree
/// rules (symlinks, special files, UTF-8 names, root `.git`).
fn walk(
    root: &Path,
    mut on_file: impl FnMut(Found<'_>) -> Result<(), TreeError>,
) -> Result<(), TreeError> {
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
            match classify(metadata.file_type()) {
                Kind::Symlink => return Err(TreeError::Symlink(path)),
                Kind::Special => return Err(TreeError::SpecialFile(path)),
                Kind::Directory => pending.push((path, format!("{relative}/"))),
                Kind::File => on_file(Found {
                    path: &path,
                    relative: &relative,
                    metadata: &metadata,
                })?,
            }
        }
    }
    Ok(())
}

/// The regular files below `root`, as tree entries.
pub fn read_entries(root: &Path) -> Result<Vec<TreeEntry>, TreeError> {
    let mut entries = Vec::new();
    walk(root, |found| {
        let file = File::open(found.path).map_err(io_error(found.path))?;
        let digest = FileDigest::of_reader(file).map_err(io_error(found.path))?;
        entries.push(TreeEntry {
            path: found.relative.to_owned(),
            executable: is_executable(found.metadata),
            digest,
        });
        Ok(())
    })?;
    Ok(entries)
}

/// Copies the package tree at `from` into the existing directory `to`, under
/// the same rules as hashing, so the copy has the same hash. Keeps the
/// executable bit.
pub fn copy_tree(from: &Path, to: &Path) -> Result<(), TreeError> {
    walk(from, |found| {
        let target = to.join(found.relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_error(parent))?;
        }
        fs::copy(found.path, &target).map_err(io_error(&target))?;
        Ok(())
    })
}

/// `root` and everything below it, parents before their children.
fn paths_below(root: &Path) -> Result<Vec<PathBuf>, TreeError> {
    let mut all = vec![root.to_owned()];
    let mut next = 0;
    while let Some(dir) = all.get(next).cloned() {
        next += 1;
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&dir).map_err(io_error(&dir))? {
            all.push(entry.map_err(io_error(&dir))?.path());
        }
    }
    Ok(all)
}

#[cfg(unix)]
fn change_mode(path: &Path, change: impl Fn(u32) -> u32) -> Result<(), TreeError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::symlink_metadata(path)
        .map_err(io_error(path))?
        .permissions()
        .mode();
    fs::set_permissions(path, fs::Permissions::from_mode(change(mode))).map_err(io_error(path))
}

#[cfg(not(unix))]
fn change_mode(_: &Path, _: impl Fn(u32) -> u32) -> Result<(), TreeError> {
    Ok(())
}

/// Removes write permission from everything under `root` (and `root`), so a
/// tree cannot be changed by accident.
pub fn make_read_only(root: &Path) -> Result<(), TreeError> {
    paths_below(root)?
        .iter()
        .try_for_each(|path| change_mode(path, |mode| mode & !0o222))
}

/// Gives the owner write permission on everything under `root` (and `root`),
/// so the tree can be edited or deleted.
pub fn make_writable(root: &Path) -> Result<(), TreeError> {
    paths_below(root)?
        .iter()
        .try_for_each(|path| change_mode(path, |mode| mode | 0o200))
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
    fn a_copy_has_the_same_hash_and_keeps_the_executable_bit() {
        let from = TempDir::new().unwrap();
        write(from.path(), "a.dyd", "one");
        write(from.path(), "src/run", "two");
        write(from.path(), ".git/HEAD", "ref");
        fs::set_permissions(
            from.path().join("src/run"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let to = TempDir::new().unwrap();
        copy_tree(from.path(), to.path()).unwrap();
        assert_eq!(hash_dir(to.path()).unwrap(), hash_dir(from.path()).unwrap());
        assert!(!to.path().join(".git").exists());
        assert_eq!(
            fs::read_to_string(to.path().join("src/run")).unwrap(),
            "two"
        );
    }

    #[test]
    fn copying_applies_the_same_rules_as_hashing() {
        let from = TempDir::new().unwrap();
        write(from.path(), "a", "1");
        symlink("a", from.path().join("link")).unwrap();
        let to = TempDir::new().unwrap();
        assert!(matches!(
            copy_tree(from.path(), to.path()),
            Err(TreeError::Symlink(_))
        ));
    }

    #[test]
    fn copying_reports_a_file_where_a_directory_is_needed() {
        let from = TempDir::new().unwrap();
        write(from.path(), "a/b", "2");
        let to = TempDir::new().unwrap();
        write(to.path(), "a", "occupied");
        assert!(matches!(
            copy_tree(from.path(), to.path()),
            Err(TreeError::Io { .. })
        ));
    }

    #[test]
    fn permissions_can_be_removed_and_restored_for_a_whole_tree() {
        let dir = TempDir::new().unwrap();
        write(dir.path(), "a.dyd", "1");
        write(dir.path(), "src/b.dyd", "2");
        let writable = |path: &str| {
            fs::metadata(dir.path().join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o200
                != 0
        };
        make_read_only(dir.path()).unwrap();
        for path in ["", "a.dyd", "src", "src/b.dyd"] {
            assert!(!writable(path), "{path:?}");
        }
        make_writable(dir.path()).unwrap();
        for path in ["", "a.dyd", "src", "src/b.dyd"] {
            assert!(writable(path), "{path:?}");
        }
        let error = make_read_only(&dir.path().join("missing")).unwrap_err();
        assert!(matches!(error, TreeError::Io { .. }));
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
