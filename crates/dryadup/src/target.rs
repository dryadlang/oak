//! The platforms releases are built for.

use crate::Error;

/// A platform, spelled the way release archives are named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target(&'static str);

/// `(operating system, architecture)` as Rust names them, and the release name.
const TARGETS: [(&str, &str, &str); 6] = [
    ("linux", "x86_64", "x86_64-linux"),
    ("linux", "aarch64", "aarch64-linux"),
    ("macos", "x86_64", "x86_64-macos"),
    ("macos", "aarch64", "aarch64-macos"),
    ("windows", "x86_64", "x86_64-windows"),
    ("windows", "aarch64", "aarch64-windows"),
];

impl Target {
    /// The platform `os` and `arch` name, if releases are built for it.
    pub fn from_parts(os: &str, arch: &str) -> Result<Self, Error> {
        TARGETS
            .iter()
            .find(|(o, a, _)| *o == os && *a == arch)
            .map(|(_, _, name)| Self(name))
            .ok_or_else(|| Error::UnsupportedPlatform(format!("{arch}-{os}")))
    }

    /// The platform this program runs on.
    pub fn current() -> Result<Self, Error> {
        Self::from_parts(std::env::consts::OS, std::env::consts::ARCH)
    }

    /// The name used in archive names.
    pub fn name(&self) -> &'static str {
        self.0
    }

    /// The archive format on this platform.
    pub fn archive_extension(&self) -> &'static str {
        match self.0.ends_with("windows") {
            true => "zip",
            false => "tar.gz",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_supported_platform_is_found_and_named() {
        for (os, arch, name) in TARGETS {
            assert_eq!(Target::from_parts(os, arch).unwrap().name(), name);
        }
    }

    #[test]
    fn other_platforms_are_refused_with_their_name() {
        for (os, arch) in [("freebsd", "x86_64"), ("linux", "riscv64"), ("", "")] {
            let error = Target::from_parts(os, arch).unwrap_err();
            assert!(matches!(error, Error::UnsupportedPlatform(_)), "{error}");
            assert!(error.to_string().contains(&format!("{arch}-{os}")));
        }
    }

    #[test]
    fn windows_ships_zips_and_the_rest_tarballs() {
        let ext = |os, arch| Target::from_parts(os, arch).unwrap().archive_extension();
        assert_eq!(ext("windows", "x86_64"), "zip");
        assert_eq!(ext("windows", "aarch64"), "zip");
        assert_eq!(ext("linux", "x86_64"), "tar.gz");
        assert_eq!(ext("macos", "aarch64"), "tar.gz");
    }

    #[test]
    fn this_machine_is_supported_when_tests_run() {
        assert!(Target::current().is_ok());
    }
}
