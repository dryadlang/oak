//! Dependency entries of `[dependencies]`: a table (`{ git = ..., tag = ... }`,
//! `{ path = ... }`) or the `host:owner/repo@range` shorthand.

use std::fmt;
use std::path::PathBuf;

use semver::VersionReq;
use serde::Deserialize;

use crate::error::DependencyError;

/// Where a dependency comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A git repository and the revision to take from it.
    Git {
        /// https, ssh or scp-like URL.
        url: String,
        /// How the revision is chosen.
        selector: Selector,
    },
    /// A directory on this machine, relative to the manifest or absolute.
    Path(PathBuf),
}

/// How a git dependency picks its revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// The highest `v*` tag satisfying the range.
    Version(VersionReq),
    /// One tag.
    Tag(String),
    /// One commit (7 to 64 hex digits).
    Rev(String),
    /// The head of one branch.
    Branch(String),
}

impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version(requirement) => write!(f, "{requirement}"),
            Self::Tag(tag) => write!(f, "tag {tag}"),
            Self::Rev(rev) => write!(f, "rev {rev}"),
            Self::Branch(branch) => write!(f, "branch {branch}"),
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Git { url, selector } => write!(f, "{selector} from {url}"),
            Self::Path(path) => write!(f, "path {}", path.display()),
        }
    }
}

/// A validated dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// Where it comes from.
    pub source: Source,
}

/// Hosts the shorthand understands, with their URL prefix.
const HOSTS: &[(&str, &str)] = &[
    ("github", "https://github.com/"),
    ("gitlab", "https://gitlab.com/"),
    ("codeberg", "https://codeberg.org/"),
];

const URL_SCHEMES: &[&str] = &["https://", "ssh://"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTable {
    git: Option<String>,
    path: Option<String>,
    version: Option<String>,
    tag: Option<String>,
    rev: Option<String>,
    branch: Option<String>,
}

impl Dependency {
    /// Validates one `[dependencies]` value.
    pub(crate) fn from_toml(value: toml::Value) -> Result<Self, DependencyError> {
        let source = match value {
            toml::Value::String(shorthand) => parse_shorthand(&shorthand)?,
            toml::Value::Table(table) => {
                let raw = RawTable::deserialize(table)
                    .map_err(|e| DependencyError::Shape(e.message().to_owned()))?;
                source_from_table(raw)?
            }
            other => {
                return Err(DependencyError::Shape(format!(
                    "expected a string or a table, found {}",
                    other.type_str()
                )))
            }
        };
        Ok(Self { source })
    }
}

fn source_from_table(raw: RawTable) -> Result<Source, DependencyError> {
    let selectors = [
        ("version", raw.version),
        ("tag", raw.tag),
        ("rev", raw.rev),
        ("branch", raw.branch),
    ];
    match (raw.git, raw.path) {
        (Some(url), None) => git_source(url, selectors),
        (None, Some(path)) => path_source(path, selectors),
        (Some(_), Some(_)) => Err(DependencyError::TwoSources),
        (None, None) => Err(DependencyError::NoSource),
    }
}

type NamedSelector = (&'static str, Option<String>);

fn git_source(url: String, selectors: [NamedSelector; 4]) -> Result<Source, DependencyError> {
    if !is_valid_git_url(&url) {
        return Err(DependencyError::BadUrl(url));
    }
    let chosen: Vec<(&'static str, String)> = selectors
        .into_iter()
        .filter_map(|(kind, v)| v.map(|v| (kind, v)))
        .collect();
    match chosen.as_slice() {
        [] => Err(DependencyError::NoSelector),
        [(kind, value)] => Ok(Source::Git {
            url,
            selector: selector(kind, value)?,
        }),
        many => {
            let kinds: Vec<&str> = many.iter().map(|(kind, _)| *kind).collect();
            Err(DependencyError::ManySelectors(kinds.join(", ")))
        }
    }
}

fn path_source(path: String, selectors: [NamedSelector; 4]) -> Result<Source, DependencyError> {
    if let Some((kind, _)) = selectors.into_iter().find(|(_, v)| v.is_some()) {
        return Err(DependencyError::SelectorOnPath(kind));
    }
    match path.is_empty() || path.contains('\0') {
        true => Err(DependencyError::BadPath(path)),
        false => Ok(Source::Path(PathBuf::from(path))),
    }
}

fn selector(kind: &'static str, value: &str) -> Result<Selector, DependencyError> {
    let bad_reference = || DependencyError::BadReference {
        kind,
        value: value.to_owned(),
    };
    match kind {
        "version" => VersionReq::parse(value)
            .map(Selector::Version)
            .map_err(|_| DependencyError::BadVersionReq(value.to_owned())),
        "tag" => is_valid_ref_name(value)
            .then(|| Selector::Tag(value.to_owned()))
            .ok_or_else(bad_reference),
        "branch" => is_valid_ref_name(value)
            .then(|| Selector::Branch(value.to_owned()))
            .ok_or_else(bad_reference),
        _ => is_valid_rev(value)
            .then(|| Selector::Rev(value.to_owned()))
            .ok_or_else(bad_reference),
    }
}

/// `host:owner/repo@range`.
fn parse_shorthand(text: &str) -> Result<Source, DependencyError> {
    let (repo, range) = text
        .split_once('@')
        .ok_or_else(|| DependencyError::BadShorthand(text.to_owned()))?;
    let url = shorthand_url(repo)?;
    let req =
        VersionReq::parse(range).map_err(|_| DependencyError::BadVersionReq(range.to_owned()))?;
    Ok(Source::Git {
        url,
        selector: Selector::Version(req),
    })
}

/// The URL for `host:owner/repo` (no range), for the hosts the shorthand knows.
pub fn shorthand_url(text: &str) -> Result<String, DependencyError> {
    let bad = || DependencyError::BadShorthand(text.to_owned());
    let (host, repo) = text.split_once(':').ok_or_else(bad)?;
    let prefix = HOSTS
        .iter()
        .find(|(name, _)| *name == host)
        .map(|(_, prefix)| *prefix)
        .ok_or_else(|| DependencyError::UnknownHost(host.to_owned()))?;
    let mut parts = repo.split('/');
    let well_formed = matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(owner), Some(name), None) if valid_repo_segment(owner) && valid_repo_segment(name)
    );
    match well_formed {
        true => Ok(format!("{prefix}{repo}")),
        false => Err(bad()),
    }
}

impl Source {
    /// Parses `host:owner/repo@range`.
    pub fn from_shorthand(text: &str) -> Result<Self, DependencyError> {
        parse_shorthand(text)
    }

    /// The `host:owner/repo@range` form of this source, when it has one: a git
    /// dependency on a known host selected by a version range.
    pub fn to_shorthand(&self) -> Option<String> {
        let Self::Git {
            url,
            selector: Selector::Version(requirement),
        } = self
        else {
            return None;
        };
        let (host, prefix) = HOSTS.iter().find(|(_, prefix)| url.starts_with(prefix))?;
        let repo = &url[prefix.len()..];
        let text = format!("{host}:{repo}");
        (shorthand_url(&text).as_deref() == Ok(url)).then(|| format!("{text}@{requirement}"))
    }
}

fn valid_repo_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with('.')
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn has_no_blank_or_control(text: &str) -> bool {
    text.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

/// https://..., ssh://... or user@host:path. Never starts with `-`, so a
/// value cannot be mistaken for an option by `git`.
pub fn is_valid_git_url(url: &str) -> bool {
    if !has_no_blank_or_control(url) {
        return false;
    }
    let with_scheme = URL_SCHEMES
        .iter()
        .any(|scheme| url.strip_prefix(scheme).is_some_and(|r| !r.is_empty()));
    let scp_like = url
        .split_once(':')
        .is_some_and(|(host, path)| host.contains('@') && !host.contains('/') && !path.is_empty());
    !url.starts_with('-') && (with_scheme || scp_like)
}

/// Whether `name` is an acceptable tag or branch name: non-empty, not starting
/// with `-`, without `..`, whitespace or control characters.
pub fn is_valid_ref_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.contains("..")
        && has_no_blank_or_control(name)
}

/// Whether `rev` is a commit id: 7 to 64 hex digits.
pub fn is_valid_rev(rev: &str) -> bool {
    (7..=64).contains(&rev.len()) && rev.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep(text: &str) -> Result<Dependency, DependencyError> {
        let table: toml::Table = toml::from_str(&format!("d = {text}")).unwrap();
        Dependency::from_toml(table["d"].clone())
    }

    fn code(text: &str) -> &'static str {
        dep(text).unwrap_err().code()
    }

    fn git(url: &str, selector: Selector) -> Source {
        Source::Git {
            url: url.into(),
            selector,
        }
    }

    #[test]
    fn each_selector_form_parses() {
        let url = "https://example.com/a/b";
        let cases = [
            (
                format!("{{ git = \"{url}\", version = \"^1.2\" }}"),
                Selector::Version("^1.2".parse().unwrap()),
            ),
            (
                format!("{{ git = \"{url}\", tag = \"v1.0\" }}"),
                Selector::Tag("v1.0".into()),
            ),
            (
                format!("{{ git = \"{url}\", branch = \"main\" }}"),
                Selector::Branch("main".into()),
            ),
            (
                format!("{{ git = \"{url}\", rev = \"0123abc\" }}"),
                Selector::Rev("0123abc".into()),
            ),
        ];
        for (text, selector) in cases {
            assert_eq!(dep(&text).unwrap().source, git(url, selector), "{text}");
        }
    }

    #[test]
    fn sources_and_selectors_print_readably() {
        let url = "https://h/x";
        let shown = |text: &str| dep(text).unwrap().source.to_string();
        assert_eq!(
            shown(&format!("{{ git = \"{url}\", version = \"^1.2\" }}")),
            "^1.2 from https://h/x"
        );
        assert_eq!(
            shown(&format!("{{ git = \"{url}\", tag = \"v1\" }}")),
            "tag v1 from https://h/x"
        );
        assert_eq!(
            shown(&format!("{{ git = \"{url}\", branch = \"main\" }}")),
            "branch main from https://h/x"
        );
        assert_eq!(
            shown(&format!("{{ git = \"{url}\", rev = \"0123abc\" }}")),
            "rev 0123abc from https://h/x"
        );
        assert_eq!(shown("{ path = \"../p\" }"), "path ../p");
    }

    #[test]
    fn accepted_git_urls() {
        for url in ["https://h/x", "ssh://git@h/x", "git@github.com:acme/x.git"] {
            assert!(
                dep(&format!("{{ git = \"{url}\", tag = \"t\" }}")).is_ok(),
                "{url}"
            );
        }
    }

    #[test]
    fn rejected_git_urls() {
        for url in [
            "http://h/x",
            "file:///x",
            "/local/x",
            "-oops",
            "-oProxyCommand=x@h:p",
            "https://",
            "ssh://",
            "https://h/a b",
            "git@h:",
            "h:x",
        ] {
            assert_eq!(
                code(&format!("{{ git = \"{url}\", tag = \"t\" }}")),
                "dependency-bad-url",
                "{url}"
            );
        }
    }

    #[test]
    fn shorthand_expands_known_hosts() {
        let expected = git(
            "https://github.com/acme/math",
            Selector::Version("^2".parse().unwrap()),
        );
        assert_eq!(dep("\"github:acme/math@^2\"").unwrap().source, expected);
        let gitlab = dep("\"gitlab:g/p.q@1\"").unwrap().source;
        assert_eq!(
            gitlab,
            git(
                "https://gitlab.com/g/p.q",
                Selector::Version("1".parse().unwrap())
            )
        );
        assert!(dep("\"codeberg:a/b@~1.1\"").is_ok());
    }

    #[test]
    fn shorthand_urls_and_the_shorthand_form_agree() {
        assert_eq!(
            shorthand_url("github:acme/math").unwrap(),
            "https://github.com/acme/math"
        );
        assert_eq!(
            shorthand_url("gitlab:g/p").unwrap(),
            "https://gitlab.com/g/p"
        );
        for text in ["acme/math", "github:acme", "github:a/b/c", "bitbucket:a/b"] {
            assert!(shorthand_url(text).is_err(), "{text}");
        }
        for text in [
            "github:acme/math@^1.2",
            "gitlab:g/p.q@>=1, <3",
            "codeberg:a/b@~1.1.0",
        ] {
            let source = Source::from_shorthand(text).unwrap();
            assert_eq!(source.to_shorthand().as_deref(), Some(text), "{text}");
        }
    }

    #[test]
    fn only_known_hosts_with_version_ranges_have_a_shorthand() {
        let table = |text: &str| dep(text).unwrap().source;
        assert_eq!(
            table("{ git = \"https://example.com/a/b\", version = \"1\" }").to_shorthand(),
            None
        );
        assert_eq!(
            table("{ git = \"https://github.com/a/b\", tag = \"v1\" }").to_shorthand(),
            None
        );
        assert_eq!(table("{ path = \"p\" }").to_shorthand(), None);
        assert_eq!(
            table("{ git = \"https://github.com/a/b/c\", version = \"1\" }").to_shorthand(),
            None
        );
        assert_eq!(
            table("{ git = \"https://github.com/a/b\", version = \"1\" }")
                .to_shorthand()
                .as_deref(),
            Some("github:a/b@^1")
        );
    }

    #[test]
    fn bad_shorthands() {
        let cases = [
            ("\"github:acme/math\"", "dependency-bad-shorthand"),
            ("\"acme/math@^1\"", "dependency-bad-shorthand"),
            ("\"github:acme@^1\"", "dependency-bad-shorthand"),
            ("\"github:a/b/c@^1\"", "dependency-bad-shorthand"),
            ("\"github:.a/b@^1\"", "dependency-bad-shorthand"),
            ("\"github:a//b@^1\"", "dependency-bad-shorthand"),
            ("\"bitbucket:a/b@^1\"", "dependency-unknown-host"),
            ("\"github:a/b@not-a-range\"", "dependency-bad-version"),
        ];
        for (text, expected) in cases {
            assert_eq!(code(text), expected, "{text}");
        }
    }

    #[test]
    fn path_dependencies() {
        assert_eq!(
            dep("{ path = \"../local\" }").unwrap().source,
            Source::Path("../local".into())
        );
        assert_eq!(code("{ path = \"\" }"), "dependency-bad-path");
        assert_eq!(
            code("{ path = \"x\", tag = \"v1\" }"),
            "dependency-selector-on-path"
        );
    }

    #[test]
    fn source_and_selector_rules() {
        let cases = [
            ("{ tag = \"v1\" }", "dependency-no-source"),
            (
                "{ git = \"https://h/x\", path = \"p\", tag = \"t\" }",
                "dependency-two-sources",
            ),
            ("{ git = \"https://h/x\" }", "dependency-no-selector"),
            (
                "{ git = \"https://h/x\", tag = \"a\", branch = \"b\" }",
                "dependency-many-selectors",
            ),
            (
                "{ git = \"https://h/x\", version = \"nope\" }",
                "dependency-bad-version",
            ),
            (
                "{ git = \"https://h/x\", rev = \"xyz\" }",
                "dependency-bad-reference",
            ),
            (
                "{ git = \"https://h/x\", rev = \"abc12\" }",
                "dependency-bad-reference",
            ),
            (
                "{ git = \"https://h/x\", tag = \"-x\" }",
                "dependency-bad-reference",
            ),
            (
                "{ git = \"https://h/x\", branch = \"a..b\" }",
                "dependency-bad-reference",
            ),
            (
                "{ git = \"https://h/x\", tag = \"a b\" }",
                "dependency-bad-reference",
            ),
            (
                "{ git = \"https://h/x\", tag = \"\" }",
                "dependency-bad-reference",
            ),
            (
                "{ git = \"https://h/x\", tag = \"t\", extra = 1 }",
                "invalid-dependency",
            ),
            ("{ git = 5, tag = \"t\" }", "invalid-dependency"),
            ("5", "invalid-dependency"),
            ("[\"a\"]", "invalid-dependency"),
        ];
        for (text, expected) in cases {
            assert_eq!(code(text), expected, "{text}");
        }
    }

    #[test]
    fn error_messages_name_the_problem() {
        let message = dep("{ git = \"https://h/x\", tag = \"a\", branch = \"b\" }")
            .unwrap_err()
            .to_string();
        assert!(message.contains("tag, branch"), "{message}");
    }
}
