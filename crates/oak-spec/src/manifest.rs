//! `oak.toml`: the package and its dependencies.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use semver::{Version, VersionReq};
use serde::Deserialize;

use crate::dependency::Dependency;
use crate::error::{DependencyError, ManifestError};
use crate::name::PackageName;

/// What a package is. Only libraries can be installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageKind {
    /// Importable modules for other Dryad projects.
    Library,
}

/// The `[package]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// `@vendor/name` or `name`.
    pub name: PackageName,
    /// The package's own version.
    pub version: Version,
    /// Always [`PackageKind::Library`] for now.
    pub kind: PackageKind,
    /// Main module, relative to the package root.
    pub entry: Option<String>,
    /// Dryad versions the package supports.
    pub dryad: Option<VersionReq>,
    /// One line about the package.
    pub description: Option<String>,
    /// An SPDX license expression.
    pub license: Option<String>,
}

/// A validated `oak.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The `[package]` table.
    pub package: Package,
    /// `[dependencies]`, ordered by name.
    pub dependencies: BTreeMap<PackageName, Dependency>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    package: RawPackage,
    #[serde(default)]
    dependencies: BTreeMap<String, toml::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPackage {
    name: String,
    version: String,
    #[serde(rename = "type", default = "default_kind")]
    kind: String,
    entry: Option<String>,
    dryad: Option<String>,
    description: Option<String>,
    license: Option<String>,
}

fn default_kind() -> String {
    "library".to_owned()
}

impl Manifest {
    /// Parses and validates the text of an `oak.toml`.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let raw: RawManifest =
            toml::from_str(text).map_err(|e| ManifestError::Syntax(e.message().to_owned()))?;
        let package = Package::from_raw(raw.package)?;
        let dependencies = dependencies_from_raw(raw.dependencies, &package.name)?;
        Ok(Self {
            package,
            dependencies,
        })
    }
}

impl Package {
    fn from_raw(raw: RawPackage) -> Result<Self, ManifestError> {
        let name = raw.name.parse().map_err(ManifestError::InvalidName)?;
        let version =
            Version::parse(&raw.version).map_err(|_| ManifestError::InvalidVersion(raw.version))?;
        let kind = kind_from(&raw.kind)?;
        let dryad = raw
            .dryad
            .map(|text| {
                VersionReq::parse(&text).map_err(|_| ManifestError::InvalidDryadRequirement(text))
            })
            .transpose()?;
        let entry = raw
            .entry
            .map(|path| {
                if valid_entry(&path) {
                    Ok(path)
                } else {
                    Err(ManifestError::InvalidEntry(path))
                }
            })
            .transpose()?;
        Ok(Self {
            name,
            version,
            kind,
            entry,
            dryad,
            description: raw.description,
            license: raw.license,
        })
    }
}

fn kind_from(text: &str) -> Result<PackageKind, ManifestError> {
    match text {
        "library" => Ok(PackageKind::Library),
        other => Err(ManifestError::UnsupportedType(other.to_owned())),
    }
}

/// A non-empty relative path made only of normal components.
fn valid_entry(path: &str) -> bool {
    let path = Path::new(path);
    path.components().next().is_some()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

fn dependencies_from_raw(
    raw: BTreeMap<String, toml::Value>,
    own_name: &PackageName,
) -> Result<BTreeMap<PackageName, Dependency>, ManifestError> {
    let mut dependencies = BTreeMap::new();
    for (key, value) in raw {
        let in_dependency = |error| ManifestError::Dependency {
            name: key.clone(),
            error,
        };
        let name: PackageName = key
            .parse()
            .map_err(|e| in_dependency(DependencyError::Name(e)))?;
        if &name == own_name {
            return Err(ManifestError::SelfDependency(key));
        }
        let dependency = Dependency::from_toml(value).map_err(in_dependency)?;
        dependencies.insert(name, dependency);
    }
    Ok(dependencies)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dependency::{Selector, Source};

    const MINIMAL: &str = "[package]\nname = \"@acme/geom\"\nversion = \"1.2.0\"\n";

    fn code(text: &str) -> &'static str {
        Manifest::parse(text).unwrap_err().code()
    }

    #[test]
    fn a_minimal_manifest_defaults_to_a_library() {
        let manifest = Manifest::parse(MINIMAL).unwrap();
        assert_eq!(manifest.package.name.to_string(), "@acme/geom");
        assert_eq!(manifest.package.version, Version::new(1, 2, 0));
        assert_eq!(manifest.package.kind, PackageKind::Library);
        assert!(manifest.dependencies.is_empty());
    }

    #[test]
    fn a_full_manifest() {
        let text = format!(
            "{MINIMAL}type = \"library\"\nentry = \"src/geom.dyd\"\ndryad = \">=2.0\"\n\
             description = \"2D geometry\"\nlicense = \"MIT\"\n\
             [dependencies]\n\
             \"@acme/math\" = {{ git = \"https://github.com/acme/math\", version = \"^1.0\" }}\n\
             \"@acme/short\" = \"github:acme/short@^2\"\n\
             local = {{ path = \"../local\" }}\n"
        );
        let manifest = Manifest::parse(&text).unwrap();
        let package = &manifest.package;
        assert_eq!(package.entry.as_deref(), Some("src/geom.dyd"));
        assert_eq!(package.dryad, Some(VersionReq::parse(">=2.0").unwrap()));
        assert_eq!(package.description.as_deref(), Some("2D geometry"));
        assert_eq!(package.license.as_deref(), Some("MIT"));
        let names: Vec<String> = manifest
            .dependencies
            .keys()
            .map(ToString::to_string)
            .collect();
        assert_eq!(names, ["local", "@acme/math", "@acme/short"]);
        let math = &manifest.dependencies[&"@acme/math".parse().unwrap()];
        assert_eq!(
            math.source,
            Source::Git {
                url: "https://github.com/acme/math".into(),
                selector: Selector::Version("^1.0".parse().unwrap())
            }
        );
    }

    #[test]
    fn package_errors() {
        let with = |fields: &str| format!("[package]\n{fields}");
        let cases = [
            ("not toml [", "syntax"),
            ("", "syntax"),
            ("[package]\nversion = \"1.0.0\"\n", "syntax"),
            (
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\nunknown = 1\n",
                "syntax",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[extra]\n",
                "syntax",
            ),
            (
                &with("name = \"Bad Name\"\nversion = \"1.0.0\"\n"),
                "invalid-name",
            ),
            (
                &with("name = \"a\"\nversion = \"1.0\"\n"),
                "invalid-version",
            ),
            (
                &with("name = \"a\"\nversion = \"1.0.0\"\ntype = \"application\"\n"),
                "unsupported-type",
            ),
            (
                &with("name = \"a\"\nversion = \"1.0.0\"\ndryad = \"soon\"\n"),
                "invalid-dryad-requirement",
            ),
            (
                &with("name = \"a\"\nversion = \"1.0.0\"\nentry = \"../x.dyd\"\n"),
                "invalid-entry",
            ),
            (
                &with("name = \"a\"\nversion = \"1.0.0\"\nentry = \"/abs.dyd\"\n"),
                "invalid-entry",
            ),
            (
                &with("name = \"a\"\nversion = \"1.0.0\"\nentry = \"\"\n"),
                "invalid-entry",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(code(text), expected, "{text}");
        }
    }

    #[test]
    fn dependency_errors_carry_the_dependency_name() {
        let text = format!("{MINIMAL}[dependencies]\n\"@acme/x\" = {{ git = \"https://h/x\" }}\n");
        let error = Manifest::parse(&text).unwrap_err();
        assert_eq!(error.code(), "dependency-no-selector");
        assert!(error.to_string().contains("@acme/x"), "{error}");
    }

    #[test]
    fn dependency_name_and_self_dependency() {
        let bad_name = format!("{MINIMAL}[dependencies]\n\"Not Valid\" = \"github:a/b@1\"\n");
        assert_eq!(code(&bad_name), "invalid-dependency-name");
        let own = format!("{MINIMAL}[dependencies]\n\"@acme/geom\" = \"github:a/b@1\"\n");
        assert_eq!(code(&own), "self-dependency");
    }

    #[test]
    fn syntax_errors_say_what_is_wrong() {
        let message = Manifest::parse("[package]\nname = \"a\"\n")
            .unwrap_err()
            .to_string();
        assert!(message.contains("version"), "{message}");
    }
}
