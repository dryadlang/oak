//! Git repositories, through the system `git`.
//!
//! Safety rules for every command:
//! - the URL, tags, branches and revisions are checked with the same rules as
//!   the manifest and placed after `--`, so none can act as an option;
//! - only the transports in [`GitOptions::allowed_protocols`] are used (`https`
//!   and `ssh` by default; no `file`, `git`, `ext`);
//! - git never prompts: a missing credential fails instead of waiting;
//! - slow transfers abort (under 1 kB/s for 30 s);
//! - nothing from the package is run. Hooks are not part of a fetch, submodules
//!   are not fetched and the checkout is stripped of `.git`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};

use oak_spec::{is_valid_git_url, is_valid_ref_name, is_valid_rev, LockedSource, Selector};
use semver::Version;

use crate::{Source, SourceError};

const FULL_COMMIT_LENGTHS: [usize; 2] = [40, 64];

/// How `git` is run.
#[derive(Debug, Clone)]
pub struct GitOptions {
    /// The program to run.
    pub program: OsString,
    /// Value of `GIT_ALLOW_PROTOCOL`: colon-separated transports.
    pub allowed_protocols: String,
    /// Extra configuration (`key`, `value`), passed through the environment.
    pub config: Vec<(String, String)>,
}

impl Default for GitOptions {
    fn default() -> Self {
        Self {
            program: "git".into(),
            allowed_protocols: "https:ssh".to_owned(),
            config: Vec::new(),
        }
    }
}

impl GitOptions {
    fn command(&self, cwd: Option<&Path>) -> Command {
        let mut command = Command::new(&self.program);
        command
            .stdin(Stdio::null())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", &self.allowed_protocols)
            .env("GIT_HTTP_LOW_SPEED_LIMIT", "1000")
            .env("GIT_HTTP_LOW_SPEED_TIME", "30")
            .env("GIT_CONFIG_COUNT", self.config.len().to_string());
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        for (index, (key, value)) in self.config.iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{index}"), key);
            command.env(format!("GIT_CONFIG_VALUE_{index}"), value);
        }
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        command
    }

    /// Runs git with these options (the safety rules in the module
    /// documentation) and returns its standard output. Anything that comes from
    /// outside must already be validated and placed after `--`.
    pub fn run(
        &self,
        operation: &'static str,
        cwd: Option<&Path>,
        args: &[&str],
    ) -> Result<String, SourceError> {
        let output = self
            .command(cwd)
            .args(args)
            .output()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => {
                    SourceError::GitNotFound(self.program.to_string_lossy().into_owned())
                }
                _ => SourceError::Io {
                    path: self.program.clone().into(),
                    source: error,
                },
            })?;
        match output.status.success() {
            true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
            false => Err(SourceError::GitFailed {
                operation,
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            }),
        }
    }
}

/// A tag that names a version (`v1.2.3`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionTag {
    /// The version after the `v`.
    pub version: Version,
    /// The tag name.
    pub tag: String,
    /// The commit it points to (annotated tags are peeled).
    pub commit: String,
}

/// A revision that could satisfy a dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The version, when it comes from a version tag.
    pub version: Option<Version>,
    /// The exact revision.
    pub pin: LockedSource,
}

/// A git repository.
#[derive(Debug, Clone)]
pub struct GitSource {
    url: String,
    options: GitOptions,
}

impl GitSource {
    /// A source for `url`, with the default (safe) options.
    pub fn new(url: impl Into<String>) -> Result<Self, SourceError> {
        Self::with_options(url, GitOptions::default())
    }

    /// A source for `url` with explicit options.
    pub fn with_options(url: impl Into<String>, options: GitOptions) -> Result<Self, SourceError> {
        let url = url.into();
        match is_valid_git_url(&url) {
            true => Ok(Self { url, options }),
            false => Err(SourceError::InvalidUrl(url)),
        }
    }

    /// The repository URL.
    pub fn url(&self) -> &str {
        &self.url
    }

    fn pin_of(&self, commit: &str) -> LockedSource {
        LockedSource::Git {
            url: self.url.clone(),
            commit: commit.to_owned(),
        }
    }

    /// Runs git and returns its standard output.
    fn git(
        &self,
        operation: &'static str,
        cwd: Option<&Path>,
        args: &[&str],
    ) -> Result<String, SourceError> {
        self.options.run(operation, cwd, args)
    }

    /// `ls-remote` output as `ref name -> commit`, with peeled (`^{}`) entries
    /// replacing the tag object they belong to.
    fn remote_refs(&self, patterns: &[&str]) -> Result<BTreeMap<String, String>, SourceError> {
        let mut args = vec!["ls-remote", "--", &self.url];
        args.extend_from_slice(patterns);
        let output = self.git("ls-remote", None, &args)?;
        let mut refs = BTreeMap::new();
        for (commit, raw) in output.lines().filter_map(|line| line.split_once('\t')) {
            match raw.strip_suffix("^{}") {
                Some(name) => {
                    refs.insert(name.to_owned(), commit.to_owned());
                }
                None => {
                    refs.entry(raw.to_owned())
                        .or_insert_with(|| commit.to_owned());
                }
            }
        }
        Ok(refs)
    }

    /// Every tag named `v<semver>`, newest first.
    pub fn tags(&self) -> Result<Vec<VersionTag>, SourceError> {
        let refs = self.remote_refs(&["refs/tags/*"])?;
        let mut tags: Vec<VersionTag> = refs
            .into_iter()
            .filter_map(|(name, commit)| {
                let tag = name.strip_prefix("refs/tags/")?;
                let version = Version::parse(tag.strip_prefix('v')?).ok()?;
                Some(VersionTag {
                    version,
                    tag: tag.to_owned(),
                    commit,
                })
            })
            .collect();
        tags.sort_by(|a, b| b.version.cmp(&a.version));
        Ok(tags)
    }

    /// The revisions that satisfy `selector`. A version range gives every
    /// matching tag, newest first; the other selectors give exactly one.
    pub fn select(&self, selector: &Selector) -> Result<Vec<Candidate>, SourceError> {
        match selector {
            Selector::Version(requirement) => {
                let candidates: Vec<Candidate> = self
                    .tags()?
                    .into_iter()
                    .filter(|tag| requirement.matches(&tag.version))
                    .map(|tag| Candidate {
                        version: Some(tag.version),
                        pin: self.pin_of(&tag.commit),
                    })
                    .collect();
                match candidates.is_empty() {
                    true => Err(SourceError::NotFound(format!(
                        "a tag matching {requirement}"
                    ))),
                    false => Ok(candidates),
                }
            }
            Selector::Tag(tag) => {
                self.single("tag", is_valid_ref_name, tag, &format!("refs/tags/{tag}"))
            }
            Selector::Branch(branch) => self.single(
                "branch",
                is_valid_ref_name,
                branch,
                &format!("refs/heads/{branch}"),
            ),
            Selector::Rev(rev) => self.rev(rev),
        }
    }

    fn single(
        &self,
        kind: &'static str,
        valid: fn(&str) -> bool,
        value: &str,
        full_ref: &str,
    ) -> Result<Vec<Candidate>, SourceError> {
        if !valid(value) {
            return Err(SourceError::InvalidReference {
                kind,
                value: value.to_owned(),
            });
        }
        // The peeled pattern makes annotated tags report their commit, not the
        // tag object.
        let peeled = format!("{full_ref}^{{}}");
        let refs = self.remote_refs(&[full_ref, &peeled])?;
        match refs.get(full_ref) {
            Some(commit) => Ok(vec![Candidate {
                version: None,
                pin: self.pin_of(commit),
            }]),
            None => Err(SourceError::NotFound(format!("{kind} {value:?}"))),
        }
    }

    /// A full commit is its own pin. An abbreviated one is expanded by fetching.
    fn rev(&self, rev: &str) -> Result<Vec<Candidate>, SourceError> {
        if !is_valid_rev(rev) {
            return Err(SourceError::InvalidReference {
                kind: "rev",
                value: rev.to_owned(),
            });
        }
        let commit = match FULL_COMMIT_LENGTHS.contains(&rev.len()) {
            true => rev.to_ascii_lowercase(),
            false => {
                let scratch = tempfile::tempdir().map_err(|source| SourceError::Io {
                    path: "temporary directory".into(),
                    source,
                })?;
                self.checkout(rev, scratch.path())?
            }
        };
        Ok(vec![Candidate {
            version: None,
            pin: self.pin_of(&commit),
        }])
    }

    /// Fetches `target` (a commit or an abbreviation of one) into `dest` and
    /// checks it out. Returns the full commit. Leaves `.git` in place.
    fn checkout(&self, target: &str, dest: &Path) -> Result<String, SourceError> {
        self.git("init", Some(dest), &["init", "--quiet"])?;
        let shallow = self.git(
            "fetch",
            Some(dest),
            &["fetch", "--quiet", "--depth", "1", "--", &self.url, target],
        );
        if shallow.is_err() {
            self.git(
                "fetch",
                Some(dest),
                &[
                    "fetch",
                    "--quiet",
                    "--tags",
                    "--",
                    &self.url,
                    "+refs/heads/*:refs/remotes/origin/*",
                ],
            )?;
        }
        let spec = format!("{target}^{{commit}}");
        let commit = self
            .git(
                "rev-parse",
                Some(dest),
                &["rev-parse", "--verify", "--quiet", &spec],
            )
            .map_err(|_| SourceError::NotFound(format!("revision {target:?}")))?;
        let commit = commit.trim().to_owned();
        self.git(
            "checkout",
            Some(dest),
            &["checkout", "--quiet", "--detach", &commit],
        )?;
        Ok(commit)
    }
}

impl Source for GitSource {
    fn fetch(&self, pin: &LockedSource, dest: &Path) -> Result<(), SourceError> {
        let commit = match pin {
            LockedSource::Git { url, commit } if url == &self.url => commit,
            other => {
                return Err(SourceError::PinMismatch {
                    pin: other.clone(),
                    source_name: format!("git+{}", self.url),
                })
            }
        };
        let empty = fs::read_dir(dest)
            .map_err(|source| SourceError::Io {
                path: dest.to_owned(),
                source,
            })?
            .next()
            .is_none();
        if !empty {
            return Err(SourceError::DestinationNotEmpty(dest.to_owned()));
        }
        let fetched = self.checkout(commit, dest)?;
        if &fetched != commit {
            return Err(SourceError::PinMismatch {
                pin: pin.clone(),
                source_name: format!("git+{} at {fetched}", self.url),
            });
        }
        let metadata = dest.join(".git");
        fs::remove_dir_all(&metadata).map_err(|source| SourceError::Io {
            path: metadata,
            source,
        })
    }
}
