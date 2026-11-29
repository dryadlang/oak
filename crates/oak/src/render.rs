//! Plain-text rendering of progress events and the final summary.

use oak_core::{Event, Report};

/// One line for an event, or nothing for events not worth a line.
pub fn event_line(event: &Event) -> Option<String> {
    match event {
        Event::Resolving => Some("Resolving dependencies".to_owned()),
        Event::LockWritten => Some("Wrote oak.lock".to_owned()),
        Event::Stored {
            name,
            version,
            cached: false,
        } => Some(format!("  fetched {name} {version}")),
        Event::Stored { cached: true, .. } => None,
        Event::Repaired { name } => Some(format!("  repaired {name} in the store")),
        Event::Linked { name, version } => Some(format!("  + {name} {version}")),
        Event::Removed { name } => Some(format!("  - {name}")),
    }
}

fn plural(count: usize) -> String {
    match count {
        1 => "1 package".to_owned(),
        n => format!("{n} packages"),
    }
}

/// The closing line.
pub fn summary(report: &Report) -> String {
    let changed = report.linked > 0 || report.removed > 0 || report.lock_written;
    match changed {
        false => format!("Up to date: {}", plural(report.packages)),
        true => format!(
            "Installed {} ({} fetched, {} cached)",
            plural(report.packages),
            report.fetched,
            report.cached
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> oak_spec::PackageName {
        text.parse().unwrap()
    }

    #[test]
    fn events_render_as_short_lines() {
        let version = "1.2.0".parse().unwrap();
        let lines = [
            (Event::Resolving, Some("Resolving dependencies")),
            (Event::LockWritten, Some("Wrote oak.lock")),
            (
                Event::Stored {
                    name: name("@a/b"),
                    version: "1.2.0".parse().unwrap(),
                    cached: false,
                },
                Some("  fetched @a/b 1.2.0"),
            ),
            (
                Event::Stored {
                    name: name("a"),
                    version: "1.2.0".parse().unwrap(),
                    cached: true,
                },
                None,
            ),
            (
                Event::Repaired { name: name("a") },
                Some("  repaired a in the store"),
            ),
            (
                Event::Linked {
                    name: name("a"),
                    version,
                },
                Some("  + a 1.2.0"),
            ),
            (Event::Removed { name: name("a") }, Some("  - a")),
        ];
        for (event, expected) in lines {
            assert_eq!(event_line(&event).as_deref(), expected, "{event:?}");
        }
    }

    #[test]
    fn the_summary_says_whether_anything_changed() {
        let quiet = Report {
            packages: 1,
            ..Report::default()
        };
        assert_eq!(summary(&quiet), "Up to date: 1 package");
        let busy = Report {
            packages: 3,
            fetched: 2,
            cached: 1,
            linked: 3,
            ..Report::default()
        };
        assert_eq!(summary(&busy), "Installed 3 packages (2 fetched, 1 cached)");
        let removal = Report {
            packages: 0,
            removed: 1,
            ..Report::default()
        };
        assert_eq!(
            summary(&removal),
            "Installed 0 packages (0 fetched, 0 cached)"
        );
        let lock_only = Report {
            packages: 2,
            lock_written: true,
            ..Report::default()
        };
        assert!(summary(&lock_only).starts_with("Installed 2 packages"));
    }
}
