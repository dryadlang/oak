//! Errors of manifest parsing. Every error has a stable [`code`](ManifestError::code)
//! that the conformance suite in `spec/conformance/` checks, so other clients
//! can report the same classes of failure.

use crate::name::NameError;

/// Why a dependency entry was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DependencyError {
    /// The dependency's name is not a valid package name.
    #[error("{0}")]
    Name(NameError),
    /// The entry is neither a string nor a table, or a table field is wrong.
    #[error("invalid dependency entry: {0}")]
    Shape(String),
    /// A table with neither `git` nor `path`.
    #[error("needs a source: `git` or `path`")]
    NoSource,
    /// A table with both `git` and `path`.
    #[error("`git` and `path` cannot be combined")]
    TwoSources,
    /// A git dependency with none of `version`, `tag`, `rev`, `branch`.
    #[error("a git dependency needs exactly one of `version`, `tag`, `rev` or `branch`")]
    NoSelector,
    /// A git dependency with more than one selector.
    #[error("only one of `version`, `tag`, `rev` and `branch` is allowed, found {0}")]
    ManySelectors(String),
    /// A path dependency with a git selector.
    #[error("a path dependency cannot have `{0}`")]
    SelectorOnPath(&'static str),
    /// The git URL is not https, ssh or scp-like.
    #[error("unsupported git URL {0:?}: use https://, ssh:// or user@host:path")]
    BadUrl(String),
    /// The semver range does not parse.
    #[error("invalid version range {0:?}")]
    BadVersionReq(String),
    /// The tag, branch or revision is not an acceptable git reference.
    #[error("invalid {kind} {value:?}")]
    BadReference {
        /// `tag`, `branch` or `rev`.
        kind: &'static str,
        /// The rejected value.
        value: String,
    },
    /// The path is empty or contains NUL.
    #[error("invalid path {0:?}")]
    BadPath(String),
    /// The `host:owner/repo@range` shorthand is malformed.
    #[error("invalid shorthand {0:?}: expected host:owner/repo@range")]
    BadShorthand(String),
    /// The shorthand names a host Oak does not know.
    #[error("unknown host {0:?} in shorthand: use github, gitlab or codeberg")]
    UnknownHost(String),
}

impl DependencyError {
    /// A short, stable identifier for this class of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Name(_) => "invalid-dependency-name",
            Self::Shape(_) => "invalid-dependency",
            Self::NoSource => "dependency-no-source",
            Self::TwoSources => "dependency-two-sources",
            Self::NoSelector => "dependency-no-selector",
            Self::ManySelectors(_) => "dependency-many-selectors",
            Self::SelectorOnPath(_) => "dependency-selector-on-path",
            Self::BadUrl(_) => "dependency-bad-url",
            Self::BadVersionReq(_) => "dependency-bad-version",
            Self::BadReference { .. } => "dependency-bad-reference",
            Self::BadPath(_) => "dependency-bad-path",
            Self::BadShorthand(_) => "dependency-bad-shorthand",
            Self::UnknownHost(_) => "dependency-unknown-host",
        }
    }
}

/// Why an `oak.toml` was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    /// Not valid TOML, or a missing/unknown field or a field of the wrong type.
    #[error("oak.toml is malformed: {0}")]
    Syntax(String),
    /// `package.name` is invalid.
    #[error("package.name: {0}")]
    InvalidName(NameError),
    /// `package.version` is not a semantic version.
    #[error("package.version {0:?} is not a semantic version")]
    InvalidVersion(String),
    /// `package.type` is not `library`.
    #[error("package.type {0:?} is not supported: only \"library\" packages can be installed")]
    UnsupportedType(String),
    /// `package.dryad` is not a semver range.
    #[error("package.dryad {0:?} is not a version range")]
    InvalidDryadRequirement(String),
    /// `package.entry` is not a relative path inside the package.
    #[error("package.entry {0:?} must be a relative path without `..`")]
    InvalidEntry(String),
    /// A dependency entry is invalid.
    #[error("dependency {name:?}: {error}")]
    Dependency {
        /// The key in `[dependencies]`.
        name: String,
        /// What is wrong with it.
        error: DependencyError,
    },
    /// The package lists itself as a dependency.
    #[error("{0} depends on itself")]
    SelfDependency(String),
}

impl ManifestError {
    /// A short, stable identifier for this class of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Syntax(_) => "syntax",
            Self::InvalidName(_) => "invalid-name",
            Self::InvalidVersion(_) => "invalid-version",
            Self::UnsupportedType(_) => "unsupported-type",
            Self::InvalidDryadRequirement(_) => "invalid-dryad-requirement",
            Self::InvalidEntry(_) => "invalid-entry",
            Self::Dependency { error, .. } => error.code(),
            Self::SelfDependency(_) => "self-dependency",
        }
    }
}
