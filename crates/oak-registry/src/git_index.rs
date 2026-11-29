use std::cell::OnceCell;
use std::fs;
use std::path::{Path, PathBuf};

use oak_source::GitOptions;
use oak_spec::{registry_entry_path, PackageName, RegistryEntry, RegistryRoot};
use sha2::{Digest, Sha256};

use crate::{Lookup, Registry, RegistryError};

/// The ref that holds the registry's latest commit in the local copy.
const INDEX_REF: &str = "refs/oak/index";

/// No entry is near this size; a bigger file is not an entry.
const MAX_FILE_SIZE: usize = 16 * 1024;

/// A registry kept in a git repository.
///
/// The repository is fetched (one commit deep) into a bare copy below the Oak
/// home. Files are read from the fetched commit with `git ls-tree` and
/// `git cat-file`, never checked out: nothing from the registry is written to a
/// working directory, no attributes or filters apply, and a symbolic link or a
/// submodule where a file should be is refused instead of followed.
pub struct GitIndex {
    url: String,
    cache: PathBuf,
    git: GitOptions,
    updated: OnceCell<Option<String>>,
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> RegistryError + '_ {
    move |source| RegistryError::Io {
        path: path.to_owned(),
        source,
    }
}

/// A short, stable directory name for a URL.
fn directory_name(url: &str) -> String {
    Sha256::digest(url.as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

impl GitIndex {
    /// The registry at `url` (already validated), with its local copy below
    /// `home`. Nothing is fetched until the first lookup.
    pub fn new(url: impl Into<String>, home: &Path, git: GitOptions) -> Self {
        let url = url.into();
        Self {
            cache: home.join("registry").join(directory_name(&url)),
            url,
            git,
            updated: OnceCell::new(),
        }
    }

    fn run(&self, operation: &'static str, args: &[&str]) -> Result<String, RegistryError> {
        Ok(self.git.run(operation, Some(&self.cache), args)?)
    }

    fn has_copy(&self) -> bool {
        self.run(
            "rev-parse",
            &["rev-parse", "--verify", "--quiet", INDEX_REF],
        )
        .is_ok()
    }

    /// Brings the local copy up to date, once per instance. Returns a warning
    /// when the registry could not be reached and an older copy is used.
    fn update(&self) -> Result<Option<String>, RegistryError> {
        if let Some(done) = self.updated.get() {
            return Ok(done.clone());
        }
        fs::create_dir_all(&self.cache).map_err(io_error(&self.cache))?;
        if !self.cache.join("HEAD").exists() {
            self.run("init", &["init", "--bare", "--quiet"])?;
        }
        let refspec = format!("+HEAD:{INDEX_REF}");
        let fetched = self.run(
            "fetch",
            &[
                "fetch",
                "--quiet",
                "--depth",
                "1",
                "--no-tags",
                "--",
                &self.url,
                &refspec,
            ],
        );
        let warning = match (fetched, self.has_copy()) {
            (Ok(_), _) => None,
            (Err(error), true) => Some(format!(
                "could not update the registry ({error}); using the copy from the last successful update"
            )),
            (Err(error), false) => {
                return Err(RegistryError::Unavailable {
                    url: self.url.clone(),
                    reason: error.to_string(),
                })
            }
        };
        let _ = self.updated.set(warning.clone());
        Ok(warning)
    }

    /// The text of a regular file of the registry, or `None` when it is absent.
    fn read(&self, path: &str) -> Result<Option<String>, RegistryError> {
        let listing = self.run("ls-tree", &["ls-tree", INDEX_REF, "--", path])?;
        let Some(line) = listing.lines().next() else {
            return Ok(None);
        };
        let (meta, _) = line.split_once('\t').unwrap_or((line, ""));
        let fields: Vec<&str> = meta.split(' ').collect();
        let [mode, kind, id] = fields.as_slice() else {
            return Err(RegistryError::NotAFile(path.to_owned()));
        };
        let regular = matches!(*mode, "100644" | "100755") && *kind == "blob";
        if !regular || !is_object_id(id) {
            return Err(RegistryError::NotAFile(path.to_owned()));
        }
        let size = self.run("cat-file", &["cat-file", "-s", id])?;
        if size
            .trim()
            .parse::<usize>()
            .map_or(true, |size| size > MAX_FILE_SIZE)
        {
            return Err(RegistryError::TooLarge(path.to_owned()));
        }
        Ok(Some(self.run("cat-file", &["cat-file", "blob", id])?))
    }
}

impl Registry for GitIndex {
    fn lookup(&self, name: &PackageName) -> Result<Lookup, RegistryError> {
        let warning = self.update()?;
        let root = self
            .read("registry.toml")?
            .ok_or_else(|| RegistryError::NotARegistry(self.url.clone()))?;
        RegistryRoot::parse(&root).map_err(|error| RegistryError::Format {
            file: "registry.toml".to_owned(),
            error,
        })?;
        let path = registry_entry_path(name);
        let entry = match self.read(&path)? {
            None => None,
            Some(text) => Some(
                RegistryEntry::parse(&text)
                    .map_err(|error| RegistryError::Format { file: path, error })?,
            ),
        };
        Ok(Lookup { entry, warning })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_names_are_stable_and_distinct() {
        assert_eq!(
            directory_name("https://a.test/r"),
            directory_name("https://a.test/r")
        );
        assert_ne!(
            directory_name("https://a.test/r"),
            directory_name("https://b.test/r")
        );
        assert_eq!(directory_name("x").len(), 16);
    }

    #[test]
    fn object_ids_are_full_hex() {
        assert!(is_object_id(&"a".repeat(40)));
        assert!(is_object_id(&"0".repeat(64)));
        for bad in ["", "abc", &"g".repeat(40), &"a".repeat(41)] {
            assert!(!is_object_id(bad), "{bad:?}");
        }
    }
}
