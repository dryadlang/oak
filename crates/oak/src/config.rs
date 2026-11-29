//! User configuration: which registry to look package names up in.
//!
//! The registry is chosen by, in order: `oak add --registry URL`, the
//! `OAK_REGISTRY` environment variable, and `registry = "URL"` in
//! `config.toml` in the Oak home (`OAK_HOME`, or `~/.oak`). An empty value
//! counts as not set. Installing never uses it.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::Deserialize;

/// Where the registry setting came from, for error messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    /// `--registry`.
    Flag,
    /// `OAK_REGISTRY`.
    Environment,
    /// `config.toml`.
    File,
}

impl Setting {
    /// How to name it to the user.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Flag => "--registry",
            Self::Environment => "OAK_REGISTRY",
            Self::File => "registry in config.toml",
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    registry: Option<String>,
}

/// The contents of `config.toml`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// The registry, if the file sets one.
    pub registry: Option<String>,
}

/// Why the configuration could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file exists but cannot be read.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// Why.
        source: std::io::Error,
    },
    /// The file is not valid.
    #[error("{path}: {message}")]
    Invalid {
        /// The file.
        path: String,
        /// What is wrong.
        message: String,
    },
}

/// Reads `<home>/config.toml`. A missing file is an empty configuration.
pub fn load(home: &Path) -> Result<Config, ConfigError> {
    let path = home.join("config.toml");
    let shown = path.display().to_string();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Config::default()),
        Err(source) => {
            return Err(ConfigError::Io {
                path: shown,
                source,
            })
        }
    };
    let raw: Raw = toml::from_str(&text).map_err(|error| ConfigError::Invalid {
        path: shown,
        message: match error.message() {
            "" => "not valid TOML".to_owned(),
            message => message.to_owned(),
        },
    })?;
    Ok(Config {
        registry: raw.registry,
    })
}

/// The registry to use and where that came from; `None` when none is set.
pub fn choose_registry(
    flag: Option<String>,
    environment: Option<String>,
    file: Option<String>,
) -> Option<(String, Setting)> {
    [
        (flag, Setting::Flag),
        (environment, Setting::Environment),
        (file, Setting::File),
    ]
    .into_iter()
    .find_map(|(value, setting)| {
        value
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .map(|value| (value, setting))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    #[test]
    fn the_flag_beats_the_environment_beats_the_file() {
        let cases = [
            (
                (some("f"), some("e"), some("c")),
                Some(("f", Setting::Flag)),
            ),
            (
                (None, some("e"), some("c")),
                Some(("e", Setting::Environment)),
            ),
            ((None, None, some("c")), Some(("c", Setting::File))),
            ((None, None, None), None),
            // Empty and blank values count as not set.
            (
                (some(""), some("  "), some("c")),
                Some(("c", Setting::File)),
            ),
            ((some("  f  "), None, None), Some(("f", Setting::Flag))),
            ((some(""), None, None), None),
        ];
        for ((flag, environment, file), expected) in cases {
            let expected = expected.map(|(value, setting)| (value.to_owned(), setting));
            assert_eq!(choose_registry(flag, environment, file), expected);
        }
    }

    #[test]
    fn settings_are_named_for_error_messages() {
        assert_eq!(Setting::Flag.label(), "--registry");
        assert_eq!(Setting::Environment.label(), "OAK_REGISTRY");
        assert_eq!(Setting::File.label(), "registry in config.toml");
    }

    #[test]
    fn the_file_is_optional_strict_and_read_from_the_home() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(load(home.path()).unwrap(), Config::default());
        let file = home.path().join("config.toml");
        fs::write(&file, "# mine\nregistry = \"https://example.test/r\"\n").unwrap();
        assert_eq!(
            load(home.path()).unwrap().registry.as_deref(),
            Some("https://example.test/r")
        );
        fs::write(&file, "").unwrap();
        assert_eq!(load(home.path()).unwrap(), Config::default());
        for (text, message) in [
            ("registry = 5", "invalid type"),
            ("registryy = \"x\"", "unknown field"),
            ("registry = ", "not valid TOML"),
        ] {
            fs::write(&file, text).unwrap();
            let error = load(home.path()).unwrap_err().to_string();
            assert!(
                error.contains("config.toml") && error.contains(message),
                "{text}: {error}"
            );
        }
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert!(matches!(load(home.path()), Err(ConfigError::Io { .. })));
    }
}
