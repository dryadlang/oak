//! Package names: `@vendor/name` or a plain `name`.
//!
//! The Dryad module loader accepts both forms, so Oak does too. Each segment
//! is lowercase ASCII letters, digits, `-` and `_`, starts with a letter or
//! digit, and is at most [`MAX_SEGMENT_LEN`] bytes.

use std::fmt;
use std::str::FromStr;

/// Longest allowed segment (vendor or name).
pub const MAX_SEGMENT_LEN: usize = 64;

/// Why a package name was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    /// The name or one of its segments is empty.
    #[error("package name has an empty segment: {0:?}")]
    Empty(String),
    /// A segment is longer than [`MAX_SEGMENT_LEN`].
    #[error("package name segment is longer than {MAX_SEGMENT_LEN} bytes: {0:?}")]
    TooLong(String),
    /// A segment starts with something other than a lowercase letter or digit.
    #[error("package name segment must start with a lowercase letter or digit: {0:?}")]
    BadStart(String),
    /// A segment has a character outside `a-z 0-9 - _`.
    #[error("package name segment may only contain a-z, 0-9, '-' and '_': {0:?}")]
    BadCharacter(String),
    /// The name has a shape other than `name` or `@vendor/name`.
    #[error("package name must be `name` or `@vendor/name`: {0:?}")]
    BadShape(String),
}

/// A validated package name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PackageName {
    scope: Option<String>,
    name: String,
}

impl PackageName {
    /// The vendor, without the `@`.
    pub fn scope(&self) -> Option<&str> {
        self.scope.as_deref()
    }

    /// The part after the vendor.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The directory below `dryad_modules/` that holds the package:
    /// `@vendor/name` or `name`.
    pub fn install_path(&self) -> String {
        self.to_string()
    }
}

type SegmentCheck = fn(&str) -> Option<NameError>;

/// Checks run in order on every segment; the first failure is reported.
const SEGMENT_CHECKS: &[SegmentCheck] = &[
    |s| s.is_empty().then(|| NameError::Empty(s.to_owned())),
    |s| (s.len() > MAX_SEGMENT_LEN).then(|| NameError::TooLong(s.to_owned())),
    |s| {
        let first = s.bytes().next()?;
        (!(first.is_ascii_lowercase() || first.is_ascii_digit()))
            .then(|| NameError::BadStart(s.to_owned()))
    },
    |s| {
        let allowed =
            |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
        (!s.bytes().all(allowed)).then(|| NameError::BadCharacter(s.to_owned()))
    },
];

fn check_segment(segment: &str) -> Result<(), NameError> {
    match SEGMENT_CHECKS.iter().find_map(|check| check(segment)) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

impl FromStr for PackageName {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let (scope, name) = match text.strip_prefix('@') {
            Some(rest) => match rest.split_once('/') {
                Some((scope, name)) => (Some(scope), name),
                None => return Err(NameError::BadShape(text.to_owned())),
            },
            None => (None, text),
        };
        if name.contains('/') {
            return Err(NameError::BadShape(text.to_owned()));
        }
        for segment in scope.into_iter().chain([name]) {
            check_segment(segment)?;
        }
        Ok(Self {
            scope: scope.map(str::to_owned),
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.scope {
            Some(scope) => write!(f, "@{scope}/{}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<PackageName, NameError> {
        text.parse()
    }

    #[test]
    fn accepts_plain_and_scoped_names() {
        let plain = parse("geom").unwrap();
        assert_eq!((plain.scope(), plain.name()), (None, "geom"));
        let scoped = parse("@acme/geom-2d_v2").unwrap();
        assert_eq!(
            (scoped.scope(), scoped.name()),
            (Some("acme"), "geom-2d_v2")
        );
        assert_eq!(scoped.install_path(), "@acme/geom-2d_v2");
        assert_eq!(scoped.to_string(), "@acme/geom-2d_v2");
        assert_eq!(plain.to_string(), "geom");
    }

    #[test]
    fn rejects_each_kind_of_bad_name() {
        let long = "a".repeat(MAX_SEGMENT_LEN + 1);
        let cases: Vec<(String, NameError)> = vec![
            (String::new(), NameError::Empty(String::new())),
            ("@acme/".into(), NameError::Empty(String::new())),
            ("@/geom".into(), NameError::Empty(String::new())),
            (long.clone(), NameError::TooLong(long)),
            ("-geom".into(), NameError::BadStart("-geom".into())),
            ("Geom".into(), NameError::BadStart("Geom".into())),
            ("ge om".into(), NameError::BadCharacter("ge om".into())),
            ("ge.om".into(), NameError::BadCharacter("ge.om".into())),
            ("@acme".into(), NameError::BadShape("@acme".into())),
            ("a/b".into(), NameError::BadShape("a/b".into())),
            ("@a/b/c".into(), NameError::BadShape("@a/b/c".into())),
        ];
        for (text, expected) in cases {
            assert_eq!(parse(&text), Err(expected), "input {text:?}");
        }
    }

    #[test]
    fn the_longest_segment_is_accepted() {
        assert!(parse(&"a".repeat(MAX_SEGMENT_LEN)).is_ok());
    }

    #[test]
    fn names_order_by_scope_then_name() {
        let mut names: Vec<PackageName> = ["b", "@z/a", "@a/z", "a"]
            .iter()
            .map(|n| parse(n).unwrap())
            .collect();
        names.sort();
        let sorted: Vec<String> = names.iter().map(ToString::to_string).collect();
        assert_eq!(sorted, ["a", "b", "@a/z", "@z/a"]);
    }
}
