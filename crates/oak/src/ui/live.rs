//! A status line that stays at the bottom while lines are printed above it.
//!
//! The status line is redrawn in place (`\r`, erase line). Printing a line
//! erases it first and draws it again afterwards, so output never interleaves
//! with the spinner. Only the status line is ever erased: lines that were
//! printed stay.

use std::io::Write;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
const ERASE: &str = "\r\x1b[2K";
const FRAME_TIME: Duration = Duration::from_millis(80);

struct Inner<W> {
    out: W,
    status: Option<String>,
    frame: usize,
    width: usize,
    accent: Box<dyn Fn(&str) -> String + Send>,
}

/// Cuts `text` to at most `width` characters, ending with `…` when it was cut.
fn fit(text: &str, width: usize) -> String {
    match text.chars().count() <= width {
        true => text.to_owned(),
        false => text
            .chars()
            .take(width.saturating_sub(1))
            .chain(std::iter::once('…'))
            .collect(),
    }
}

impl<W: Write> Inner<W> {
    fn draw(&mut self) {
        if let Some(status) = &self.status {
            let spinner = (self.accent)(&FRAMES[self.frame % FRAMES.len()].to_string());
            let line = fit(status, self.width.saturating_sub(2));
            // Errors writing to a closing terminal are not worth failing for.
            let _ = write!(self.out, "{ERASE}{spinner} {line}\r");
            let _ = self.out.flush();
        }
    }

    fn erase(&mut self) {
        if self.status.is_some() {
            let _ = write!(self.out, "{ERASE}");
        }
    }
}

/// The status line and the output around it.
pub struct Live<W> {
    inner: Arc<Mutex<Inner<W>>>,
}

impl<W> Clone for Live<W> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<W: Write> Live<W> {
    /// A live view on `out`, `width` columns wide. `accent` paints the spinner.
    pub fn new(out: W, width: usize, accent: impl Fn(&str) -> String + Send + 'static) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                out,
                status: None,
                frame: 0,
                width,
                accent: Box::new(accent),
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner<W>> {
        // A panic while drawing leaves nothing worth protecting.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Prints a line above the status line.
    pub fn print(&self, line: &str) {
        let mut inner = self.lock();
        inner.erase();
        let _ = writeln!(inner.out, "{line}");
        inner.draw();
    }

    /// Replaces the status line; `None` removes it.
    pub fn set_status(&self, status: Option<String>) {
        let mut inner = self.lock();
        inner.erase();
        inner.status = status;
        inner.draw();
    }

    /// Advances the spinner one frame.
    pub fn tick(&self) {
        let mut inner = self.lock();
        inner.frame = inner.frame.wrapping_add(1);
        inner.draw();
    }

    /// Removes the status line, leaving the cursor at the start of a clean line.
    pub fn finish(&self) {
        self.set_status(None);
    }
}

/// Ticks a [`Live`] in the background until dropped.
pub struct Spinner {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Spinner {
    /// Starts ticking `live` every 80 ms.
    pub fn start<W: Write + Send + 'static>(live: &Live<W>) -> Self {
        let live = live.clone();
        let (stop, stopped) = mpsc::channel();
        let thread = thread::spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(FRAME_TIME) {
                live.tick();
            }
        });
        Self {
            stop: Some(stop),
            thread: Some(thread),
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Shared;

    fn plain(text: &str) -> String {
        text.to_owned()
    }

    fn live(width: usize) -> (Live<Shared>, Shared) {
        let out = Shared::default();
        (Live::new(out.clone(), width, plain), out)
    }

    #[test]
    fn nothing_is_drawn_without_a_status() {
        let (live, out) = live(80);
        live.print("hello");
        live.tick();
        live.finish();
        assert_eq!(out.text(), "hello\n");
    }

    #[test]
    fn lines_are_printed_above_the_status_which_is_drawn_again() {
        let (live, out) = live(80);
        live.set_status(Some("working".into()));
        live.print("one");
        assert_eq!(
            out.text(),
            "\r\x1b[2K⠋ working\r\r\x1b[2Kone\n\r\x1b[2K⠋ working\r"
        );
    }

    #[test]
    fn ticking_advances_the_frame_and_wraps() {
        let (live, out) = live(80);
        live.set_status(Some("x".into()));
        for _ in 0..FRAMES.len() {
            live.tick();
        }
        let text = out.text();
        for frame in &FRAMES[1..] {
            assert!(text.contains(*frame), "{frame}");
        }
        assert!(text.ends_with("⠋ x\r"), "back to the first frame: {text:?}");
    }

    #[test]
    fn finishing_erases_only_the_status_line() {
        let (live, out) = live(80);
        live.set_status(Some("x".into()));
        live.print("done");
        live.finish();
        assert!(out.text().ends_with("\r\x1b[2K"), "{:?}", out.text());
        assert!(out.text().contains("done\n"));
        let before = out.text().len();
        live.finish();
        assert_eq!(out.text().len(), before, "finishing twice writes nothing");
    }

    #[test]
    fn a_long_status_is_cut_to_the_width() {
        assert_eq!(fit("short", 10), "short");
        assert_eq!(fit("exactly-ten", 11), "exactly-ten");
        assert_eq!(fit("0123456789abc", 8), "0123456…");
        assert_eq!(fit("héllo wörld", 6), "héllo…");
        assert_eq!(fit("x", 0), "…");
        let (live, out) = live(12);
        live.set_status(Some("a very long status".into()));
        assert!(out.text().contains("⠋ a very lo…"), "{:?}", out.text());
    }

    #[test]
    fn the_spinner_ticks_in_the_background_and_stops_on_drop() {
        let (live, out) = live(80);
        live.set_status(Some("x".into()));
        let spinner = Spinner::start(&live);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while out.text().matches("⠙").count() == 0 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        drop(spinner);
        assert!(out.text().contains('⠙'), "no tick seen");
        let settled = out.text().len();
        thread::sleep(Duration::from_millis(250));
        assert_eq!(out.text().len(), settled, "ticking stopped");
    }

    #[test]
    fn a_poisoned_lock_is_still_usable() {
        let (live, out) = live(80);
        let clone = live.clone();
        let _ = thread::spawn(move || {
            let _guard = clone.inner.lock().unwrap();
            panic!("while drawing");
        })
        .join();
        live.print("still works");
        assert_eq!(out.text(), "still works\n");
    }
}
