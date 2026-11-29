//! Whether to use colour, and the one palette.

use clap::ValueEnum;

/// `--color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorChoice {
    /// Colour when writing to a terminal that is not `dumb`, unless `NO_COLOR`.
    Auto,
    /// Always.
    Always,
    /// Never.
    Never,
}

impl ColorChoice {
    /// Whether to colour output, given whether the stream is a terminal and the
    /// environment. `NO_COLOR` (any non-empty value) wins over `Auto` only:
    /// an explicit `--color always` is the user's decision.
    pub fn enabled(self, is_terminal: bool, env: &dyn Fn(&str) -> Option<String>) -> bool {
        let set = |name: &str| env(name).is_some_and(|value| !value.is_empty());
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Auto => is_terminal && !set("NO_COLOR") && env("TERM").as_deref() != Some("dumb"),
        }
    }
}

/// The palette: one accent, a dim tone for what is secondary, red for errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    enabled: bool,
}

const RESET: &str = "\x1b[0m";

impl Theme {
    /// A theme that emits escape codes only when `enabled`.
    pub const fn new(enabled: bool) -> Self {
        Self { enabled }
    }

    fn paint(self, code: &str, text: &str) -> String {
        match self.enabled {
            true => format!("\x1b[{code}m{text}{RESET}"),
            false => text.to_owned(),
        }
    }

    /// The accent colour (cyan).
    pub fn accent(self, text: &str) -> String {
        self.paint("36", text)
    }

    /// Secondary text.
    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }

    /// Errors.
    pub fn error(self, text: &str) -> String {
        self.paint("1;31", text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    /// Choice, stdout is a terminal, environment, whether colour is expected.
    type Case<'a> = (ColorChoice, bool, &'a [(&'a str, &'a str)], bool);

    #[test]
    fn colour_follows_the_choice_the_terminal_and_the_environment() {
        let xterm = [("TERM", "xterm-256color")];
        let cases: [Case; 10] = [
            (ColorChoice::Auto, true, &xterm, true),
            (ColorChoice::Auto, false, &xterm, false),
            (
                ColorChoice::Auto,
                true,
                &[("NO_COLOR", "1"), ("TERM", "xterm")],
                false,
            ),
            (
                ColorChoice::Auto,
                true,
                &[("NO_COLOR", ""), ("TERM", "xterm")],
                true,
            ),
            (ColorChoice::Auto, true, &[("TERM", "dumb")], false),
            (ColorChoice::Auto, true, &[], true),
            (ColorChoice::Always, false, &[("NO_COLOR", "1")], true),
            (ColorChoice::Always, true, &[("TERM", "dumb")], true),
            (ColorChoice::Never, true, &xterm, false),
            (ColorChoice::Never, false, &[], false),
        ];
        for (choice, terminal, vars, expected) in cases {
            assert_eq!(
                choice.enabled(terminal, &env(vars)),
                expected,
                "{choice:?} {terminal} {vars:?}"
            );
        }
    }

    #[test]
    fn a_disabled_theme_is_transparent_and_an_enabled_one_resets() {
        let off = Theme::new(false);
        let on = Theme::new(true);
        assert_eq!(off.accent("x"), "x");
        assert_eq!(off.dim("x"), "x");
        assert_eq!(off.error("x"), "x");
        assert_eq!(on.accent("x"), "\x1b[36mx\x1b[0m");
        assert_eq!(on.dim("x"), "\x1b[2mx\x1b[0m");
        assert_eq!(on.error("x"), "\x1b[1;31mx\x1b[0m");
    }
}
