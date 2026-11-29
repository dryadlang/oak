use std::collections::BTreeMap;

use oak_spec::{Dependency, LockedSource, PackageName, Source, TreeHash};
use semver::Version;

/// Why a provider could not answer (network failure, unreadable manifest).
pub type ProviderError = Box<dyn std::error::Error + Send + Sync>;

/// One installable revision of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The package's version.
    pub version: Version,
    /// The exact revision. Two candidates are the same revision when their pins
    /// are equal.
    pub pin: LockedSource,
}

/// What is known about a candidate once it has been looked at.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Metadata {
    /// What it depends on. Paths must already be resolved against the manifest
    /// they were written in, so equal paths mean the same directory.
    pub dependencies: BTreeMap<PackageName, Dependency>,
    /// The tree hash of its files. Required for git packages in a lockfile.
    pub checksum: Option<TreeHash>,
}

/// The resolver's view of the world.
pub trait Provider {
    /// The revisions of `name` that satisfy `source`, preferred (newest) first.
    ///
    /// A version range gives every matching tag; a tag, branch, revision or
    /// path gives exactly one candidate. Return an empty list when nothing
    /// matches; errors are for failures, not for "no such version". Called at
    /// most once per distinct (name, source).
    fn candidates(
        &self,
        name: &PackageName,
        source: &Source,
    ) -> Result<Vec<Candidate>, ProviderError>;

    /// What `candidate` depends on. Called at most once per candidate.
    fn metadata(
        &self,
        name: &PackageName,
        candidate: &Candidate,
    ) -> Result<Metadata, ProviderError>;
}
