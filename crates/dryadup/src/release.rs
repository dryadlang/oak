//! Releases: which versions exist and which archives they carry.

use semver::Version;
use serde::Deserialize;

use crate::{Component, Target};

/// The checksum file every release carries.
pub const CHECKSUMS_ASSET: &str = "SHA256SUMS";

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// The file name.
    pub name: String,
    /// Where to download it.
    pub url: String,
}

/// A published version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The version (the tag without its `v`).
    pub version: Version,
    /// The files attached to it.
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

/// Reads a list of releases in the shape of GitHub's API. Drafts and tags that
/// are not versions are ignored; the result is newest first.
pub fn parse_releases(json: &str) -> Result<Vec<Release>, serde_json::Error> {
    let raw: Vec<RawRelease> = serde_json::from_str(json)?;
    let mut releases: Vec<Release> = raw
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            let assets = release
                .assets
                .into_iter()
                .map(|asset| Asset {
                    name: asset.name,
                    url: asset.browser_download_url,
                })
                .collect();
            Some(Release { version, assets })
        })
        .collect();
    releases.sort_by(|a, b| b.version.cmp(&a.version));
    Ok(releases)
}

impl Release {
    /// The name of `component`'s archive for `target`.
    pub fn archive_name(&self, component: Component, target: &Target) -> String {
        format!(
            "{}-{}-{}.{}",
            component.spec().binary,
            self.version,
            target.name(),
            target.archive_extension()
        )
    }

    /// The asset called `name`.
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// The archive of `component` for `target`, if this release has one.
    pub fn archive(&self, component: Component, target: &Target) -> Option<&Asset> {
        self.asset(&self.archive_name(component, target))
    }

    /// Whether this is a pre-release (`1.0.0-rc.1`).
    pub fn is_prerelease(&self) -> bool {
        !self.version.pre.is_empty()
    }
}

/// Which version is wanted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// The newest version (stable ones, unless pre-releases are allowed).
    Latest,
    /// This version.
    Exact(Version),
}

impl Selector {
    /// `latest`, `1.2.3` or `v1.2.3`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "latest" => Some(Self::Latest),
            other => Version::parse(other.strip_prefix('v').unwrap_or(other))
                .ok()
                .map(Self::Exact),
        }
    }
}

/// The release `selector` names among those that have an archive for
/// `component` on `target`. A tool is available where it has an archive: a
/// release without one for this platform does not exist as far as this machine
/// is concerned.
pub fn pick<'a>(
    releases: &'a [Release],
    component: Component,
    target: &Target,
    selector: &Selector,
    allow_prerelease: bool,
) -> Option<&'a Release> {
    let mut candidates = releases
        .iter()
        .filter(|release| release.archive(component, target).is_some());
    match selector {
        Selector::Exact(version) => candidates.find(|release| &release.version == version),
        Selector::Latest => candidates.find(|release| allow_prerelease || !release.is_prerelease()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target::from_parts("linux", "x86_64").unwrap()
    }

    fn release(version: &str, assets: &[&str]) -> Release {
        Release {
            version: version.parse().unwrap(),
            assets: assets
                .iter()
                .map(|name| Asset {
                    name: (*name).to_owned(),
                    url: format!("https://example.test/{name}"),
                })
                .collect(),
        }
    }

    #[test]
    fn github_json_becomes_releases_newest_first_without_drafts_or_odd_tags() {
        let json = r#"[
            {"tag_name":"v1.2.0","assets":[{"name":"a","browser_download_url":"https://x/a"}]},
            {"tag_name":"v1.10.0","draft":false},
            {"tag_name":"v2.0.0","draft":true},
            {"tag_name":"nightly"},
            {"tag_name":"v1.x"},
            {"tag_name":"1.3.0"},
            {"tag_name":"v1.10.0-rc.1"}
        ]"#;
        let releases = parse_releases(json).unwrap();
        let versions: Vec<String> = releases.iter().map(|r| r.version.to_string()).collect();
        assert_eq!(versions, ["1.10.0", "1.10.0-rc.1", "1.2.0"]);
        assert_eq!(releases[2].assets[0].url, "https://x/a");
        assert!(parse_releases("{}").is_err());
        assert!(parse_releases("[]").unwrap().is_empty());
    }

    #[test]
    fn archives_are_named_by_tool_version_and_platform() {
        let release = release("0.2.0", &["oak-0.2.0-x86_64-linux.tar.gz"]);
        assert_eq!(
            release.archive_name(Component::Oak, &target()),
            "oak-0.2.0-x86_64-linux.tar.gz"
        );
        assert!(release.archive(Component::Oak, &target()).is_some());
        assert!(release.archive(Component::Dryad, &target()).is_none());
        let windows = Target::from_parts("windows", "x86_64").unwrap();
        assert_eq!(
            release.archive_name(Component::Oak, &windows),
            "oak-0.2.0-x86_64-windows.zip"
        );
        assert!(release.asset(CHECKSUMS_ASSET).is_none());
    }

    #[test]
    fn selectors_read_latest_and_versions_with_or_without_v() {
        assert_eq!(Selector::parse("latest"), Some(Selector::Latest));
        assert_eq!(
            Selector::parse("1.2.3"),
            Some(Selector::Exact("1.2.3".parse().unwrap()))
        );
        assert_eq!(
            Selector::parse("v1.2.3"),
            Some(Selector::Exact("1.2.3".parse().unwrap()))
        );
        assert_eq!(
            Selector::parse("v1.2.3-rc.1"),
            Some(Selector::Exact("1.2.3-rc.1".parse().unwrap()))
        );
        for bad in ["", "1.2", "stable", "vv1.2.3", "^1"] {
            assert_eq!(Selector::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn latest_skips_prereleases_and_releases_without_an_archive_for_the_platform() {
        let archive = |v: &str| format!("dryad-{v}-x86_64-linux.tar.gz");
        let releases = vec![
            release("3.0.0", &["dryad-3.0.0-x86_64-macos.tar.gz"]),
            release("2.1.0-rc.1", &[&archive("2.1.0-rc.1")]),
            release("2.0.0", &[&archive("2.0.0")]),
            release("1.0.0", &[&archive("1.0.0")]),
        ];
        let pick_with = |selector, pre| {
            pick(&releases, Component::Dryad, &target(), &selector, pre)
                .map(|r| r.version.to_string())
        };
        assert_eq!(pick_with(Selector::Latest, false).as_deref(), Some("2.0.0"));
        assert_eq!(
            pick_with(Selector::Latest, true).as_deref(),
            Some("2.1.0-rc.1")
        );
        let exact = |v: &str| Selector::Exact(v.parse().unwrap());
        assert_eq!(pick_with(exact("1.0.0"), false).as_deref(), Some("1.0.0"));
        assert_eq!(
            pick_with(exact("2.1.0-rc.1"), false).as_deref(),
            Some("2.1.0-rc.1")
        );
        assert_eq!(
            pick_with(exact("3.0.0"), false),
            None,
            "no archive for this platform"
        );
        assert_eq!(pick_with(exact("9.9.9"), false), None);
        assert_eq!(
            pick(&[], Component::Dryad, &target(), &Selector::Latest, true),
            None
        );
    }
}
