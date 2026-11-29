use std::fmt;

use oak_spec::PackageName;
use semver::Version;

use crate::provider::ProviderError;

/// One requirement on a package, as shown in a conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequirementInfo {
    /// Who asked: `name version`, or the root package.
    pub requirer: String,
    /// What it asked for, for example `^1.2 from https://...`.
    pub wants: String,
    /// The versions that satisfy this requirement on its own, newest first.
    pub versions: Vec<Version>,
}

/// No version of a package satisfies all the requirements on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The package.
    pub name: PackageName,
    /// Every requirement made on it so far.
    pub requirements: Vec<RequirementInfo>,
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no version of {} satisfies every requirement", self.name)?;
        for requirement in &self.requirements {
            let versions = match requirement.versions.is_empty() {
                true => "no matching version".to_owned(),
                false => requirement
                    .versions
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
            };
            write!(
                f,
                "\n  {} requires {}: {versions}",
                requirement.requirer, requirement.wants
            )?;
        }
        Ok(())
    }
}

/// Why resolution failed.
#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    /// The requirements cannot all be met.
    #[error("{0}")]
    Conflict(Conflict),
    /// The provider failed while looking at a package.
    #[error("{name}: {error}")]
    Provider {
        /// The package being looked at.
        name: PackageName,
        /// What went wrong.
        error: ProviderError,
    },
    /// A dependency names the root package itself.
    #[error("{requirer} depends on {root}, which is the package being resolved")]
    DependsOnRoot {
        /// The root package.
        root: PackageName,
        /// Who depends on it.
        requirer: String,
    },
    /// The search gave up after too many steps.
    #[error("resolution gave up after {0} steps: the dependency graph is too tangled")]
    TooComplex(usize),
    /// A git package has no checksum, so it cannot be written to a lockfile.
    #[error("{0} has no checksum, so it cannot be locked")]
    MissingChecksum(PackageName),
}
