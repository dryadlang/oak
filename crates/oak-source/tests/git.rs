//! Runs `GitSource` against real repositories made with the system `git`.
//!
//! The repository lives in a temporary directory. To keep the production URL
//! rules (https only) in play, `https://example.test/acme/pkg` is rewritten to
//! the local directory with git's `insteadOf`, and the `file` transport is
//! allowed for these tests only.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use oak_source::{GitOptions, GitSource, Source, SourceError};
use oak_spec::{LockedSource, Selector};
use tempfile::TempDir;

const URL: &str = "https://example.test/acme/pkg";

struct Repo {
    dir: TempDir,
}

impl Repo {
    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(self.dir.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.test")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.test")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn new() -> Self {
        let repo = Self {
            dir: TempDir::new().unwrap(),
        };
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo
    }

    fn commit(&self, files: &[(&str, &str)], message: &str) -> String {
        for (path, content) in files {
            let full = self.dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, content).unwrap();
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn source(&self) -> GitSource {
        let options = GitOptions {
            allowed_protocols: "file".to_owned(),
            config: vec![(
                format!("url.file://{}.insteadOf", self.dir.path().display()),
                URL.to_owned(),
            )],
            ..GitOptions::default()
        };
        GitSource::with_options(URL, options).unwrap()
    }
}

fn pin(commit: &str) -> LockedSource {
    LockedSource::Git {
        url: URL.to_owned(),
        commit: commit.to_owned(),
    }
}

fn read(dir: &Path, path: &str) -> String {
    fs::read_to_string(dir.join(path)).unwrap()
}

/// A repository with versions 1.0.0, 1.1.0 (annotated), 1.2.0, 2.0.0, a
/// pre-release and a tag that is not a version.
fn tagged() -> (Repo, Vec<String>) {
    let repo = Repo::new();
    let mut commits = Vec::new();
    for (i, tag) in ["v1.0.0", "v1.1.0", "v1.2.0", "v2.0.0", "v2.1.0-beta.1"]
        .iter()
        .enumerate()
    {
        let commit = repo.commit(&[("lib.dyd", &format!("version {i}\n"))], tag);
        match *tag == "v1.1.0" {
            true => repo.git(&["tag", "-a", tag, "-m", "annotated"]),
            false => repo.git(&["tag", tag]),
        };
        commits.push(commit);
    }
    repo.git(&["tag", "nightly"]);
    (repo, commits)
}

#[test]
fn version_tags_are_listed_newest_first_with_annotated_tags_peeled() {
    let (repo, commits) = tagged();
    let tags = repo.source().tags().unwrap();
    let listed: Vec<(String, String)> = tags
        .iter()
        .map(|t| (t.tag.clone(), t.commit.clone()))
        .collect();
    assert_eq!(
        listed,
        [
            ("v2.1.0-beta.1".to_owned(), commits[4].clone()),
            ("v2.0.0".to_owned(), commits[3].clone()),
            ("v1.2.0".to_owned(), commits[2].clone()),
            ("v1.1.0".to_owned(), commits[1].clone()),
            ("v1.0.0".to_owned(), commits[0].clone()),
        ]
    );
}

#[test]
fn a_range_selects_matching_tags_newest_first_and_skips_prereleases() {
    let (repo, commits) = tagged();
    let candidates = repo
        .source()
        .select(&Selector::Version("^1".parse().unwrap()))
        .unwrap();
    let versions: Vec<String> = candidates
        .iter()
        .map(|c| c.version.as_ref().unwrap().to_string())
        .collect();
    assert_eq!(versions, ["1.2.0", "1.1.0", "1.0.0"]);
    assert_eq!(candidates[1].pin, pin(&commits[1]));
    let latest = repo
        .source()
        .select(&Selector::Version("*".parse().unwrap()))
        .unwrap();
    assert_eq!(latest[0].version.as_ref().unwrap().to_string(), "2.0.0");
    let none = repo
        .source()
        .select(&Selector::Version("^9".parse().unwrap()));
    assert!(matches!(none, Err(SourceError::NotFound(m)) if m.contains("^9")));
}

#[test]
fn tag_branch_and_rev_selectors_give_one_pin() {
    let (repo, commits) = tagged();
    repo.git(&["branch", "feature", &commits[0]]);
    let source = repo.source();
    let expect = |selector: Selector, commit: &str| {
        let candidates = source.select(&selector).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].version, None);
        assert_eq!(candidates[0].pin, pin(commit));
    };
    expect(Selector::Tag("v1.1.0".into()), &commits[1]);
    expect(Selector::Tag("nightly".into()), &commits[4]);
    expect(Selector::Branch("main".into()), &commits[4]);
    expect(Selector::Branch("feature".into()), &commits[0]);
    expect(Selector::Rev(commits[2].clone()), &commits[2]);
    expect(Selector::Rev(commits[2][..9].to_owned()), &commits[2]);
}

#[test]
fn missing_references_are_not_found() {
    let (repo, _) = tagged();
    let source = repo.source();
    for selector in [
        Selector::Tag("v9.9.9".into()),
        Selector::Branch("nope".into()),
        Selector::Tag("1.0.0".into()),
        Selector::Rev("0123abc".into()),
    ] {
        assert!(
            matches!(source.select(&selector), Err(SourceError::NotFound(_))),
            "{selector:?}"
        );
    }
}

#[test]
fn a_tag_name_does_not_match_a_longer_path_ending_in_it() {
    let (repo, _) = tagged();
    repo.git(&["tag", "release/v1.0.0"]);
    let candidates = repo
        .source()
        .select(&Selector::Tag("v1.0.0".into()))
        .unwrap();
    assert_eq!(candidates.len(), 1);
}

#[test]
fn references_that_could_be_options_never_reach_git() {
    let (repo, _) = tagged();
    let source = repo.source();
    for selector in [
        Selector::Tag("--upload-pack=touch /tmp/oak-pwned".into()),
        Selector::Branch("-x".into()),
        Selector::Rev("--help".into()),
        Selector::Tag("a b".into()),
    ] {
        assert!(
            matches!(
                source.select(&selector),
                Err(SourceError::InvalidReference { .. })
            ),
            "{selector:?}"
        );
    }
    for url in [
        "-oProxyCommand=x@h:p",
        "http://h/x",
        "file:///etc",
        "/tmp/x",
        "https://h/a b",
    ] {
        assert!(
            matches!(GitSource::new(url), Err(SourceError::InvalidUrl(_))),
            "{url}"
        );
    }
}

#[test]
fn fetching_gives_the_files_at_that_commit_without_git_metadata() {
    let (repo, commits) = tagged();
    let source = repo.source();
    for (i, commit) in commits.iter().enumerate() {
        let dest = TempDir::new().unwrap();
        source.fetch(&pin(commit), dest.path()).unwrap();
        assert_eq!(read(dest.path(), "lib.dyd"), format!("version {i}\n"));
        assert!(!dest.path().join(".git").exists());
    }
}

#[test]
fn fetching_keeps_nested_files_and_the_executable_bit() {
    let repo = Repo::new();
    repo.commit(
        &[("src/deep/a.dyd", "a"), ("bin/run", "#!/bin/sh\n")],
        "files",
    );
    repo.git(&["update-index", "--chmod=+x", "bin/run"]);
    repo.git(&["commit", "--quiet", "-m", "exec"]);
    let commit = repo.git(&["rev-parse", "HEAD"]);
    let dest = TempDir::new().unwrap();
    repo.source().fetch(&pin(&commit), dest.path()).unwrap();
    assert_eq!(read(dest.path(), "src/deep/a.dyd"), "a");
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &fs::metadata(dest.path().join("bin/run"))
            .unwrap()
            .permissions(),
    );
    assert_ne!(mode & 0o100, 0);
}

#[test]
fn a_commit_that_is_not_a_branch_head_can_be_fetched() {
    let repo = Repo::new();
    let first = repo.commit(&[("a", "1")], "first");
    repo.commit(&[("a", "2")], "second");
    let dest = TempDir::new().unwrap();
    repo.source().fetch(&pin(&first), dest.path()).unwrap();
    assert_eq!(read(dest.path(), "a"), "1");
}

#[test]
fn fetch_errors() {
    let (repo, commits) = tagged();
    let source = repo.source();
    let dest = TempDir::new().unwrap();
    let missing = pin(&"0".repeat(40));
    assert!(matches!(
        source.fetch(&missing, dest.path()),
        Err(SourceError::NotFound(_) | SourceError::GitFailed { .. })
    ));
    let other_url = LockedSource::Git {
        url: "https://example.test/other".into(),
        commit: commits[0].clone(),
    };
    assert!(matches!(
        source.fetch(&other_url, dest.path()),
        Err(SourceError::PinMismatch { .. })
    ));
    assert!(matches!(
        source.fetch(&LockedSource::Path("x".into()), dest.path()),
        Err(SourceError::PinMismatch { .. })
    ));
    fs::write(dest.path().join("old"), "x").unwrap();
    assert!(matches!(
        source.fetch(&pin(&commits[0]), dest.path()),
        Err(SourceError::DestinationNotEmpty(_))
    ));
    let nowhere: PathBuf = dest.path().join("nowhere");
    assert!(matches!(
        source.fetch(&pin(&commits[0]), &nowhere),
        Err(SourceError::Io { .. })
    ));
}

#[test]
fn an_unreachable_repository_is_a_git_failure_with_git_s_message() {
    let (_repo, _) = tagged();
    let options = GitOptions {
        allowed_protocols: "file".to_owned(),
        ..GitOptions::default()
    };
    let source = GitSource::with_options("https://example.test/no/such/repo", options).unwrap();
    let error = source.tags().unwrap_err();
    assert!(
        matches!(&error, SourceError::GitFailed { operation: "ls-remote", stderr } if !stderr.is_empty()),
        "{error}"
    );
}

#[test]
fn only_the_allowed_transports_are_used() {
    let (repo, _) = tagged();
    let options = GitOptions {
        config: vec![(
            format!("url.file://{}.insteadOf", repo.dir.path().display()),
            URL.to_owned(),
        )],
        ..GitOptions::default()
    };
    let source = GitSource::with_options(URL, options).unwrap();
    let error = source.tags().unwrap_err();
    assert!(matches!(error, SourceError::GitFailed { .. }), "{error}");
}

#[test]
fn a_missing_git_program_is_reported() {
    let options = GitOptions {
        program: "oak-no-such-git".into(),
        ..GitOptions::default()
    };
    let source = GitSource::with_options(URL, options).unwrap();
    assert!(
        matches!(source.tags(), Err(SourceError::GitNotFound(program)) if program == "oak-no-such-git")
    );
}

#[test]
fn the_url_is_kept() {
    assert_eq!(GitSource::new(URL).unwrap().url(), URL);
}
