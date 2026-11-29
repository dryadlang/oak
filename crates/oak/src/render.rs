//! Plain-text rendering of progress events and the final summary.

use oak_core::{Added, Event, Report, TreeNode};
use oak_spec::PackageName;
use serde_json::{json, Value};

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

/// The line after `oak add`.
pub fn added(added: &Added) -> String {
    let verb = match added.replaced {
        true => "Updated",
        false => "Added",
    };
    format!("{verb} {} {}", added.name, added.version)
}

fn tree_lines(nodes: &[TreeNode], prefix: &str, out: &mut String) {
    for (index, node) in nodes.iter().enumerate() {
        let last = index + 1 == nodes.len();
        let (branch, indent) = match last {
            true => ("└── ", "    "),
            false => ("├── ", "│   "),
        };
        let mark = match node.repeated {
            true => " (*)",
            false => "",
        };
        out.push_str(&format!(
            "{prefix}{branch}{} {}{mark}\n",
            node.name, node.version
        ));
        tree_lines(&node.children, &format!("{prefix}{indent}"), out);
    }
}

/// The tree as text. The project's own dependencies are at the top level, and
/// `(*)` marks a package whose dependencies were listed already.
pub fn tree_text(roots: &[TreeNode]) -> String {
    let mut out = String::new();
    for node in roots {
        let mark = match node.repeated {
            true => " (*)",
            false => "",
        };
        out.push_str(&format!("{} {}{mark}\n", node.name, node.version));
        tree_lines(&node.children, "", &mut out);
    }
    out
}

fn node_json(node: &TreeNode) -> Value {
    json!({
        "name": node.name.to_string(),
        "version": node.version.to_string(),
        "repeated": node.repeated,
        "dependencies": node.children.iter().map(node_json).collect::<Vec<_>>(),
    })
}

/// The tree as JSON.
pub fn tree_json(roots: &[TreeNode]) -> String {
    Value::Array(roots.iter().map(node_json).collect()).to_string()
}

fn chain(path: &[PackageName]) -> String {
    path.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" > ")
}

/// The chains that lead to `name`, as text.
pub fn why_text(name: &PackageName, paths: &[Vec<PackageName>]) -> String {
    match paths.is_empty() {
        true => format!("{name} is in oak.lock, but nothing depends on it\n"),
        false => paths
            .iter()
            .map(|path| format!("{}\n", chain(path)))
            .collect(),
    }
}

/// The chains that lead to `name`, as JSON.
pub fn why_json(name: &PackageName, paths: &[Vec<PackageName>]) -> String {
    let paths: Vec<Vec<String>> = paths
        .iter()
        .map(|path| path.iter().map(ToString::to_string).collect())
        .collect();
    json!({ "package": name.to_string(), "paths": paths }).to_string()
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

    fn node(text: &str, repeated: bool, children: Vec<TreeNode>) -> TreeNode {
        TreeNode {
            name: name(text),
            version: "1.0.0".parse().unwrap(),
            repeated,
            children,
        }
    }

    #[test]
    fn the_tree_is_drawn_with_branches() {
        let roots = vec![
            node(
                "a",
                false,
                vec![
                    node("core", false, vec![]),
                    node("util", false, vec![node("core", true, vec![])]),
                ],
            ),
            node("util", true, vec![]),
        ];
        assert_eq!(
            tree_text(&roots),
            "a 1.0.0\n├── core 1.0.0\n└── util 1.0.0\n    └── core 1.0.0 (*)\nutil 1.0.0 (*)\n"
        );
        assert_eq!(tree_text(&[]), "");
        let json: Value = serde_json::from_str(&tree_json(&roots)).unwrap();
        assert_eq!(
            json[0]["dependencies"][1]["dependencies"][0]["repeated"],
            true
        );
        assert_eq!(json[1]["name"], "util");
    }

    #[test]
    fn why_prints_each_chain() {
        let paths = vec![vec![name("a"), name("core")], vec![name("core")]];
        assert_eq!(why_text(&name("core"), &paths), "a > core\ncore\n");
        assert_eq!(
            why_text(&name("core"), &[]),
            "core is in oak.lock, but nothing depends on it\n"
        );
        let json: Value = serde_json::from_str(&why_json(&name("core"), &paths)).unwrap();
        assert_eq!(json["paths"][0][1], "core");
    }
}
