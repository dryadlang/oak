//! Turns [`Event`]s into lines and a status, with no I/O: the same code feeds
//! the live terminal view and the plain line-by-line output.

use oak_core::Event;

use super::Theme;

/// What to do with the status line after an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// Leave it as it is.
    Keep,
    /// Show this while it lasts. Not worth a line in plain output.
    Set(String),
    /// Remove it: the phase it described is over.
    Clear,
    /// Like [`Update::Set`], but plain output gets it as a line, so a log still
    /// says that this phase happened.
    Phase(String),
}

/// What an event asks the screen to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Lines to print, in order.
    pub lines: Vec<String>,
    /// The status line afterwards.
    pub status: Update,
}

/// Renders events with a [`Theme`].
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    theme: Theme,
}

impl Progress {
    /// A renderer using `theme`.
    pub const fn new(theme: Theme) -> Self {
        Self { theme }
    }

    fn line(self, line: String) -> Step {
        Step {
            lines: vec![line],
            status: Update::Keep,
        }
    }

    fn status(text: String) -> Step {
        Step {
            lines: Vec::new(),
            status: Update::Set(text),
        }
    }

    /// The lines and status for `event`. Without colour the lines are exactly
    /// the plain output documented in docs/install.md.
    pub fn handle(self, event: &Event) -> Step {
        let theme = self.theme;
        match event {
            Event::Resolving => Step {
                lines: Vec::new(),
                status: Update::Phase("Resolving dependencies".to_owned()),
            },
            Event::LookingUp { name } => Step {
                lines: Vec::new(),
                status: Update::Phase(format!("Looking up {name} in the registry")),
            },
            Event::Warning { message } => {
                self.line(format!("{} {message}", theme.error("warning:")))
            }
            Event::LockWritten => Step {
                lines: vec!["Wrote oak.lock".to_owned()],
                status: Update::Clear,
            },
            Event::Fetching {
                name,
                version,
                position,
                total,
            } => Self::status(format!("Fetching {name} {version} ({position}/{total})")),
            Event::Stored {
                name,
                version,
                cached: false,
            } => self.line(format!("  {} {name} {version}", theme.dim("fetched"))),
            Event::Stored { cached: true, .. } => Step {
                lines: Vec::new(),
                status: Update::Keep,
            },
            Event::Repaired { name } => {
                self.line(format!("  {} {name} in the store", theme.dim("repaired")))
            }
            Event::Linking => Self::status("Linking packages".to_owned()),
            Event::Linked { name, version } => {
                self.line(format!("  {} {name} {version}", theme.accent("+")))
            }
            Event::Removed { name } => self.line(format!("  {} {name}", theme.dim("-"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oak_spec::PackageName;

    fn name(text: &str) -> PackageName {
        text.parse().unwrap()
    }

    fn lines(event: &Event, theme: Theme) -> Vec<String> {
        Progress::new(theme).handle(event).lines
    }

    fn events() -> Vec<Event> {
        vec![
            Event::Resolving,
            Event::LockWritten,
            Event::Fetching {
                name: name("@a/b"),
                version: "1.2.0".parse().unwrap(),
                position: 2,
                total: 5,
            },
            Event::Stored {
                name: name("@a/b"),
                version: "1.2.0".parse().unwrap(),
                cached: false,
            },
            Event::Stored {
                name: name("a"),
                version: "1.0.0".parse().unwrap(),
                cached: true,
            },
            Event::Repaired { name: name("a") },
            Event::Linking,
            Event::Linked {
                name: name("a"),
                version: "1.0.0".parse().unwrap(),
            },
            Event::Removed { name: name("old") },
            Event::LookingUp { name: name("@a/b") },
            Event::Warning {
                message: "the registry is stale".into(),
            },
        ]
    }

    #[test]
    fn without_colour_the_lines_are_the_documented_plain_output() {
        let expected: [&[&str]; 11] = [
            &[],
            &["Wrote oak.lock"],
            &[],
            &["  fetched @a/b 1.2.0"],
            &[],
            &["  repaired a in the store"],
            &[],
            &["  + a 1.0.0"],
            &["  - old"],
            &[],
            &["warning: the registry is stale"],
        ];
        for (event, expected) in events().iter().zip(expected) {
            assert_eq!(lines(event, Theme::new(false)), expected, "{event:?}");
        }
    }

    #[test]
    fn with_colour_only_the_markers_are_painted() {
        let theme = Theme::new(true);
        let all = events();
        assert_eq!(
            lines(&all[3], theme),
            ["  \x1b[2mfetched\x1b[0m @a/b 1.2.0"]
        );
        assert_eq!(lines(&all[7], theme), ["  \x1b[36m+\x1b[0m a 1.0.0"]);
        assert_eq!(lines(&all[8], theme), ["  \x1b[2m-\x1b[0m old"]);
        assert_eq!(
            lines(&all[10], theme),
            ["\x1b[1;31mwarning:\x1b[0m the registry is stale"]
        );
        assert_eq!(
            lines(&all[5], theme),
            ["  \x1b[2mrepaired\x1b[0m a in the store"]
        );
    }

    #[test]
    fn long_running_phases_set_the_status_and_the_others_leave_it() {
        let progress = Progress::new(Theme::new(false));
        let all = events();
        let status = |event: &Event| progress.handle(event).status;
        assert_eq!(
            status(&all[0]),
            Update::Phase("Resolving dependencies".into())
        );
        assert_eq!(
            status(&all[2]),
            Update::Set("Fetching @a/b 1.2.0 (2/5)".into())
        );
        assert_eq!(status(&all[6]), Update::Set("Linking packages".into()));
        assert_eq!(status(&all[1]), Update::Clear);
        assert_eq!(
            status(&all[9]),
            Update::Phase("Looking up @a/b in the registry".into())
        );
        assert_eq!(status(&all[10]), Update::Keep);
        for index in [3, 4, 5, 7, 8] {
            assert_eq!(status(&all[index]), Update::Keep, "{:?}", all[index]);
        }
    }
}
