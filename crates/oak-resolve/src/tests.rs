use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;

use oak_spec::{
    Dependency, LockedSource, Lockfile, Manifest, PackageName, Selector, Source, TreeHash,
};
use semver::Version;

use super::*;

fn name(text: &str) -> PackageName {
    text.parse().unwrap()
}

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

fn url(package: &str) -> String {
    format!("https://example.test/{package}")
}

/// A commit id that is unique per (package, version).
fn commit(package: &str, version: &Version) -> String {
    let seed: u64 = package
        .bytes()
        .fold(7, |acc, b| (acc * 31 + u64::from(b)) % 0xff_ffff_ffff);
    format!(
        "{seed:010x}{:010x}{:010x}{:010x}",
        version.major, version.minor, version.patch
    )
}

fn pin(package: &str, version: &Version) -> LockedSource {
    LockedSource::Git {
        url: url(package),
        commit: commit(package, version),
    }
}

fn checksum(package: &str, version: &Version) -> TreeHash {
    format!("sha256:{:0>64}", commit(package, version))
        .parse()
        .unwrap()
}

type Deps = &'static [(&'static str, &'static str)];

/// An in-memory world of packages, and a record of what was asked of it.
#[derive(Default)]
struct Fake {
    /// package -> [(version, [(dependency, range)])]
    repos: BTreeMap<String, Vec<(Version, Deps)>>,
    paths: BTreeMap<PathBuf, (Version, Deps)>,
    failing: Option<&'static str>,
    candidate_calls: Cell<u32>,
    metadata_calls: RefCell<Vec<String>>,
}

impl Fake {
    fn with(mut self, package: &str, version_text: &str, deps: Deps) -> Self {
        self.repos
            .entry(package.to_owned())
            .or_default()
            .push((version(version_text), deps));
        self
    }

    fn dependency(package: &str, range: &str) -> Dependency {
        Dependency {
            source: Source::Git {
                url: url(package),
                selector: Selector::Version(range.parse().unwrap()),
            },
        }
    }
}

impl Provider for Fake {
    fn candidates(
        &self,
        package: &PackageName,
        source: &Source,
    ) -> Result<Vec<Candidate>, ProviderError> {
        self.candidate_calls.set(self.candidate_calls.get() + 1);
        if self.failing == Some(package.name()) {
            return Err("the network is down".into());
        }
        let candidate = |version: &Version, deps_of: &str| Candidate {
            version: version.clone(),
            pin: pin(deps_of, version),
        };
        match source {
            Source::Path(path) => Ok(self
                .paths
                .get(path)
                .map(|(version, _)| Candidate {
                    version: version.clone(),
                    pin: LockedSource::Path(path.clone()),
                })
                .into_iter()
                .collect()),
            Source::Git {
                url: wanted,
                selector,
            } => {
                let Some(versions) = self
                    .repos
                    .get(package.name())
                    .filter(|_| *wanted == url(package.name()))
                else {
                    return Ok(Vec::new());
                };
                let mut found: Vec<&Version> = versions.iter().map(|(v, _)| v).collect();
                found.sort_by(|a, b| b.cmp(a));
                let matches = |v: &&Version| match selector {
                    Selector::Version(req) => req.matches(v),
                    Selector::Tag(tag) => {
                        tag.strip_prefix('v')
                            .and_then(|t| t.parse::<Version>().ok())
                            .as_ref()
                            == Some(*v)
                    }
                    Selector::Branch(_) => true,
                    Selector::Rev(_) => false,
                };
                let mut picked: Vec<Candidate> = found
                    .into_iter()
                    .filter(matches)
                    .map(|v| candidate(v, package.name()))
                    .collect();
                if matches!(selector, Selector::Branch(_)) {
                    picked.truncate(1);
                }
                Ok(picked)
            }
        }
    }

    fn metadata(
        &self,
        package: &PackageName,
        candidate: &Candidate,
    ) -> Result<Metadata, ProviderError> {
        self.metadata_calls
            .borrow_mut()
            .push(format!("{package} {}", candidate.version));
        let deps: Deps = match &candidate.pin {
            LockedSource::Path(path) => self.paths[path].1,
            LockedSource::Git { .. } => {
                self.repos[package.name()]
                    .iter()
                    .find(|(v, _)| *v == candidate.version)
                    .expect("known version")
                    .1
            }
        };
        let dependencies = deps
            .iter()
            .map(|(dep, range)| (name(dep), Fake::dependency(dep, range)))
            .collect();
        let checksum = match &candidate.pin {
            LockedSource::Git { .. } => Some(checksum(package.name(), &candidate.version)),
            LockedSource::Path(_) => None,
        };
        Ok(Metadata {
            dependencies,
            checksum,
        })
    }
}

fn root(deps: &[(&str, &str)]) -> Manifest {
    let mut text = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\n".to_owned();
    for (dep, range) in deps {
        text.push_str(&format!(
            "{dep} = {{ git = \"{}\", version = \"{range}\" }}\n",
            url(dep)
        ));
    }
    Manifest::parse(&text).unwrap()
}

fn solve(root: &Manifest, fake: &Fake) -> Result<Resolution, ResolveError> {
    resolve(root, fake, &Options::default())
}

fn chosen(resolution: &Resolution) -> Vec<String> {
    resolution
        .packages
        .iter()
        .map(|(n, p)| format!("{n} {}", p.version))
        .collect()
}

#[test]
fn a_chain_takes_the_newest_version_that_fits() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[("b", "^1")])
        .with("a", "1.1.0", &[("b", "^1")])
        .with("b", "1.0.0", &[])
        .with("b", "1.4.0", &[])
        .with("b", "2.0.0", &[]);
    let resolution = solve(&root(&[("a", "^1")]), &fake).unwrap();
    assert_eq!(chosen(&resolution), ["a 1.1.0", "b 1.4.0"]);
    let a = &resolution.packages[&name("a")];
    assert_eq!(a.pin, pin("a", &version("1.1.0")));
    assert_eq!(
        a.dependencies
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["b"]
    );
    assert!(resolution.packages[&name("b")].dependencies.is_empty());
}

#[test]
fn no_dependencies_resolve_to_nothing() {
    assert!(solve(&root(&[]), &Fake::default())
        .unwrap()
        .packages
        .is_empty());
}

#[test]
fn a_shared_dependency_takes_the_newest_version_both_accept() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[("c", ">=1, <3")])
        .with("b", "1.0.0", &[("c", "^2.0")])
        .with("c", "1.5.0", &[])
        .with("c", "2.1.0", &[])
        .with("c", "2.9.0", &[])
        .with("c", "3.0.0", &[]);
    let resolution = solve(&root(&[("a", "1"), ("b", "1")]), &fake).unwrap();
    assert_eq!(chosen(&resolution), ["a 1.0.0", "b 1.0.0", "c 2.9.0"]);
}

#[test]
fn a_choice_that_causes_a_conflict_is_undone() {
    // b 1.2.0 needs c 2, but a needs c 1: the resolver must fall back to b 1.1.0.
    let fake = Fake::default()
        .with("a", "1.0.0", &[("c", "^1")])
        .with("b", "1.1.0", &[("c", "^1")])
        .with("b", "1.2.0", &[("c", "^2")])
        .with("c", "1.0.0", &[])
        .with("c", "2.0.0", &[]);
    let resolution = solve(&root(&[("a", "1"), ("b", "^1")]), &fake).unwrap();
    assert_eq!(chosen(&resolution), ["a 1.0.0", "b 1.1.0", "c 1.0.0"]);
}

#[test]
fn backtracking_reaches_a_package_chosen_earlier() {
    // The first choice for `a` (2.0.0) is the one that must change.
    let fake = Fake::default()
        .with("a", "1.0.0", &[("c", "^1")])
        .with("a", "2.0.0", &[("c", "^2")])
        .with("b", "1.0.0", &[("c", "^1")])
        .with("c", "1.0.0", &[])
        .with("c", "2.0.0", &[]);
    let resolution = solve(&root(&[("a", "*"), ("b", "1")]), &fake).unwrap();
    assert_eq!(chosen(&resolution), ["a 1.0.0", "b 1.0.0", "c 1.0.0"]);
}

#[test]
fn an_impossible_graph_reports_every_requirement_and_who_made_it() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[("c", "^1")])
        .with("b", "2.3.0", &[("c", "^2")])
        .with("c", "1.0.0", &[])
        .with("c", "1.1.0", &[])
        .with("c", "2.0.0", &[]);
    let error = solve(&root(&[("a", "1"), ("b", "2")]), &fake).unwrap_err();
    let ResolveError::Conflict(conflict) = &error else {
        panic!("{error}")
    };
    assert_eq!(conflict.name, name("c"));
    let wants: Vec<(&str, Vec<String>)> = conflict
        .requirements
        .iter()
        .map(|r| {
            (
                r.requirer.as_str(),
                r.versions.iter().map(ToString::to_string).collect(),
            )
        })
        .collect();
    assert_eq!(
        wants,
        [
            ("a 1.0.0", vec!["1.1.0".to_owned(), "1.0.0".to_owned()]),
            ("b 2.3.0", vec!["2.0.0".to_owned()])
        ]
    );
    let text = error.to_string();
    assert!(
        text.starts_with("no version of c satisfies every requirement"),
        "{text}"
    );
    assert!(
        text.contains("a 1.0.0 requires ^1 from https://example.test/c: 1.1.0, 1.0.0"),
        "{text}"
    );
    assert!(
        text.contains("b 2.3.0 requires ^2 from https://example.test/c: 2.0.0"),
        "{text}"
    );
}

#[test]
fn a_requirement_nothing_satisfies_says_so() {
    let fake = Fake::default().with("a", "1.0.0", &[]);
    let error = solve(&root(&[("a", "^5")]), &fake).unwrap_err();
    let text = error.to_string();
    assert!(
        text.contains(
            "app 0.1.0 (this package) requires ^5 from https://example.test/a: no matching version"
        ),
        "{text}"
    );
    let unknown = solve(&root(&[("ghost", "1")]), &fake).unwrap_err();
    assert!(unknown.to_string().contains("no matching version"));
}

#[test]
fn two_sources_for_one_name_conflict() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[])
        .with("b", "1.0.0", &[("a", "1")]);
    let manifest = Manifest::parse(&format!(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\n\
         a = {{ git = \"https://mirror.test/a\", version = \"1\" }}\n\
         b = {{ git = \"{}\", version = \"1\" }}\n",
        url("b")
    ))
    .unwrap();
    let error = solve(&manifest, &fake).unwrap_err();
    assert!(
        matches!(&error, ResolveError::Conflict(c) if c.name == name("a")),
        "{error}"
    );
}

#[test]
fn a_tag_is_checked_against_the_ranges_of_others() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[])
        .with("a", "1.2.0", &[])
        .with("a", "2.0.0", &[])
        .with("b", "1.0.0", &[("a", "^1")]);
    let with_tag = |tag: &str| {
        Manifest::parse(&format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\n\
             a = {{ git = \"{}\", tag = \"{tag}\" }}\nb = {{ git = \"{}\", version = \"1\" }}\n",
            url("a"),
            url("b")
        ))
        .unwrap()
    };
    // v1.0.0 is inside ^1: the tag wins over the newest.
    assert_eq!(
        chosen(&solve(&with_tag("v1.0.0"), &fake).unwrap()),
        ["a 1.0.0", "b 1.0.0"]
    );
    // v2.0.0 is outside ^1.
    assert!(matches!(
        solve(&with_tag("v2.0.0"), &fake),
        Err(ResolveError::Conflict(_))
    ));
}

#[test]
fn branches_give_one_candidate() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[])
        .with("a", "1.1.0", &[]);
    let manifest = Manifest::parse(&format!(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\na = {{ git = \"{}\", branch = \"main\" }}\n",
        url("a")
    ))
    .unwrap();
    assert_eq!(chosen(&solve(&manifest, &fake).unwrap()), ["a 1.1.0"]);
}

#[test]
fn path_dependencies_resolve_to_their_directory() {
    let mut fake = Fake::default().with("b", "1.0.0", &[]);
    fake.paths
        .insert("/work/local".into(), (version("0.3.0"), &[("b", "1")]));
    let manifest = Manifest::parse("[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nlocal = { path = \"/work/local\" }\n").unwrap();
    let resolution = solve(&manifest, &fake).unwrap();
    assert_eq!(chosen(&resolution), ["b 1.0.0", "local 0.3.0"]);
    let local = &resolution.packages[&name("local")];
    assert_eq!(local.pin, LockedSource::Path("/work/local".into()));
    assert_eq!(local.checksum, None);
}

#[test]
fn a_locked_revision_is_kept_while_it_still_fits() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[])
        .with("a", "1.1.0", &[])
        .with("a", "1.2.0", &[]);
    let manifest = root(&[("a", "^1")]);
    let fresh = solve(&manifest, &fake).unwrap();
    assert_eq!(chosen(&fresh), ["a 1.2.0"]);

    let mut lock = Lockfile::default();
    lock.packages.insert(
        name("a"),
        oak_spec::LockedPackage {
            version: version("1.1.0"),
            source: pin("a", &version("1.1.0")),
            checksum: Some(checksum("a", &version("1.1.0"))),
            dependencies: Default::default(),
        },
    );
    let kept = resolve(
        &manifest,
        &fake,
        &Options {
            locked: Some(&lock),
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(chosen(&kept), ["a 1.1.0"]);

    // A requirement the locked revision no longer meets moves it.
    let moved = resolve(
        &root(&[("a", "^1.2")]),
        &fake,
        &Options {
            locked: Some(&lock),
            ..Options::default()
        },
    )
    .unwrap();
    assert_eq!(chosen(&moved), ["a 1.2.0"]);
}

#[test]
fn dependency_cycles_resolve() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[("b", "1")])
        .with("b", "1.0.0", &[("a", "1")]);
    let resolution = solve(&root(&[("a", "1")]), &fake).unwrap();
    assert_eq!(chosen(&resolution), ["a 1.0.0", "b 1.0.0"]);
}

#[test]
fn depending_on_the_root_is_an_error() {
    let fake = Fake::default().with("a", "1.0.0", &[("app", "1")]);
    let error = solve(&root(&[("a", "1")]), &fake).unwrap_err();
    assert!(
        matches!(&error, ResolveError::DependsOnRoot { requirer, .. } if requirer == "a 1.0.0"),
        "{error}"
    );
    assert!(error.to_string().contains("a 1.0.0 depends on app"));
}

#[test]
fn provider_failures_stop_resolution_with_the_package_name() {
    let fake = Fake {
        failing: Some("a"),
        ..Fake::default().with("a", "1.0.0", &[])
    };
    let error = solve(&root(&[("a", "1")]), &fake).unwrap_err();
    assert!(matches!(&error, ResolveError::Provider { name, .. } if *name == self::name("a")));
    assert_eq!(error.to_string(), "a: the network is down");
}

#[test]
fn the_provider_is_asked_once_per_question_even_when_backtracking() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[("c", "^1")])
        .with("a", "2.0.0", &[("c", "^2")])
        .with("b", "1.0.0", &[("c", "^1")])
        .with("c", "1.0.0", &[])
        .with("c", "2.0.0", &[]);
    solve(&root(&[("a", "*"), ("b", "1")]), &fake).unwrap();
    let calls = fake.metadata_calls.borrow();
    let mut unique = calls.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(calls.len(), unique.len(), "{calls:?}");
    // a (*), b (1), c (^2), c (^1): four distinct (name, source) questions.
    assert_eq!(fake.candidate_calls.get(), 4);
}

#[test]
fn waiting_requirements_narrow_a_choice_before_it_is_made() {
    // c is chosen while c ^1 is still waiting in the queue, so 2.0.0 is never
    // looked at.
    let fake = Fake::default()
        .with("x", "1.0.0", &[("c", "*")])
        .with("y", "1.0.0", &[("c", "^1")])
        .with("c", "1.0.0", &[])
        .with("c", "2.0.0", &[]);
    let resolution = solve(&root(&[("x", "1"), ("y", "1")]), &fake).unwrap();
    assert_eq!(chosen(&resolution), ["c 1.0.0", "x 1.0.0", "y 1.0.0"]);
    assert!(
        !fake.metadata_calls.borrow().contains(&"c 2.0.0".to_owned()),
        "{:?}",
        fake.metadata_calls
    );
}

#[test]
fn the_conflict_that_got_furthest_is_the_one_reported() {
    // a 2.0.0 fails early (z does not exist); a 1.0.0 fails later, on c.
    let fake = Fake::default()
        .with("a", "2.0.0", &[("z", "^9")])
        .with("a", "1.0.0", &[("mid", "1")])
        .with("mid", "1.0.0", &[("c", "^1")])
        .with("b", "1.0.0", &[("c", "^2")])
        .with("c", "1.0.0", &[])
        .with("c", "2.0.0", &[]);
    let error = solve(&root(&[("a", "*"), ("b", "1")]), &fake).unwrap_err();
    assert!(
        matches!(&error, ResolveError::Conflict(c) if c.name == name("c")),
        "{error}"
    );
}

#[test]
fn a_search_that_runs_too_long_gives_up() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[("b", "1")])
        .with("b", "1.0.0", &[]);
    let error = resolve(
        &root(&[("a", "1")]),
        &fake,
        &Options {
            max_steps: 1,
            ..Options::default()
        },
    )
    .unwrap_err();
    assert!(matches!(error, ResolveError::TooComplex(1)));
    assert!(error.to_string().contains("1 steps"));
}

#[test]
fn the_result_does_not_depend_on_the_order_things_are_declared() {
    let forward = Fake::default()
        .with("a", "1.0.0", &[("c", "1")])
        .with("b", "1.0.0", &[("c", "1")])
        .with("c", "1.0.0", &[]);
    let backward = Fake::default()
        .with("c", "1.0.0", &[])
        .with("b", "1.0.0", &[("c", "1")])
        .with("a", "1.0.0", &[("c", "1")]);
    let one = solve(&root(&[("a", "1"), ("b", "1")]), &forward).unwrap();
    let two = solve(&root(&[("b", "1"), ("a", "1")]), &backward).unwrap();
    assert_eq!(one, two);
}

#[test]
fn a_resolution_becomes_a_valid_lockfile() {
    let fake = Fake::default()
        .with("a", "1.0.0", &[("b", "1")])
        .with("b", "1.3.0", &[]);
    let lockfile = solve(&root(&[("a", "1")]), &fake)
        .unwrap()
        .into_lockfile()
        .unwrap();
    assert_eq!(
        lockfile.requires[&name("a")],
        "^1 from https://example.test/a"
    );
    let text = lockfile.to_toml();
    assert_eq!(Lockfile::parse(&text).unwrap(), lockfile);
    assert_eq!(lockfile.packages.len(), 2);
}

#[test]
fn a_git_package_without_a_checksum_cannot_be_locked() {
    let mut resolution = solve(
        &root(&[("a", "1")]),
        &Fake::default().with("a", "1.0.0", &[]),
    )
    .unwrap();
    resolution.packages.get_mut(&name("a")).unwrap().checksum = None;
    assert!(
        matches!(resolution.into_lockfile(), Err(ResolveError::MissingChecksum(n)) if n == name("a"))
    );
}
