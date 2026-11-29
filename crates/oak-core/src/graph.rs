//! Reading the dependency graph out of `oak.lock`: `oak tree` and `oak why`.

use std::collections::BTreeSet;

use oak_spec::{Lockfile, PackageName};
use semver::Version;

/// How many paths [`why`] reports at most.
pub const MAX_PATHS: usize = 100;

/// A package in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    /// The package.
    pub name: PackageName,
    /// Its locked version.
    pub version: Version,
    /// Its dependencies were already listed above, so they are not repeated.
    pub repeated: bool,
    /// What it depends on.
    pub children: Vec<TreeNode>,
}

fn roots(lock: &Lockfile) -> impl Iterator<Item = &PackageName> {
    lock.requires
        .keys()
        .filter(|name| lock.packages.contains_key(*name))
}

fn node(lock: &Lockfile, name: &PackageName, seen: &mut BTreeSet<PackageName>) -> TreeNode {
    let package = &lock.packages[name];
    let repeated = !seen.insert(name.clone());
    let children = match repeated {
        true => Vec::new(),
        false => package
            .dependencies
            .iter()
            .filter(|dependency| lock.packages.contains_key(*dependency))
            .map(|dependency| node(lock, dependency, seen))
            .collect(),
    };
    TreeNode {
        name: name.clone(),
        version: package.version.clone(),
        repeated,
        children,
    }
}

/// The locked packages as a tree below the project's own dependencies. A
/// package that is reachable in several places is expanded the first time only.
pub fn tree(lock: &Lockfile) -> Vec<TreeNode> {
    let mut seen = BTreeSet::new();
    roots(lock)
        .map(|name| node(lock, name, &mut seen))
        .collect()
}

fn walk(
    lock: &Lockfile,
    target: &PackageName,
    path: &mut Vec<PackageName>,
    found: &mut Vec<Vec<PackageName>>,
) {
    let Some(current) = path.last().cloned() else {
        return;
    };
    if found.len() >= MAX_PATHS {
        return;
    }
    if &current == target {
        found.push(path.clone());
        return;
    }
    let Some(package) = lock.packages.get(&current) else {
        return;
    };
    for dependency in &package.dependencies {
        if !path.contains(dependency) {
            path.push(dependency.clone());
            walk(lock, target, path, found);
            path.pop();
        }
    }
}

/// Every chain of dependencies from the project to `target`, each starting at
/// one of the project's own dependencies. `None` when `target` is not locked.
pub fn why(lock: &Lockfile, target: &PackageName) -> Option<Vec<Vec<PackageName>>> {
    lock.packages.contains_key(target).then(|| {
        let mut found = Vec::new();
        for root in roots(lock) {
            walk(lock, target, &mut vec![root.clone()], &mut found);
        }
        found
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `requires` lists the roots; each entry is `name: deps`.
    fn lock(roots: &[&str], packages: &[(&str, &[&str])]) -> Lockfile {
        let mut text = String::from("version = 1\n[requires]\n");
        for root in roots {
            text.push_str(&format!(
                "{root} = \"^1 from https://example.test/{root}\"\n"
            ));
        }
        for (name, dependencies) in packages {
            let list: Vec<String> = dependencies.iter().map(|d| format!("\"{d}\"")).collect();
            text.push_str(&format!(
                "[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nsource = \"git+https://example.test/{name}#{}\"\nchecksum = \"sha256:{}\"\ndependencies = [{}]\n",
                "a".repeat(40),
                "0".repeat(64),
                list.join(", ")
            ));
        }
        Lockfile::parse(&text).unwrap()
    }

    fn name(text: &str) -> PackageName {
        text.parse().unwrap()
    }

    fn names(node: &TreeNode) -> (String, bool, Vec<(String, bool, usize)>) {
        (
            node.name.to_string(),
            node.repeated,
            node.children
                .iter()
                .map(|c| (c.name.to_string(), c.repeated, c.children.len()))
                .collect(),
        )
    }

    #[test]
    fn the_tree_starts_at_the_projects_own_dependencies() {
        let lock = lock(
            &["app-lib", "util"],
            &[
                ("app-lib", &["util", "core"]),
                ("core", &[]),
                ("util", &["core"]),
            ],
        );
        let tree = tree(&lock);
        assert_eq!(tree.len(), 2);
        assert_eq!(
            names(&tree[0]),
            (
                "app-lib".into(),
                false,
                vec![("core".into(), false, 0), ("util".into(), false, 1)]
            )
        );
        // `util` and `core` were already shown below app-lib.
        assert_eq!(names(&tree[1]), ("util".into(), true, vec![]));
        assert_eq!(tree[1].version.to_string(), "1.0.0");
    }

    #[test]
    fn an_empty_lock_has_an_empty_tree() {
        assert!(tree(&Lockfile::default()).is_empty());
    }

    #[test]
    fn why_lists_every_chain() {
        let lock = lock(
            &["a", "b"],
            &[
                ("a", &["core"]),
                ("b", &["mid"]),
                ("mid", &["core"]),
                ("core", &[]),
            ],
        );
        let paths = why(&lock, &name("core")).unwrap();
        let text: Vec<String> = paths
            .iter()
            .map(|p| {
                p.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" > ")
            })
            .collect();
        assert_eq!(text, ["a > core", "b > mid > core"]);
        assert_eq!(why(&lock, &name("a")).unwrap(), vec![vec![name("a")]]);
        assert_eq!(why(&lock, &name("ghost")), None);
    }

    #[test]
    fn why_a_package_nothing_reaches_has_no_paths() {
        let lock = lock(&["a"], &[("a", &[]), ("orphan", &[])]);
        assert_eq!(why(&lock, &name("orphan")), Some(Vec::new()));
    }

    #[test]
    fn many_chains_are_capped() {
        // A ladder of diamonds: 2^8 = 256 chains to the bottom.
        let mut packages: Vec<(String, Vec<String>)> = Vec::new();
        for level in 0..8 {
            let next = |side: &str| format!("l{}{side}", level + 1);
            let below = match level {
                7 => vec!["bottom".to_owned()],
                _ => vec![next("x"), next("y")],
            };
            packages.push((format!("l{level}x"), below.clone()));
            packages.push((format!("l{level}y"), below));
        }
        packages.push(("bottom".into(), vec![]));
        let borrowed: Vec<(&str, Vec<&str>)> = packages
            .iter()
            .map(|(n, d)| (n.as_str(), d.iter().map(String::as_str).collect()))
            .collect();
        let entries: Vec<(&str, &[&str])> =
            borrowed.iter().map(|(n, d)| (*n, d.as_slice())).collect();
        let lock = lock(&["l0x", "l0y"], &entries);
        assert_eq!(why(&lock, &name("bottom")).unwrap().len(), MAX_PATHS);
    }

    #[test]
    fn a_cycle_does_not_loop() {
        let lock = lock(&["a"], &[("a", &["b"]), ("b", &["a"])]);
        let tree = tree(&lock);
        assert!(tree[0].children[0].children[0].repeated);
        assert_eq!(why(&lock, &name("b")).unwrap().len(), 1);
    }

    #[test]
    fn why_follows_a_chain_through_a_cycle_once() {
        let lock = lock(&["a"], &[("a", &["b"]), ("b", &["a", "c"]), ("c", &[])]);
        assert_eq!(
            why(&lock, &name("c")).unwrap(),
            vec![vec![name("a"), name("b"), name("c")]]
        );
    }
}
