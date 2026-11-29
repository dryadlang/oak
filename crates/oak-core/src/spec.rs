//! What a user types after `oak add`: a package source and, optionally, which
//! revision of it.
//!
//! | Form | Meaning |
//! |------|---------|
//! | `github:owner/repo` (also `gitlab:`, `codeberg:`) | A repository on a known host |
//! | `github:owner/repo@^1.2` | The same, with a version range |
//! | `https://…`, `ssh://…`, `user@host:path` | Any git repository |
//! | `./dir`, `../dir`, `/dir` | A local directory |
//!
//! The revision comes from the range after `@` (shorthand only) or from one of
//! the flags, never both. Without any, the newest version tag is used.

use std::path::PathBuf;

use oak_spec::{
    is_valid_git_url, is_valid_ref_name, is_valid_rev, shorthand_url, DependencyError, Selector,
};
use semver::VersionReq;

/// Where a package to add lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A git repository. `selector` is `None` for "the newest version".
    Git {
        /// The repository URL.
        url: String,
        /// Which revision, if the user said.
        selector: Option<Selector>,
    },
    /// A local directory, as typed.
    Path(PathBuf),
}

/// The revision flags of `oak add`. At most one may be set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelectorFlags {
    /// `--version RANGE`.
    pub version: Option<String>,
    /// `--tag TAG`.
    pub tag: Option<String>,
    /// `--branch BRANCH`.
    pub branch: Option<String>,
    /// `--rev COMMIT`.
    pub rev: Option<String>,
}

/// Why a spec could not be understood.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    /// More than one of `--version`, `--tag`, `--branch`, `--rev`.
    #[error("use only one of --version, --tag, --branch and --rev")]
    TooManySelectors,
    /// A range after `@` and a flag.
    #[error("{0:?} already has a version range; drop it or the flag")]
    SelectorTwice(String),
    /// A flag on a local directory.
    #[error("a local directory has no versions: --{0} does not apply")]
    SelectorOnPath(&'static str),
    /// A version range that does not parse.
    #[error("invalid version range {0:?}")]
    BadVersionReq(String),
    /// A tag, branch or revision that is not acceptable.
    #[error("invalid {kind} {value:?}")]
    BadReference {
        /// `tag`, `branch` or `rev`.
        kind: &'static str,
        /// The rejected value.
        value: String,
    },
    /// A git URL that is not https, ssh or scp-like.
    #[error("unsupported git URL {0:?}: use https://, ssh:// or user@host:path")]
    BadUrl(String),
    /// A shorthand that does not parse.
    #[error("{0}")]
    Shorthand(DependencyError),
}

enum Form<'a> {
    Path(&'a str),
    Url(&'a str),
    Shorthand(&'a str),
}

fn is_scp_like(text: &str) -> bool {
    text.split_once(':')
        .is_some_and(|(host, _)| host.contains('@') && !host.contains('/'))
}

fn classify(spec: &str) -> Form<'_> {
    let is_path = matches!(spec, "." | "..")
        || ["./", "../", "/"]
            .iter()
            .any(|prefix| spec.starts_with(prefix));
    match (is_path, spec.contains("://") || is_scp_like(spec)) {
        (true, _) => Form::Path(spec),
        (false, true) => Form::Url(spec),
        (false, false) => Form::Shorthand(spec),
    }
}

impl SelectorFlags {
    /// The flag that is set, as a selector. `None` when none is.
    fn selector(&self) -> Result<Option<Selector>, SpecError> {
        let set: Vec<(&'static str, &String)> = [
            ("version", &self.version),
            ("tag", &self.tag),
            ("branch", &self.branch),
            ("rev", &self.rev),
        ]
        .into_iter()
        .filter_map(|(kind, value)| value.as_ref().map(|value| (kind, value)))
        .collect();
        match set.as_slice() {
            [] => Ok(None),
            [(kind, value)] => selector_for(kind, value).map(Some),
            _ => Err(SpecError::TooManySelectors),
        }
    }

    fn first_set(&self) -> Option<&'static str> {
        [
            ("version", &self.version),
            ("tag", &self.tag),
            ("branch", &self.branch),
            ("rev", &self.rev),
        ]
        .into_iter()
        .find_map(|(kind, value)| value.as_ref().map(|_| kind))
    }
}

fn selector_for(kind: &'static str, value: &str) -> Result<Selector, SpecError> {
    let bad = || SpecError::BadReference {
        kind,
        value: value.to_owned(),
    };
    match kind {
        "version" => VersionReq::parse(value)
            .map(Selector::Version)
            .map_err(|_| SpecError::BadVersionReq(value.to_owned())),
        "tag" => is_valid_ref_name(value)
            .then(|| Selector::Tag(value.to_owned()))
            .ok_or_else(bad),
        "branch" => is_valid_ref_name(value)
            .then(|| Selector::Branch(value.to_owned()))
            .ok_or_else(bad),
        _ => is_valid_rev(value)
            .then(|| Selector::Rev(value.to_owned()))
            .ok_or_else(bad),
    }
}

/// Understands `spec` and the revision `flags`.
pub fn parse_origin(spec: &str, flags: &SelectorFlags) -> Result<Origin, SpecError> {
    let flagged = flags.selector()?;
    match classify(spec) {
        Form::Path(path) => match flags.first_set() {
            Some(kind) => Err(SpecError::SelectorOnPath(kind)),
            None => Ok(Origin::Path(PathBuf::from(path))),
        },
        Form::Url(url) => match is_valid_git_url(url) {
            true => Ok(Origin::Git {
                url: url.to_owned(),
                selector: flagged,
            }),
            false => Err(SpecError::BadUrl(url.to_owned())),
        },
        Form::Shorthand(text) => {
            let (repo, range) = match text.split_once('@') {
                Some((repo, range)) => (repo, Some(range)),
                None => (text, None),
            };
            let url = shorthand_url(repo).map_err(SpecError::Shorthand)?;
            let selector = match (range, flagged) {
                (Some(_), Some(_)) => return Err(SpecError::SelectorTwice(text.to_owned())),
                (Some(range), None) => Some(selector_for("version", range)?),
                (None, flagged) => flagged,
            };
            Ok(Origin::Git { url, selector })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(kind: &str, value: &str) -> SelectorFlags {
        let mut flags = SelectorFlags::default();
        let value = Some(value.to_owned());
        match kind {
            "version" => flags.version = value,
            "tag" => flags.tag = value,
            "branch" => flags.branch = value,
            _ => flags.rev = value,
        }
        flags
    }

    fn git(url: &str, selector: Option<Selector>) -> Origin {
        Origin::Git {
            url: url.to_owned(),
            selector,
        }
    }

    fn parse(spec: &str) -> Result<Origin, SpecError> {
        parse_origin(spec, &SelectorFlags::default())
    }

    #[test]
    fn every_form_is_recognised() {
        let range = |text: &str| Some(Selector::Version(text.parse().unwrap()));
        let cases = [
            (
                "github:acme/math",
                git("https://github.com/acme/math", None),
            ),
            (
                "github:acme/math@^1.2",
                git("https://github.com/acme/math", range("^1.2")),
            ),
            ("gitlab:g/p@1", git("https://gitlab.com/g/p", range("1"))),
            (
                "https://example.com/a/b",
                git("https://example.com/a/b", None),
            ),
            (
                "ssh://git@example.com/a/b",
                git("ssh://git@example.com/a/b", None),
            ),
            (
                "git@example.com:a/b.git",
                git("git@example.com:a/b.git", None),
            ),
            ("./libs/x", Origin::Path("./libs/x".into())),
            ("../x", Origin::Path("../x".into())),
            ("/abs/x", Origin::Path("/abs/x".into())),
            (".", Origin::Path(".".into())),
        ];
        for (spec, expected) in cases {
            assert_eq!(parse(spec), Ok(expected), "{spec}");
        }
    }

    #[test]
    fn flags_choose_the_revision() {
        let url = "https://example.com/a/b";
        let cases = [
            (
                flags("version", "^2"),
                Selector::Version("^2".parse().unwrap()),
            ),
            (flags("tag", "v1.0.0"), Selector::Tag("v1.0.0".into())),
            (flags("branch", "main"), Selector::Branch("main".into())),
            (flags("rev", "0123abc"), Selector::Rev("0123abc".into())),
        ];
        for (flags, selector) in cases {
            assert_eq!(parse_origin(url, &flags), Ok(git(url, Some(selector))));
        }
        let shorthand = parse_origin("github:a/b", &flags("tag", "v1"));
        assert_eq!(
            shorthand,
            Ok(git(
                "https://github.com/a/b",
                Some(Selector::Tag("v1".into()))
            ))
        );
    }

    #[test]
    fn bad_input_is_explained() {
        let both = SelectorFlags {
            tag: Some("v1".into()),
            branch: Some("main".into()),
            ..SelectorFlags::default()
        };
        assert_eq!(
            parse_origin("github:a/b", &both),
            Err(SpecError::TooManySelectors)
        );
        assert_eq!(
            parse_origin("github:a/b@^1", &flags("tag", "v1")),
            Err(SpecError::SelectorTwice("github:a/b@^1".into()))
        );
        assert_eq!(
            parse_origin("./x", &flags("tag", "v1")),
            Err(SpecError::SelectorOnPath("tag"))
        );
        assert_eq!(
            parse_origin("./x", &flags("rev", "0123abc")),
            Err(SpecError::SelectorOnPath("rev"))
        );
        assert_eq!(
            parse("http://example.com/a"),
            Err(SpecError::BadUrl("http://example.com/a".into()))
        );
        assert_eq!(
            parse("github:a/b@nope"),
            Err(SpecError::BadVersionReq("nope".into()))
        );
        assert!(matches!(
            parse("bitbucket:a/b"),
            Err(SpecError::Shorthand(_))
        ));
        assert!(matches!(parse("just-a-word"), Err(SpecError::Shorthand(_))));
        for (kind, value) in [
            ("version", "nope"),
            ("tag", "-x"),
            ("branch", "a b"),
            ("rev", "xyz"),
        ] {
            let result = parse_origin("https://example.com/a/b", &flags(kind, value));
            assert!(result.is_err(), "{kind} {value}");
        }
        assert!(SpecError::TooManySelectors.to_string().contains("only one"));
    }
}
