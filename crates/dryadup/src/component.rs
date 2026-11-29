//! The tools `dryadup` installs.

use std::fmt;

/// A tool with versions of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Component {
    /// The Dryad language runtime.
    Dryad,
    /// The Dryad package manager.
    Oak,
    /// This program.
    Dryadup,
}

/// What is known about a [`Component`].
#[derive(Debug, PartialEq, Eq)]
pub struct Spec {
    /// The name users type.
    pub name: &'static str,
    /// The GitHub repository whose releases carry it, as `owner/repo`.
    pub repository: &'static str,
    /// The executable, without `.exe`.
    pub binary: &'static str,
    /// One line for lists and menus.
    pub about: &'static str,
}

const SPECS: [(Component, Spec); 3] = [
    (
        Component::Dryad,
        Spec {
            name: "dryad",
            repository: "dryadlang/source",
            binary: "dryad",
            about: "the Dryad language",
        },
    ),
    (
        Component::Oak,
        Spec {
            name: "oak",
            repository: "dryadlang/oak",
            binary: "oak",
            about: "the package manager",
        },
    ),
    (
        Component::Dryadup,
        Spec {
            name: "dryadup",
            repository: "dryadlang/oak",
            binary: "dryadup",
            about: "this installer",
        },
    ),
];

impl Component {
    /// Every component, in the order they are shown.
    pub const ALL: [Self; 3] = [Self::Dryad, Self::Oak, Self::Dryadup];

    /// What `dryadup install` installs when no component is named.
    pub const DEFAULT: [Self; 2] = [Self::Dryad, Self::Oak];

    /// The component's description.
    pub fn spec(self) -> &'static Spec {
        &SPECS
            .iter()
            .find(|(component, _)| *component == self)
            .expect("every component has a spec")
            .1
    }

    /// The component called `name`.
    pub fn parse(name: &str) -> Option<Self> {
        SPECS
            .iter()
            .find(|(_, spec)| spec.name == name)
            .map(|(component, _)| *component)
    }

    /// The executable's file name on this platform.
    pub fn executable(self) -> String {
        format!("{}{}", self.spec().binary, std::env::consts::EXE_SUFFIX)
    }
}

impl fmt::Display for Component {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.spec().name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_unknown_names_are_none() {
        for component in Component::ALL {
            assert_eq!(Component::parse(&component.to_string()), Some(component));
        }
        assert_eq!(Component::parse("rustc"), None);
        assert_eq!(Component::parse(""), None);
        assert_eq!(Component::parse("Dryad"), None);
    }

    #[test]
    fn the_default_install_is_the_language_and_its_package_manager() {
        assert_eq!(Component::DEFAULT, [Component::Dryad, Component::Oak]);
    }

    #[test]
    fn executables_carry_the_platform_suffix() {
        let expected = format!("dryad{}", std::env::consts::EXE_SUFFIX);
        assert_eq!(Component::Dryad.executable(), expected);
    }

    #[test]
    fn oak_and_its_installer_ship_from_one_repository() {
        assert_eq!(
            Component::Oak.spec().repository,
            Component::Dryadup.spec().repository
        );
        assert_ne!(
            Component::Dryad.spec().repository,
            Component::Oak.spec().repository
        );
    }
}
