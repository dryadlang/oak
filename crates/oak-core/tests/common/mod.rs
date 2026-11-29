//! Shared by the end-to-end tests: git "remotes" and a project to install into.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use oak_core::{Event, InstallError, Installer, Mode, Project, Report};
use oak_source::GitOptions;
use oak_store::Store;
use tempfile::TempDir;

pub fn url(name: &str) -> String {
    format!("https://example.test/{name}")
}

/// A git repository that publishes versions of one package.
pub struct Remote {
    pub dir: TempDir,
}

impl Remote {
    pub fn git(&self, args: &[&str]) -> String {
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

    pub fn new() -> Self {
        let remote = Self {
            dir: TempDir::new().unwrap(),
        };
        remote.git(&["init", "--quiet", "--initial-branch=main"]);
        remote
    }

    /// Commits a package at `version` (its oak.toml names it `declared`) and
    /// tags it `tag`.
    pub fn publish_as(
        &self,
        declared: &str,
        version: &str,
        deps: &[(&str, &str)],
        tag: &str,
        files: &[(&str, &str)],
    ) -> String {
        let mut manifest =
            format!("[package]\nname = \"{declared}\"\nversion = \"{version}\"\n[dependencies]\n");
        for (dep, range) in deps {
            manifest.push_str(&format!(
                "{dep} = {{ git = \"{}\", version = \"{range}\" }}\n",
                url(dep)
            ));
        }
        fs::write(self.dir.path().join("oak.toml"), manifest).unwrap();
        for (path, content) in files {
            let full = self.dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, content).unwrap();
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", version]);
        self.git(&["tag", "-f", tag]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// Commits exactly these files (including oak.toml) and tags them.
    pub fn publish_raw(&self, files: &[(&str, &str)], tag: &str) {
        for (path, content) in files {
            let full = self.dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, content).unwrap();
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "--quiet", "-m", tag]);
        self.git(&["tag", "-f", tag]);
    }

    /// Publishes `name` at `version` with a module file that says which version it is.
    pub fn publish(&self, name: &str, version: &str, deps: &[(&str, &str)]) -> String {
        let marker = format!("export let version = \"{version}\";\n");
        self.publish_as(
            name,
            version,
            deps,
            &format!("v{version}"),
            &[(
                &format!("{}.dyd", name.rsplit('/').next().unwrap()),
                &marker,
            )],
        )
    }
}

/// A set of remotes, a project, and a store.
pub struct World {
    pub root: TempDir,
    pub remotes: Vec<(String, Remote)>,
}

impl World {
    pub fn new() -> Self {
        Self {
            root: TempDir::new().unwrap(),
            remotes: Vec::new(),
        }
    }

    pub fn remote(&mut self, url_name: &str) -> &Remote {
        self.remotes.push((url_name.to_owned(), Remote::new()));
        &self.remotes.last().unwrap().1
    }

    pub fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn set_manifest(&self, body: &str) {
        fs::write(
            self.project_dir().join("oak.toml"),
            format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\n{body}"),
        )
        .unwrap();
    }

    pub fn dependency(name: &str, range: &str) -> String {
        format!(
            "{name} = {{ git = \"{}\", version = \"{range}\" }}\n",
            url(name.trim_matches('"').rsplit('/').next().unwrap())
        )
    }

    pub fn store(&self) -> Store {
        Store::open(self.root.path().join("oak-home")).unwrap()
    }

    pub fn git_options(&self) -> GitOptions {
        let config = self
            .remotes
            .iter()
            .map(|(name, remote)| {
                (
                    format!("url.file://{}.insteadOf", remote.dir.path().display()),
                    url(name),
                )
            })
            .collect();
        GitOptions {
            allowed_protocols: "file".to_owned(),
            config,
            ..GitOptions::default()
        }
    }

    pub fn installer(&self) -> Installer {
        Installer::new(Project::new(self.project_dir()), self.store())
            .with_git_options(self.git_options())
    }

    pub fn install(&self, mode: Mode) -> Result<(Report, Vec<Event>), InstallError> {
        let mut events = Vec::new();
        let report = self
            .installer()
            .install(mode, &mut |event| events.push(event))?;
        Ok((report, events))
    }

    /// Empties the store (its entries are read-only, so go through the API).
    pub fn wipe_store(&self) {
        let store = self.store();
        for hash in store.list().unwrap() {
            store.remove(&hash).unwrap();
        }
    }

    pub fn modules(&self) -> PathBuf {
        self.project_dir().join("dryad_modules")
    }

    pub fn lock(&self) -> String {
        fs::read_to_string(self.project_dir().join("oak.lock")).unwrap()
    }
}

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

pub fn linked(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Linked { name, version } => Some(format!("{name} {version}")),
            _ => None,
        })
        .collect()
}

/// math 1.0.0 and 1.2.0; geom 0.3.0 which needs math ^1.
pub fn standard() -> World {
    let mut world = World::new();
    let math = world.remote("math");
    math.publish("math", "1.0.0", &[]);
    math.publish("math", "1.2.0", &[]);
    let geom = world.remote("geom");
    geom.publish("geom", "0.3.0", &[("math", "^1")]);
    world.set_manifest(&World::dependency("geom", "^0.3"));
    world
}
