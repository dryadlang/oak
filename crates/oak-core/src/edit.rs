//! Editing `oak.toml` without disturbing it: comments, order and spacing of
//! everything that is not changed stay as the user wrote them.

use oak_spec::{Manifest, ManifestError, PackageName, Selector, Source};
use toml_edit::{DocumentMut, InlineTable, Item, Table, Value};

/// Why a manifest could not be edited.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// The file is not valid TOML.
    #[error("oak.toml is not valid TOML: {0}")]
    Syntax(String),
    /// The name is not one of the project's dependencies.
    #[error("{0} is not a dependency of this project")]
    NotADependency(PackageName),
    /// `[dependencies]` is not a table.
    #[error("`dependencies` in oak.toml is not a table")]
    DependenciesNotATable,
    /// The result would not be a valid manifest.
    #[error("that change would make oak.toml invalid: {0}")]
    Invalid(ManifestError),
}

fn parse(text: &str) -> Result<DocumentMut, EditError> {
    text.parse()
        .map_err(|error: toml_edit::TomlError| EditError::Syntax(error.message().to_owned()))
}

/// The key and text of a selector, as written in a dependency table.
fn selector_entry(selector: &Selector) -> (&'static str, String) {
    match selector {
        Selector::Version(requirement) => ("version", requirement.to_string()),
        Selector::Tag(tag) => ("tag", tag.clone()),
        Selector::Branch(branch) => ("branch", branch.clone()),
        Selector::Rev(rev) => ("rev", rev.clone()),
    }
}

/// How a dependency is written: the shorthand string when there is one,
/// otherwise an inline table.
fn dependency_value(source: &Source) -> Value {
    if let Some(shorthand) = source.to_shorthand() {
        return Value::from(shorthand);
    }
    let mut table = InlineTable::new();
    match source {
        Source::Git { url, selector } => {
            table.insert("git", Value::from(url.as_str()));
            let (key, value) = selector_entry(selector);
            table.insert(key, Value::from(value));
        }
        Source::Path(path) => {
            table.insert("path", Value::from(path.to_string_lossy().as_ref()));
        }
    }
    Value::InlineTable(table)
}

/// Checks that an edited manifest is still valid before it is handed back.
fn checked(document: &DocumentMut) -> Result<String, EditError> {
    let text = document.to_string();
    Manifest::parse(&text).map_err(EditError::Invalid)?;
    Ok(text)
}

fn dependencies_table(document: &mut DocumentMut) -> Result<&mut Table, EditError> {
    let entry = document.entry("dependencies").or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(false);
        Item::Table(table)
    });
    entry.as_table_mut().ok_or(EditError::DependenciesNotATable)
}

/// Adds (or replaces) a dependency. Returns the new text and whether an
/// existing entry was replaced.
pub fn add_dependency(
    text: &str,
    name: &PackageName,
    source: &Source,
) -> Result<(String, bool), EditError> {
    let mut document = parse(text)?;
    let table = dependencies_table(&mut document)?;
    let key = name.to_string();
    let mut value = dependency_value(source);
    let replaced = match table.get_mut(&key) {
        Some(item) => {
            // Replace the value in place: the key's comments and the spacing
            // and trailing comment of the line stay.
            if let Some(previous) = item.as_value() {
                *value.decor_mut() = previous.decor().clone();
            }
            *item = Item::Value(value);
            true
        }
        None => {
            table.insert(&key, Item::Value(value));
            false
        }
    };
    Ok((checked(&document)?, replaced))
}

/// Removes a dependency.
pub fn remove_dependency(text: &str, name: &PackageName) -> Result<String, EditError> {
    let mut document = parse(text)?;
    let removed = document
        .get_mut("dependencies")
        .and_then(Item::as_table_like_mut)
        .and_then(|table| table.remove(&name.to_string()));
    match removed {
        Some(_) => checked(&document),
        None => Err(EditError::NotADependency(name.clone())),
    }
}

/// The text of a new manifest.
pub fn new_manifest(name: &PackageName) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\ntype = \"library\"\n\n[dependencies]\n"
    )
}

/// A package name for a project in a directory called `directory`: lowercase,
/// letters and digits kept, anything else becomes `-`, and it has to start with
/// a letter or digit. Falls back to `app`.
pub fn default_package_name(directory: &str) -> PackageName {
    let mapped: String = directory
        .to_ascii_lowercase()
        .chars()
        .map(
            |c| match c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
                true => c,
                false => '-',
            },
        )
        .collect();
    let trimmed: String = mapped
        .trim_start_matches(['-', '_'])
        .chars()
        .take(oak_spec::name::MAX_SEGMENT_LEN)
        .collect();
    let trimmed = trimmed.trim_end_matches('-');
    trimmed
        .parse()
        .unwrap_or_else(|_| "app".parse().expect("`app` is a valid package name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "\
# My app
[package]
name = \"app\"
version = \"0.1.0\"   # bump me

[dependencies]
# the maths
\"@acme/math\" = \"github:acme/math@^1\"   # pinned to 1.x
local = { path = \"../local\" }
";

    fn name(text: &str) -> PackageName {
        text.parse().unwrap()
    }

    fn git(url: &str, range: &str) -> Source {
        Source::Git {
            url: url.to_owned(),
            selector: Selector::Version(range.parse().unwrap()),
        }
    }

    #[test]
    fn adding_keeps_everything_else_exactly_as_written() {
        let source = git("https://github.com/acme/geom", "^0.3");
        let (text, replaced) = add_dependency(MANIFEST, &name("@acme/geom"), &source).unwrap();
        assert!(!replaced);
        assert!(text.starts_with(MANIFEST), "{text}");
        assert!(
            text.ends_with("\"@acme/geom\" = \"github:acme/geom@^0.3\"\n"),
            "{text}"
        );
    }

    #[test]
    fn a_dependency_with_no_shorthand_is_an_inline_table() {
        let cases = [
            (
                git("https://example.com/a/b", "^1.2"),
                "x = { git = \"https://example.com/a/b\", version = \"^1.2\" }",
            ),
            (
                Source::Git {
                    url: "https://github.com/a/b".into(),
                    selector: Selector::Tag("v1".into()),
                },
                "x = { git = \"https://github.com/a/b\", tag = \"v1\" }",
            ),
            (
                Source::Git {
                    url: "https://github.com/a/b".into(),
                    selector: Selector::Branch("main".into()),
                },
                "x = { git = \"https://github.com/a/b\", branch = \"main\" }",
            ),
            (
                Source::Git {
                    url: "https://github.com/a/b".into(),
                    selector: Selector::Rev("0123abc".into()),
                },
                "x = { git = \"https://github.com/a/b\", rev = \"0123abc\" }",
            ),
            (Source::Path("libs/x".into()), "x = { path = \"libs/x\" }"),
        ];
        for (source, expected) in cases {
            let (text, _) = add_dependency(MANIFEST, &name("x"), &source).unwrap();
            assert!(text.contains(expected), "{text}");
        }
    }

    #[test]
    fn replacing_keeps_the_spacing_and_the_comment() {
        let source = git("https://github.com/acme/math", "^2");
        let (text, replaced) = add_dependency(MANIFEST, &name("@acme/math"), &source).unwrap();
        assert!(replaced);
        assert!(
            text.contains("\"@acme/math\" = \"github:acme/math@^2\"   # pinned to 1.x\n"),
            "{text}"
        );
        assert!(text.contains("# the maths\n") && text.contains("# bump me"));
        assert_eq!(text.matches("@acme/math").count(), 1);
    }

    #[test]
    fn the_dependencies_table_is_created_when_missing() {
        let bare = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";
        let (text, replaced) =
            add_dependency(bare, &name("a"), &Source::Path("../a".into())).unwrap();
        assert!(!replaced);
        assert!(
            text.contains("[dependencies]\na = { path = \"../a\" }"),
            "{text}"
        );
        assert!(Manifest::parse(&text).is_ok());
    }

    #[test]
    fn removing_deletes_only_that_entry() {
        let text = remove_dependency(MANIFEST, &name("@acme/math")).unwrap();
        assert!(
            !text.contains("@acme/math") || text.contains("# pinned"),
            "{text}"
        );
        assert!(text.contains("local = { path = \"../local\" }"));
        assert!(text.contains("# My app") && text.contains("# bump me"));
        assert_eq!(Manifest::parse(&text).unwrap().dependencies.len(), 1);
        let none = remove_dependency(&text, &name("local")).unwrap();
        assert!(Manifest::parse(&none).unwrap().dependencies.is_empty());
    }

    #[test]
    fn removing_what_is_not_there_is_an_error() {
        assert_eq!(
            remove_dependency(MANIFEST, &name("ghost")),
            Err(EditError::NotADependency(name("ghost")))
        );
        let bare = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";
        assert!(matches!(
            remove_dependency(bare, &name("a")),
            Err(EditError::NotADependency(_))
        ));
    }

    #[test]
    fn edits_that_would_break_the_manifest_are_refused() {
        let own = add_dependency(MANIFEST, &name("app"), &Source::Path("../app".into()));
        assert!(matches!(own, Err(EditError::Invalid(_))), "{own:?}");
        assert!(matches!(
            add_dependency("not toml [", &name("a"), &Source::Path("a".into())),
            Err(EditError::Syntax(_))
        ));
        assert!(matches!(
            remove_dependency("not toml [", &name("a")),
            Err(EditError::Syntax(_))
        ));
        let wrong = "[package]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = 3\n";
        assert!(matches!(
            add_dependency(wrong, &name("a"), &Source::Path("a".into())),
            Err(EditError::DependenciesNotATable) | Err(EditError::Invalid(_))
        ));
    }

    #[test]
    fn a_new_manifest_is_valid() {
        let text = new_manifest(&name("@acme/tool"));
        let manifest = Manifest::parse(&text).unwrap();
        assert_eq!(manifest.package.name.to_string(), "@acme/tool");
        assert!(manifest.dependencies.is_empty());
    }

    #[test]
    fn project_names_come_from_the_directory() {
        let cases = [
            ("my-project", "my-project"),
            ("My Project", "my-project"),
            ("  spaced  ", "spaced"),
            ("--odd--", "odd"),
            ("café", "caf"),
            ("2fast", "2fast"),
            ("snake_case", "snake_case"),
            ("", "app"),
            ("***", "app"),
        ];
        for (directory, expected) in cases {
            assert_eq!(
                default_package_name(directory).to_string(),
                expected,
                "{directory:?}"
            );
        }
        let long = "a".repeat(100);
        assert_eq!(default_package_name(&long).to_string().len(), 64);
    }
}
