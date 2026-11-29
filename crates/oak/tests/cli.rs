//! Runs the built `oak` binary. Only path dependencies are used, so no network
//! or git is involved.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let local = dir.path().join("project/libs/greet");
        fs::create_dir_all(&local).unwrap();
        fs::write(
            local.join("oak.toml"),
            "[package]\nname = \"greet\"\nversion = \"0.2.0\"\n",
        )
        .unwrap();
        fs::write(local.join("greet.dyd"), "export let hello = \"hi\";\n").unwrap();
        fs::write(
            dir.path().join("project/oak.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\ngreet = { path = \"libs/greet\" }\n",
        )
        .unwrap();
        Self { dir }
    }

    fn project(&self) -> std::path::PathBuf {
        self.dir.path().join("project")
    }

    fn oak(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_oak"))
            .args(args)
            .env("OAK_HOME", self.dir.path().join("home"))
            .current_dir(self.project())
            .output()
            .unwrap()
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn install_prints_what_it_did_and_then_that_it_is_up_to_date() {
    let fixture = Fixture::new();
    let first = fixture.oak(&["install"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert_eq!(
        stdout(&first),
        "Resolving dependencies\nWrote oak.lock\n  + greet 0.2.0\nInstalled 1 package (0 fetched, 0 cached)\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.project().join("dryad_modules/greet/greet.dyd")).unwrap(),
        "export let hello = \"hi\";\n"
    );
    assert!(fixture.project().join("oak.lock").exists());

    // A path dependency is copied every time, so it is reported again.
    let second = fixture.oak(&["install", "--locked"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert_eq!(
        stdout(&second),
        "  + greet 0.2.0\nInstalled 1 package (0 fetched, 0 cached)\n"
    );
}

#[test]
fn the_project_flag_selects_the_directory() {
    let fixture = Fixture::new();
    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .args(["install", "-C"])
        .arg(fixture.project())
        .env("OAK_HOME", fixture.dir.path().join("home"))
        .current_dir(fixture.dir.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(Path::new(&fixture.project().join("dryad_modules/greet")).is_dir());
}

#[test]
fn errors_go_to_stderr_with_a_failing_status() {
    let fixture = Fixture::new();
    let output = fixture.oak(&["install", "--locked"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).is_empty());
    assert_eq!(
        stderr(&output),
        "error: oak.lock does not exist, and --locked forbids creating it\n"
    );

    fs::remove_file(fixture.project().join("oak.toml")).unwrap();
    let output = fixture.oak(&["install"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("error: ./oak.toml not found"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn help_and_version_work_and_unknown_commands_fail() {
    let fixture = Fixture::new();
    let help = fixture.oak(&["--help"]);
    assert!(help.status.success());
    assert!(stdout(&help).contains("install"));
    let version = fixture.oak(&["--version"]);
    assert!(stdout(&version).starts_with("oak "));
    let unknown = fixture.oak(&["frobnicate"]);
    assert_eq!(unknown.status.code(), Some(2));
}

/// A second local package that depends on nothing, next to `greet`.
fn add_local(fixture: &Fixture, name: &str) {
    let dir = fixture.project().join("libs").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("oak.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n"),
    )
    .unwrap();
    fs::write(dir.join(format!("{name}.dyd")), "x").unwrap();
}

#[test]
fn init_names_the_package_after_the_directory() {
    let fixture = Fixture::new();
    let dir = fixture.dir.path().join("My Tool");
    fs::create_dir(&dir).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .arg("init")
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "Created oak.toml for my-tool\n");
    assert!(fs::read_to_string(dir.join("oak.toml"))
        .unwrap()
        .contains("name = \"my-tool\""));

    let again = Command::new(env!("CARGO_BIN_EXE_oak"))
        .arg("init")
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(again.status.code(), Some(1));
    assert!(
        stderr(&again).contains("oak.toml already exists"),
        "{}",
        stderr(&again)
    );

    let named = fixture.oak(&[
        "init",
        "@acme/other",
        "-C",
        dir.join("sub").to_str().unwrap(),
    ]);
    assert!(named.status.success(), "{}", stderr(&named));
    assert!(stdout(&named).ends_with("@acme/other\n"));
}

#[test]
fn add_and_remove_change_the_manifest_and_the_modules() {
    let fixture = Fixture::new();
    add_local(&fixture, "extra");
    let added = fixture.oak(&["add", "./libs/extra"]);
    assert!(added.status.success(), "{}", stderr(&added));
    assert!(
        stdout(&added).contains("Added extra 1.0.0\n"),
        "{}",
        stdout(&added)
    );
    assert!(
        stdout(&added).contains("Installed 2 packages"),
        "{}",
        stdout(&added)
    );
    assert!(fixture
        .project()
        .join("dryad_modules/extra/extra.dyd")
        .exists());
    assert!(fs::read_to_string(fixture.project().join("oak.toml"))
        .unwrap()
        .contains("extra = { path = \"./libs/extra\" }"));

    let again = fixture.oak(&["add", "./libs/extra"]);
    assert!(
        stdout(&again).contains("Updated extra 1.0.0\n"),
        "{}",
        stdout(&again)
    );

    let removed = fixture.oak(&["remove", "extra"]);
    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(
        stdout(&removed).ends_with("Removed extra\n"),
        "{}",
        stdout(&removed)
    );
    assert!(!fixture.project().join("dryad_modules/extra").exists());
    assert!(fixture.project().join("dryad_modules/greet").exists());

    let missing = fixture.oak(&["remove", "extra"]);
    assert_eq!(missing.status.code(), Some(1));
    assert_eq!(
        stderr(&missing),
        "error: extra is not a dependency of this project\n"
    );
}

#[test]
fn add_rejects_bad_specs_before_touching_anything() {
    let fixture = Fixture::new();
    let before = fs::read_to_string(fixture.project().join("oak.toml")).unwrap();
    let cases: [(&[&str], &str); 4] = [
        (&["add", "http://example.com/a"], "unsupported git URL"),
        (&["add", "bitbucket:a/b"], "unknown"),
        (
            &["add", "./libs/greet", "--tag", "v1"],
            "a local directory has no versions: --tag",
        ),
        (
            &["add", "github:a/b", "--tag", "v1", "--branch", "main"],
            "use only one of",
        ),
    ];
    for (args, message) in cases {
        let output = fixture.oak(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        assert!(
            stderr(&output).contains(message),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    assert_eq!(
        fs::read_to_string(fixture.project().join("oak.toml")).unwrap(),
        before
    );
}

#[test]
fn tree_and_why_read_the_lock() {
    let fixture = Fixture::new();
    let early = fixture.oak(&["tree"]);
    assert_eq!(early.status.code(), Some(1));
    assert_eq!(
        stderr(&early),
        "error: oak.lock does not exist: run `oak install` first\n"
    );

    fixture.oak(&["install"]);
    let tree = fixture.oak(&["tree"]);
    assert_eq!(stdout(&tree), "greet 0.2.0\n");
    let json = fixture.oak(&["tree", "--json"]);
    assert_eq!(
        stdout(&json),
        "[{\"dependencies\":[],\"name\":\"greet\",\"repeated\":false,\"version\":\"0.2.0\"}]\n"
    );
    let why = fixture.oak(&["why", "greet"]);
    assert_eq!(stdout(&why), "greet\n");
    let why_json = fixture.oak(&["why", "greet", "--json"]);
    assert_eq!(
        stdout(&why_json),
        "{\"package\":\"greet\",\"paths\":[[\"greet\"]]}\n"
    );
    let unknown = fixture.oak(&["why", "ghost"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert_eq!(stderr(&unknown), "error: ghost is not installed\n");
    let invalid = fixture.oak(&["why", "Not A Name"]);
    assert_eq!(invalid.status.code(), Some(2));
}

#[test]
fn update_installs_again_ignoring_the_lock() {
    let fixture = Fixture::new();
    fixture.oak(&["install"]);
    let update = fixture.oak(&["update"]);
    assert!(update.status.success(), "{}", stderr(&update));
    assert!(
        stdout(&update).starts_with("Resolving dependencies\n"),
        "{}",
        stdout(&update)
    );
}

#[test]
fn colour_is_off_in_a_pipe_and_can_be_forced() {
    let fixture = Fixture::new();
    let plain = fixture.oak(&["install"]);
    assert!(!stdout(&plain).contains('\x1b'), "{:?}", stdout(&plain));

    let forced = fixture.oak(&["--color", "always", "install", "--locked"]);
    let text = stdout(&forced);
    assert!(text.contains("\x1b[36m+\x1b[0m greet 0.2.0\n"), "{text:?}");
    assert!(
        text.contains("\x1b[36mInstalled\x1b[0m 1 package"),
        "{text:?}"
    );
    assert!(
        !text.contains('\r'),
        "no spinner without a terminal: {text:?}"
    );

    let never = fixture.oak(&["--color", "never", "install", "--locked"]);
    assert!(!stdout(&never).contains('\x1b'));
    let bad = fixture.oak(&["--color", "sometimes", "install"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn errors_are_painted_only_when_asked_and_stay_one_stream() {
    let fixture = Fixture::new();
    let output = fixture.oak(&["--color", "always", "install", "--locked"]);
    assert!(
        stderr(&output).starts_with("\x1b[1;31merror:\x1b[0m oak.lock does not exist"),
        "{:?}",
        stderr(&output)
    );
    assert!(stdout(&output).is_empty());
}

#[test]
fn a_name_needs_a_registry_and_says_how_to_set_one() {
    let fixture = Fixture::new();
    let output = fixture.oak(&["add", "@acme/math"]);
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(
        message.starts_with("error: no registry is configured"),
        "{message}"
    );
    assert!(message.contains("github:owner/repo"), "{message}");
}

#[test]
fn the_registry_setting_is_checked_and_named_in_errors() {
    let fixture = Fixture::new();
    let cases: [(&[&str], Option<&str>, &str); 4] = [
        (
            &["add", "geom", "--registry", "nonsense"],
            None,
            "error: --registry: invalid registry",
        ),
        (
            &["add", "geom"],
            Some("sparse+https://x.test/i"),
            "error: OAK_REGISTRY: registry",
        ),
        (
            &["add", "geom", "--registry", "x"],
            Some("nonsense"),
            "error: --registry: invalid registry",
        ),
        (
            &["add", "geom", "--registry="],
            None,
            "error: no registry is configured",
        ),
    ];
    for (args, environment, expected) in cases {
        let mut command = Command::new(env!("CARGO_BIN_EXE_oak"));
        command
            .args(args)
            .env("OAK_HOME", fixture.dir.path().join("home"))
            .current_dir(fixture.project());
        if let Some(value) = environment {
            command.env("OAK_REGISTRY", value);
        }
        let message = String::from_utf8_lossy(&command.output().unwrap().stderr).into_owned();
        assert!(message.starts_with(expected), "{args:?}: {message}");
    }
    // The manifest was never touched.
    assert!(!fs::read_to_string(fixture.project().join("oak.toml"))
        .unwrap()
        .contains("geom"));
}

#[test]
fn a_broken_config_file_is_an_error_only_when_a_name_is_added() {
    let fixture = Fixture::new();
    let home = fixture.dir.path().join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("config.toml"), "registry = 5\n").unwrap();
    let message = stderr(&fixture.oak(&["add", "geom"]));
    assert!(
        message.starts_with("error: ") && message.contains("config.toml"),
        "{message}"
    );
    // Paths, and installing, do not read it.
    assert_eq!(fixture.oak(&["install"]).status.code(), Some(0));
}
