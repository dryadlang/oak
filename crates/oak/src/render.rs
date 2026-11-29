//! Rendering of command results: summaries, trees and chains, as text (painted
//! by a [`Theme`]) or JSON.

use oak_core::{Added, Report, TreeNode};
use oak_spec::PackageName;
use serde_json::{json, Value};

use crate::ui::Theme;

fn plural(count: usize) -> String {
    match count {
        1 => "1 package".to_owned(),
        n => format!("{n} packages"),
    }
}

/// The closing line.
pub fn summary(report: &Report, theme: Theme) -> String {
    let changed = report.linked > 0 || report.removed > 0 || report.lock_written;
    match changed {
        false => format!(
            "{} {}",
            theme.accent("Up to date:"),
            plural(report.packages)
        ),
        true => format!(
            "{} {} ({} fetched, {} cached)",
            theme.accent("Installed"),
            plural(report.packages),
            report.fetched,
            report.cached
        ),
    }
}

/// The line after `oak add`.
pub fn added(added: &Added, theme: Theme) -> String {
    let verb = match added.replaced {
        true => "Updated",
        false => "Added",
    };
    format!("{} {} {}", theme.accent(verb), added.name, added.version)
}

/// `name version`, with the version and the `(*)` mark dimmed.
fn label(node: &TreeNode, theme: Theme) -> String {
    let mark = match node.repeated {
        true => " (*)",
        false => "",
    };
    format!(
        "{} {}",
        node.name,
        theme.dim(&format!("{}{mark}", node.version))
    )
}

fn tree_lines(nodes: &[TreeNode], prefix: &str, theme: Theme, out: &mut String) {
    for (index, node) in nodes.iter().enumerate() {
        let (branch, indent) = match index + 1 == nodes.len() {
            true => ("└── ", "    "),
            false => ("├── ", "│   "),
        };
        out.push_str(&format!(
            "{prefix}{}{}\n",
            theme.dim(branch),
            label(node, theme)
        ));
        tree_lines(&node.children, &format!("{prefix}{indent}"), theme, out);
    }
}

/// The tree as text. The project's own dependencies are at the top level, and
/// `(*)` marks a package whose dependencies were listed already.
pub fn tree_text(roots: &[TreeNode], theme: Theme) -> String {
    let mut out = String::new();
    for node in roots {
        out.push_str(&format!("{}\n", label(node, theme)));
        tree_lines(&node.children, "", theme, &mut out);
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

fn chain(path: &[PackageName], theme: Theme) -> String {
    path.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(&theme.dim(" > "))
}

/// The chains that lead to `name`, as text.
pub fn why_text(name: &PackageName, paths: &[Vec<PackageName>], theme: Theme) -> String {
    match paths.is_empty() {
        true => format!("{name} is in oak.lock, but nothing depends on it\n"),
        false => paths
            .iter()
            .map(|path| format!("{}\n", chain(path, theme)))
            .collect(),
    }
}

/// An error for the terminal. Only the first line follows `error:`; the rest
/// (a conflict explanation, say) is indented under it.
pub fn error_text(error: &dyn std::error::Error, theme: Theme) -> String {
    let message = error.to_string();
    let mut lines = message.lines();
    let first = lines.next().unwrap_or_default();
    let mut text = format!("{} {first}", theme.error("error:"));
    for line in lines {
        text.push_str(&format!("\n  {line}"));
    }
    text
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

    const OFF: Theme = Theme::new(false);
    const ON: Theme = Theme::new(true);

    fn name(text: &str) -> oak_spec::PackageName {
        text.parse().unwrap()
    }

    #[test]
    fn the_summary_says_whether_anything_changed() {
        let quiet = Report {
            packages: 1,
            ..Report::default()
        };
        assert_eq!(summary(&quiet, OFF), "Up to date: 1 package");
        let busy = Report {
            packages: 3,
            fetched: 2,
            cached: 1,
            linked: 3,
            ..Report::default()
        };
        assert_eq!(
            summary(&busy, OFF),
            "Installed 3 packages (2 fetched, 1 cached)"
        );
        let removal = Report {
            packages: 0,
            removed: 1,
            ..Report::default()
        };
        assert_eq!(
            summary(&removal, OFF),
            "Installed 0 packages (0 fetched, 0 cached)"
        );
        let lock_only = Report {
            packages: 2,
            lock_written: true,
            ..Report::default()
        };
        assert!(summary(&lock_only, OFF).starts_with("Installed 2 packages"));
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
            tree_text(&roots, OFF),
            "a 1.0.0\n├── core 1.0.0\n└── util 1.0.0\n    └── core 1.0.0 (*)\nutil 1.0.0 (*)\n"
        );
        assert_eq!(tree_text(&[], OFF), "");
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
        assert_eq!(why_text(&name("core"), &paths, OFF), "a > core\ncore\n");
        assert_eq!(
            why_text(&name("core"), &[], OFF),
            "core is in oak.lock, but nothing depends on it\n"
        );
        let json: Value = serde_json::from_str(&why_json(&name("core"), &paths)).unwrap();
        assert_eq!(json["paths"][0][1], "core");
    }

    #[test]
    fn colour_paints_markers_and_leaves_names_alone() {
        let quiet = Report {
            packages: 2,
            ..Report::default()
        };
        assert_eq!(summary(&quiet, ON), "\x1b[36mUp to date:\x1b[0m 2 packages");
        let roots = vec![node("a", false, vec![node("b", true, vec![])])];
        assert_eq!(
            tree_text(&roots, ON),
            "a \x1b[2m1.0.0\x1b[0m\n\x1b[2m└── \x1b[0mb \x1b[2m1.0.0 (*)\x1b[0m\n"
        );
        let paths = vec![vec![name("a"), name("b")]];
        assert_eq!(why_text(&name("b"), &paths, ON), "a\x1b[2m > \x1b[0mb\n");
    }

    #[test]
    fn errors_indent_everything_after_the_first_line() {
        #[derive(Debug, thiserror::Error)]
        #[error("{0}")]
        struct Failure(String);
        let one = Failure("it broke".into());
        assert_eq!(error_text(&one, OFF), "error: it broke");
        let many = Failure("no version of c fits\na 1.0.0 requires ^1\nb 1.0.0 requires ^2".into());
        assert_eq!(
            error_text(&many, OFF),
            "error: no version of c fits\n  a 1.0.0 requires ^1\n  b 1.0.0 requires ^2"
        );
        assert_eq!(error_text(&one, ON), "\x1b[1;31merror:\x1b[0m it broke");
        assert_eq!(error_text(&Failure(String::new()), OFF), "error: ");
    }
}
