//! The record of what Oak installed: `dryad_modules/.oak-state.toml`.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use oak_spec::PackageName;
use serde::{Deserialize, Serialize};

use crate::LinkError;

/// File name of the record inside the modules directory.
pub const STATE_FILE: &str = ".oak-state.toml";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawState {
    #[serde(default)]
    packages: BTreeMap<String, String>,
}

/// Installed packages and the fingerprint each was installed with.
#[derive(Debug, Default)]
pub struct State {
    pub packages: BTreeMap<PackageName, String>,
    path: PathBuf,
}

impl State {
    /// Reads the record. A missing file is an empty record.
    pub fn load(modules_dir: &Path) -> Result<Self, LinkError> {
        let path = modules_dir.join(STATE_FILE);
        let bad = |reason: String| LinkError::BadState {
            path: path.clone(),
            reason,
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    packages: BTreeMap::new(),
                    path,
                });
            }
            Err(source) => return Err(LinkError::Io { path, source }),
        };
        let raw: RawState = toml::from_str(&text).map_err(|e| bad(e.message().to_owned()))?;
        let packages = raw
            .packages
            .into_iter()
            .map(|(key, fingerprint)| {
                let name = key
                    .parse()
                    .map_err(|_| bad(format!("{key:?} is not a package name")))?;
                Ok((name, fingerprint))
            })
            .collect::<Result<_, LinkError>>()?;
        Ok(Self { packages, path })
    }

    /// Writes the record atomically.
    pub fn save(&self) -> Result<(), LinkError> {
        let raw = RawState {
            packages: self
                .packages
                .iter()
                .map(|(n, f)| (n.to_string(), f.clone()))
                .collect(),
        };
        let text = toml::to_string(&raw).expect("a map of strings always serializes");
        let io = |source| LinkError::Io {
            path: self.path.clone(),
            source,
        };
        let temporary = self.path.with_extension("toml.tmp");
        fs::write(&temporary, text).map_err(io)?;
        fs::rename(&temporary, &self.path).map_err(io)
    }
}
