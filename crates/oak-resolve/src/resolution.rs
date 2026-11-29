use std::collections::{BTreeMap, BTreeSet};

use oak_spec::{LockedPackage, LockedSource, Lockfile, PackageName, TreeHash};
use semver::Version;

use crate::error::ResolveError;

/// One package in the result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPackage {
    /// The chosen version.
    pub version: Version,
    /// The exact revision.
    pub pin: LockedSource,
    /// The tree hash, when the provider knew it.
    pub checksum: Option<TreeHash>,
    /// Names of the packages it depends on.
    pub dependencies: BTreeSet<PackageName>,
}

/// The chosen version of every package the root depends on, directly or not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolution {
    /// What the root package asked for, per dependency (see
    /// `Lockfile::requires`).
    pub requires: BTreeMap<PackageName, String>,
    /// One entry per name.
    pub packages: BTreeMap<PackageName, ResolvedPackage>,
}

impl Resolution {
    /// The lockfile for this resolution. Git packages need a checksum.
    pub fn into_lockfile(self) -> Result<Lockfile, ResolveError> {
        let mut lockfile = Lockfile {
            requires: self.requires,
            ..Lockfile::default()
        };
        for (name, package) in self.packages {
            if matches!(package.pin, LockedSource::Git { .. }) && package.checksum.is_none() {
                return Err(ResolveError::MissingChecksum(name));
            }
            lockfile.packages.insert(
                name,
                LockedPackage {
                    version: package.version,
                    source: package.pin,
                    checksum: package.checksum,
                    dependencies: package.dependencies,
                },
            );
        }
        Ok(lockfile)
    }
}
