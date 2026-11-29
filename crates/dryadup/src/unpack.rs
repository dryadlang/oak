//! Unpacking release archives, safely.
//!
//! An archive is untrusted input even when its checksum is right (the checksum
//! says who published it, not that it is well made). Only regular files and
//! directories are written, every path stays below the destination, and the
//! total size is bounded.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component as PathPart, Path, PathBuf};

use flate2::read::GzDecoder;

use crate::error::io;
use crate::Error;

/// More than any release of these tools is, by a wide margin.
const MAX_TOTAL_BYTES: u64 = 1 << 30;

fn unsafe_archive(reason: impl Into<String>) -> Error {
    Error::UnsafeArchive(reason.into())
}

/// `name` without its first component (the `tool-version-target/` directory),
/// or `None` for the top directory itself. Anything but plain names is refused.
fn strip_top(name: &Path) -> Result<Option<PathBuf>, Error> {
    let mut relative = PathBuf::new();
    let mut top_seen = false;
    for part in name.components() {
        match part {
            PathPart::CurDir => {}
            PathPart::Normal(_) if !top_seen => top_seen = true,
            PathPart::Normal(segment) => relative.push(segment),
            _ => {
                return Err(unsafe_archive(format!(
                    "{} escapes the archive",
                    name.display()
                )))
            }
        }
    }
    Ok((!relative.as_os_str().is_empty()).then_some(relative))
}

/// Tracks how much has been written.
struct Budget(u64);

impl Budget {
    fn spend(&mut self, bytes: u64) -> Result<(), Error> {
        self.0 = self.0.saturating_add(bytes);
        match self.0 > MAX_TOTAL_BYTES {
            true => Err(unsafe_archive("it unpacks to more than 1 GiB")),
            false => Ok(()),
        }
    }
}

fn write_file(
    target: &Path,
    reader: &mut dyn Read,
    mode: Option<u32>,
    budget: &mut Budget,
) -> Result<(), Error> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(io(parent))?;
    }
    let mut file = fs::File::create(target).map_err(io(target))?;
    let mut limited = reader.take(MAX_TOTAL_BYTES + 1);
    let written = std::io::copy(&mut limited, &mut file).map_err(io(target))?;
    budget.spend(written)?;
    set_mode(target, mode)
}

#[cfg(unix)]
fn set_mode(target: &Path, mode: Option<u32>) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    // Keep read/write/execute for the owner and read/execute for others; drop
    // set-id bits and group/other write.
    let mode = mode.unwrap_or(0o644) & 0o755;
    fs::set_permissions(target, fs::Permissions::from_mode(mode)).map_err(io(target))
}

#[cfg(not(unix))]
fn set_mode(_target: &Path, _mode: Option<u32>) -> Result<(), Error> {
    Ok(())
}

/// Unpacks a `.tar.gz` into `dest`, dropping the top-level directory.
pub fn unpack_tar_gz(bytes: &[u8], dest: &Path) -> Result<(), Error> {
    let mut archive = tar::Archive::new(GzDecoder::new(Cursor::new(bytes)));
    let mut budget = Budget(0);
    let entries = archive
        .entries()
        .map_err(|e| unsafe_archive(format!("not a readable tar.gz: {e}")))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| unsafe_archive(format!("unreadable entry: {e}")))?;
        let name = entry
            .path()
            .map_err(|e| unsafe_archive(format!("unreadable path: {e}")))?
            .into_owned();
        let kind = entry.header().entry_type();
        let mode = entry.header().mode().ok();
        let Some(relative) = strip_top(&name)? else {
            continue;
        };
        let target = dest.join(&relative);
        match kind {
            tar::EntryType::Directory => fs::create_dir_all(&target).map_err(io(&target))?,
            tar::EntryType::Regular => write_file(&target, &mut entry, mode, &mut budget)?,
            other => {
                return Err(unsafe_archive(format!(
                    "{} is a {other:?} entry; only files and directories are allowed",
                    name.display()
                )))
            }
        }
    }
    Ok(())
}

/// Unpacks a `.zip` into `dest`, dropping the top-level directory.
pub fn unpack_zip(bytes: &[u8], dest: &Path) -> Result<(), Error> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| unsafe_archive(format!("not a readable zip: {e}")))?;
    let mut budget = Budget(0);
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| unsafe_archive(format!("unreadable entry: {e}")))?;
        let name = PathBuf::from(entry.name());
        let mode = entry.unix_mode();
        if entry.is_symlink() {
            return Err(unsafe_archive(format!(
                "{} is a symbolic link",
                name.display()
            )));
        }
        let Some(relative) = strip_top(&name)? else {
            continue;
        };
        let target = dest.join(&relative);
        match entry.is_dir() {
            true => fs::create_dir_all(&target).map_err(io(&target))?,
            false => write_file(&target, &mut entry, mode, &mut budget)?,
        }
    }
    Ok(())
}

/// Unpacks `bytes` by the extension of `name`.
pub fn unpack(name: &str, bytes: &[u8], dest: &Path) -> Result<(), Error> {
    match name.ends_with(".zip") {
        true => unpack_zip(bytes, dest),
        false => unpack_tar_gz(bytes, dest),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::testing::tarball;

    fn zipball(entries: &[(&str, &str)], symlink: Option<&str>) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        for (path, content) in entries {
            match content.is_empty() && path.ends_with('/') {
                true => writer.add_directory(*path, options).unwrap(),
                false => {
                    writer.start_file(*path, options).unwrap();
                    writer.write_all(content.as_bytes()).unwrap();
                }
            }
        }
        if let Some(path) = symlink {
            writer.add_symlink(path, "/etc/passwd", options).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn dest() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn the_top_directory_is_dropped_and_files_land_below_the_destination() {
        let bytes = tarball(&[
            ("tool-1.0.0-x/", b'5', "", 0o755),
            ("tool-1.0.0-x/bin/", b'5', "", 0o755),
            ("tool-1.0.0-x/bin/tool", b'0', "#!/bin/sh\n", 0o755),
            ("tool-1.0.0-x/LICENSE", b'0', "MIT", 0o644),
        ]);
        let dir = dest();
        unpack_tar_gz(&bytes, dir.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("bin/tool")).unwrap(),
            "#!/bin/sh\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("LICENSE")).unwrap(),
            "MIT"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &str| {
                fs::metadata(dir.path().join(p))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777
            };
            assert_eq!(mode("bin/tool"), 0o755);
            assert_eq!(mode("LICENSE"), 0o644);
        }
    }

    #[cfg(unix)]
    #[test]
    fn set_id_and_group_write_bits_are_dropped() {
        use std::os::unix::fs::PermissionsExt;
        let bytes = tarball(&[("t/x", b'0', "x", 0o6777)]);
        let dir = dest();
        unpack_tar_gz(&bytes, dir.path()).unwrap();
        assert_eq!(
            fs::metadata(dir.path().join("x"))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777,
            0o755
        );
    }

    #[test]
    fn paths_that_climb_or_are_absolute_are_refused_and_nothing_is_written() {
        for path in ["t/../../evil", "/etc/evil", "../evil", "t/a/../../../evil"] {
            let mut bytes = Vec::new();
            // The tar writer refuses such names, so build the header by hand.
            bytes.extend(tarball(&[(path, b'0', "x", 0o644)]));
            let dir = dest();
            let error = unpack_tar_gz(&bytes, dir.path()).unwrap_err();
            assert!(matches!(error, Error::UnsafeArchive(_)), "{path}: {error}");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "{path}");
        }
    }

    #[test]
    fn links_and_other_special_entries_are_refused() {
        for kind in *b"21" {
            let bytes = tarball(&[
                ("t/bin/", b'5', "", 0o755),
                ("t/bin/link", kind, "/etc/passwd", 0o777),
            ]);
            let error = unpack_tar_gz(&bytes, dest().path()).unwrap_err();
            assert!(
                error.to_string().contains("only files and directories"),
                "{error}"
            );
        }
    }

    #[test]
    fn garbage_is_not_an_archive() {
        let error = unpack_tar_gz(b"definitely not gzip", dest().path()).unwrap_err();
        assert!(matches!(error, Error::UnsafeArchive(_)), "{error}");
        assert!(unpack_zip(b"nope", dest().path()).is_err());
    }

    #[test]
    fn a_zip_unpacks_the_same_way_and_refuses_links_and_climbing() {
        let bytes = zipball(
            &[("t/", ""), ("t/bin/tool.exe", "MZ"), ("t/LICENSE", "MIT")],
            None,
        );
        let dir = dest();
        unpack_zip(&bytes, dir.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("bin/tool.exe")).unwrap(),
            "MZ"
        );

        let linked = zipball(&[("t/ok", "x")], Some("t/link"));
        assert!(unpack_zip(&linked, dest().path())
            .unwrap_err()
            .to_string()
            .contains("symbolic link"));

        let climbing = zipball(&[("t/../../evil", "x")], None);
        let target = dest();
        assert!(matches!(
            unpack_zip(&climbing, target.path()),
            Err(Error::UnsafeArchive(_))
        ));
        assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_extension_chooses_the_format() {
        let dir = dest();
        unpack("a.zip", &zipball(&[("t/f", "z")], None), dir.path()).unwrap();
        unpack(
            "a.tar.gz",
            &tarball(&[("t/g", b'0', "g", 0o644)]),
            dir.path(),
        )
        .unwrap();
        assert!(dir.path().join("f").exists() && dir.path().join("g").exists());
    }

    #[test]
    fn the_size_budget_is_enforced() {
        let mut budget = Budget(0);
        assert!(budget.spend(MAX_TOTAL_BYTES).is_ok());
        assert!(budget.spend(1).unwrap_err().to_string().contains("1 GiB"));
        assert!(Budget(u64::MAX - 1).spend(10).is_err());
    }

    #[test]
    fn only_plain_names_pass_the_top_directory_strip() {
        let strip = |p: &str| strip_top(Path::new(p)).map(|o| o.map(|p| p.display().to_string()));
        assert_eq!(strip("t/a/b").unwrap().as_deref(), Some("a/b"));
        assert_eq!(strip("t/").unwrap(), None);
        assert_eq!(strip("./t/a").unwrap().as_deref(), Some("a"));
        assert!(strip("t/../a").is_err());
        assert!(strip("/abs").is_err());
    }
}
