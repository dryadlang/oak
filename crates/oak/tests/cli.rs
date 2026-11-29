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
