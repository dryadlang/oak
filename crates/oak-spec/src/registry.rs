//! The registry formats: what a registry stores about a package, and where.
//!
//! A registry maps package names to repositories. It stores nothing else about
//! a package: the version, description and licence are read from the package's
//! own `oak.toml`, so they cannot go stale here. See `docs/spec/registry.md`.

use serde::Deserialize;

use crate::{is_valid_git_url, PackageName};

/// The registry format this crate understands.
pub const REGISTRY_FORMAT_VERSION: u32 = 1;

/// Why a registry file was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryFormatError {
    /// Not TOML, a field of the wrong type, or a field that does not exist.
    #[error("invalid TOML: {0}")]
    Syntax(String),
    /// An entry without `repository`.
    #[error("missing `repository`")]
    NoRepository,
    /// `repository` is not an https or ssh git URL.
    #[error("repository {0:?} is not an https://, ssh:// or user@host:path git URL")]
    BadUrl(String),
    /// A `registry.toml` without `version`.
    #[error("missing `version`")]
    NoVersion,
    /// A registry in a format this client does not know.
    #[error("registry format version {0} is not supported (this client reads version {REGISTRY_FORMAT_VERSION})")]
    UnsupportedVersion(u32),
}

impl RegistryFormatError {
    /// A short, stable identifier for this class of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Syntax(_) => "registry-syntax",
            Self::NoRepository => "registry-no-repository",
            Self::BadUrl(_) => "registry-bad-url",
            Self::NoVersion => "registry-no-version",
            Self::UnsupportedVersion(_) => "registry-unsupported-version",
        }
    }
}

fn syntax_error(error: &toml::de::Error) -> RegistryFormatError {
    // Some syntax errors carry no message of their own.
    let message = match error.message() {
        "" => "not valid TOML",
        message => message,
    };
    RegistryFormatError::Syntax(message.to_owned())
}

/// A package in a registry: where its repository is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// The git URL of the package's repository.
    pub repository: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    repository: Option<String>,
}

impl RegistryEntry {
    /// Parses and validates the contents of an entry file.
    pub fn parse(text: &str) -> Result<Self, RegistryFormatError> {
        let raw: RawEntry = toml::from_str(text).map_err(|e| syntax_error(&e))?;
        let repository = raw.repository.ok_or(RegistryFormatError::NoRepository)?;
        match is_valid_git_url(&repository) {
            true => Ok(Self { repository }),
            false => Err(RegistryFormatError::BadUrl(repository)),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRoot {
    version: Option<u32>,
}

/// The `registry.toml` at the root of a registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistryRoot {
    /// The format version of the registry.
    pub version: u32,
}

impl RegistryRoot {
    /// Parses `registry.toml` and checks that this client can read it.
    pub fn parse(text: &str) -> Result<Self, RegistryFormatError> {
        let raw: RawRoot = toml::from_str(text).map_err(|e| syntax_error(&e))?;
        match raw.version.ok_or(RegistryFormatError::NoVersion)? {
            REGISTRY_FORMAT_VERSION => Ok(Self {
                version: REGISTRY_FORMAT_VERSION,
            }),
            other => Err(RegistryFormatError::UnsupportedVersion(other)),
        }
    }
}

/// Where the entry for `name` is, relative to the root of a registry:
/// `packages/<first letter>/<name>.toml`, so `@acme/math` is
/// `packages/a/@acme/math.toml` and `geom` is `packages/g/geom.toml`.
///
/// The first letter spreads packages over directories (as Homebrew and winget
/// do). It is the first letter of the scope when there is one, so everything
/// of one vendor is together.
pub fn registry_entry_path(name: &PackageName) -> String {
    let first = name
        .scope()
        .unwrap_or_else(|| name.name())
        .chars()
        .next()
        .expect("package name segments are never empty");
    format!("packages/{first}/{name}.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> PackageName {
        text.parse().unwrap()
    }

    #[test]
    fn paths_are_sharded_by_the_first_letter_of_scope_or_name() {
        let cases = [
            ("geom", "packages/g/geom.toml"),
            ("@acme/math", "packages/a/@acme/math.toml"),
            ("@zed/alpha", "packages/z/@zed/alpha.toml"),
            ("9lives", "packages/9/9lives.toml"),
            ("@1st/x", "packages/1/@1st/x.toml"),
        ];
        for (package, path) in cases {
            assert_eq!(registry_entry_path(&name(package)), path, "{package}");
        }
    }

    #[test]
    fn an_entry_needs_a_valid_repository_and_nothing_else() {
        let ok = RegistryEntry::parse("repository = \"https://github.com/acme/math\"\n").unwrap();
        assert_eq!(ok.repository, "https://github.com/acme/math");
        assert!(RegistryEntry::parse("repository = \"git@github.com:acme/math.git\"").is_ok());
        let cases = [
            ("", "registry-no-repository"),
            ("repository = 5", "registry-syntax"),
            (
                "repository = \"https://x.test/a\"\nname = \"a\"",
                "registry-syntax",
            ),
            ("repository = [", "registry-syntax"),
            ("repository = \"http://x.test/a\"", "registry-bad-url"),
            ("repository = \"-oProxyCommand=x@h:p\"", "registry-bad-url"),
            ("repository = \"https://x.test/a b\"", "registry-bad-url"),
            ("repository = \"\"", "registry-bad-url"),
        ];
        for (text, code) in cases {
            assert_eq!(
                RegistryEntry::parse(text).unwrap_err().code(),
                code,
                "{text:?}"
            );
        }
    }

    #[test]
    fn the_root_names_a_format_this_client_reads() {
        assert_eq!(RegistryRoot::parse("version = 1").unwrap().version, 1);
        let cases = [
            ("", "registry-no-version"),
            ("version = 2", "registry-unsupported-version"),
            ("version = 0", "registry-unsupported-version"),
            ("version = \"1\"", "registry-syntax"),
            ("version = 1\nname = \"x\"", "registry-syntax"),
        ];
        for (text, code) in cases {
            assert_eq!(
                RegistryRoot::parse(text).unwrap_err().code(),
                code,
                "{text:?}"
            );
        }
        let message = RegistryRoot::parse("version = 7").unwrap_err().to_string();
        assert!(
            message.contains("version 7") && message.contains("reads version 1"),
            "{message}"
        );
    }
}
