use std::path::Path;

use oak_source::GitOptions;
use oak_spec::is_valid_git_url;

use crate::{GitIndex, Registry, RegistryError};

/// Where a registry is, as written in configuration.
///
/// | Written | Kind |
/// |---------|------|
/// | `https://…`, `ssh://…`, `user@host:path` | a git index |
/// | `git+<url>` | a git index, spelled out |
/// | `sparse+https://…` | reserved for a registry served over HTTP; not implemented |
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A git repository laid out as `docs/spec/registry.md` describes.
    GitIndex(String),
}

/// Kinds that are spelled with a prefix and are reserved but not implemented.
const RESERVED_KINDS: &[&str] = &["sparse"];

/// Understands a registry location.
pub fn parse_location(text: &str) -> Result<Location, RegistryError> {
    if let Some((kind, _)) = text.split_once('+') {
        if RESERVED_KINDS.contains(&kind) {
            return Err(RegistryError::UnsupportedKind {
                location: text.to_owned(),
                kind: kind.to_owned(),
            });
        }
    }
    let url = text.strip_prefix("git+").unwrap_or(text);
    match is_valid_git_url(url) {
        true => Ok(Location::GitIndex(url.to_owned())),
        false => Err(RegistryError::InvalidLocation(text.to_owned())),
    }
}

/// Opens the registry at `text`. Local copies are kept below `home`.
pub fn open(text: &str, home: &Path, git: GitOptions) -> Result<Box<dyn Registry>, RegistryError> {
    match parse_location(text)? {
        Location::GitIndex(url) => Ok(Box::new(GitIndex::new(url, home, git))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_are_told_apart_by_their_form() {
        let git = |url: &str| Some(Location::GitIndex(url.to_owned()));
        let cases = [
            (
                "https://github.com/dryadlang/registry",
                git("https://github.com/dryadlang/registry"),
            ),
            ("git+https://example.com/r", git("https://example.com/r")),
            (
                "ssh://git@example.com/r.git",
                git("ssh://git@example.com/r.git"),
            ),
            ("git@example.com:r.git", git("git@example.com:r.git")),
        ];
        for (text, expected) in cases {
            assert_eq!(parse_location(text).ok(), expected, "{text}");
        }
    }

    #[test]
    fn reserved_kinds_and_bad_locations_are_refused_with_a_reason() {
        let reserved = parse_location("sparse+https://registry.example/index").unwrap_err();
        assert!(
            matches!(&reserved, RegistryError::UnsupportedKind { kind, .. } if kind == "sparse")
        );
        assert!(reserved.to_string().contains("cannot use"), "{reserved}");
        for bad in [
            "",
            "http://example.com/r",
            "file:///srv/r",
            "-oProxyCommand=x@h:p",
            "https://example.com/a b",
            "git+http://example.com/r",
            "registry",
        ] {
            assert!(
                matches!(parse_location(bad), Err(RegistryError::InvalidLocation(_))),
                "{bad:?}"
            );
        }
    }
}
