//! The terminal interface: colour, a live status line, and the event renderer.
//!
//! Everything here is a view over [`oak_core::Event`]s. Output is plain text
//! unless the terminal can do more, and what the user sees without colour is
//! exactly what a pipe or a CI log gets.

mod color;
mod live;
mod progress;

use std::io::{IsTerminal, Write};

use oak_core::Event;

pub use color::{ColorChoice, Theme};
use live::{Live, Spinner};
use progress::{Progress, Update};

/// Width assumed when `COLUMNS` says nothing usable.
const DEFAULT_WIDTH: usize = 80;

/// How this run talks to the terminal.
#[derive(Debug, Clone, Copy)]
pub struct Output {
    out: Theme,
    err: Theme,
    live: bool,
    width: usize,
}

impl Output {
    /// Looks at the real standard streams and environment.
    pub fn detect(choice: ColorChoice) -> Self {
        Self::new(
            choice,
            std::io::stdout().is_terminal(),
            std::io::stderr().is_terminal(),
            &|name| std::env::var(name).ok(),
        )
    }

    /// Decides from what is known about the streams and the environment.
    pub fn new(
        choice: ColorChoice,
        stdout_is_terminal: bool,
        stderr_is_terminal: bool,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        Self {
            out: Theme::new(choice.enabled(stdout_is_terminal, env)),
            err: Theme::new(choice.enabled(stderr_is_terminal, env)),
            live: stdout_is_terminal && env("TERM").as_deref() != Some("dumb"),
            width: env("COLUMNS")
                .and_then(|columns| columns.parse().ok())
                .filter(|columns| *columns > 0)
                .unwrap_or(DEFAULT_WIDTH),
        }
    }

    /// The theme for standard output.
    pub const fn out(&self) -> Theme {
        self.out
    }

    /// The theme for standard error.
    pub const fn err(&self) -> Theme {
        self.err
    }

    /// Runs `work`, showing the events it reports on `out`: one line each, and
    /// on a live terminal a spinner status for what is going on right now.
    pub fn track<W, T>(&self, out: W, work: impl FnOnce(&mut dyn FnMut(Event)) -> T) -> T
    where
        W: Write + Send + 'static,
    {
        let progress = Progress::new(self.out);
        let theme = self.out;
        let live = Live::new(out, self.width, move |frame| theme.accent(frame));
        let spinner = self.live.then(|| Spinner::start(&live));
        let result = work(&mut |event| {
            let step = progress.handle(&event);
            match step.status {
                Update::Keep => {}
                Update::Set(text) if self.live => live.set_status(Some(text)),
                Update::Set(_) => {}
                Update::Clear => live.set_status(None),
                Update::Phase(text) if self.live => live.set_status(Some(text)),
                Update::Phase(text) => live.print(&text),
            }
            // After the status, so a line is never followed by a status that
            // the same event just retired.
            for line in &step.lines {
                live.print(line);
            }
        });
        drop(spinner);
        live.finish();
        result
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    /// A writer whose contents can be read while something else owns it.
    #[derive(Clone, Default)]
    pub struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Shared {
        pub fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Shared;
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    fn events() -> Vec<Event> {
        let name = || "a".parse().unwrap();
        let version = || "1.0.0".parse().unwrap();
        vec![
            Event::Resolving,
            Event::LockWritten,
            Event::Fetching {
                name: name(),
                version: version(),
                position: 1,
                total: 1,
            },
            Event::Stored {
                name: name(),
                version: version(),
                cached: false,
            },
            Event::Linking,
            Event::Linked {
                name: name(),
                version: version(),
            },
        ]
    }

    fn run(output: Output) -> String {
        let out = Shared::default();
        let result = output.track(out.clone(), |on_event| {
            events().into_iter().for_each(on_event);
            7
        });
        assert_eq!(result, 7, "the work's result is handed back");
        out.text()
    }

    #[test]
    fn a_pipe_gets_plain_lines_and_no_escape_codes() {
        let output = Output::new(ColorChoice::Auto, false, false, &env(&[("TERM", "xterm")]));
        assert_eq!(
            run(output),
            "Resolving dependencies\nWrote oak.lock\n  fetched a 1.0.0\n  + a 1.0.0\n"
        );
    }

    #[test]
    fn forced_colour_without_a_terminal_paints_lines_but_draws_no_spinner() {
        let output = Output::new(ColorChoice::Always, false, false, &env(&[]));
        let text = run(output);
        assert!(text.contains("\x1b[36m+\x1b[0m a 1.0.0\n"), "{text:?}");
        assert!(!text.contains('⠋') && !text.contains('\r'), "{text:?}");
    }

    #[test]
    fn a_terminal_gets_the_status_line_and_leaves_it_clean() {
        let output = Output::new(ColorChoice::Never, true, true, &env(&[("TERM", "xterm")]));
        let text = run(output);
        assert!(text.contains("⠋ Resolving dependencies\r"), "{text:?}");
        assert!(text.contains("Fetching a 1.0.0 (1/1)"), "{text:?}");
        assert!(text.contains("Linking packages"), "{text:?}");
        assert!(text.contains("Wrote oak.lock\n"), "{text:?}");
        let after_lock = text.split("Wrote oak.lock\n").nth(1).unwrap();
        assert!(
            !after_lock.contains("Resolving dependencies"),
            "the retired status is not drawn again: {text:?}"
        );
        assert!(
            text.ends_with("\r\x1b[2K"),
            "the status line is gone at the end: {text:?}"
        );
    }

    #[test]
    fn a_dumb_terminal_gets_no_status_line() {
        let output = Output::new(ColorChoice::Auto, true, true, &env(&[("TERM", "dumb")]));
        assert_eq!(
            run(output),
            "Resolving dependencies\nWrote oak.lock\n  fetched a 1.0.0\n  + a 1.0.0\n"
        );
    }

    #[test]
    fn the_width_comes_from_columns_when_it_is_usable() {
        let width = |columns: &str| {
            Output::new(
                ColorChoice::Never,
                true,
                true,
                &env(&[("COLUMNS", columns)]),
            )
            .width
        };
        assert_eq!(width("120"), 120);
        for bad in ["0", "wide", "-4", ""] {
            assert_eq!(width(bad), DEFAULT_WIDTH, "{bad:?}");
        }
        assert_eq!(
            Output::new(ColorChoice::Never, true, true, &env(&[])).width,
            DEFAULT_WIDTH
        );
    }

    #[test]
    fn colour_is_decided_per_stream() {
        let output = Output::new(ColorChoice::Auto, true, false, &env(&[("TERM", "xterm")]));
        assert_eq!(output.out(), Theme::new(true));
        assert_eq!(output.err(), Theme::new(false));
    }
}
