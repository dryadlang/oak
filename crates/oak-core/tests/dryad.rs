//! A project installed by Oak is importable by the Dryad runtime.
//!
//! Needs a `dryad` binary: set `DRYAD_BIN` to it. Without it the tests are
//! skipped with a message, unless `OAK_REQUIRE_DRYAD` is set (as CI does), in
//! which case a missing binary is a failure.

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::*;
use oak_core::Mode;

fn dryad() -> Option<PathBuf> {
    match (
        std::env::var_os("DRYAD_BIN"),
        std::env::var_os("OAK_REQUIRE_DRYAD"),
    ) {
        (Some(path), _) => Some(PathBuf::from(path)),
        (None, None) => {
            eprintln!("skipped: set DRYAD_BIN to a dryad binary to run this test");
            None
        }
        (None, Some(_)) => panic!("OAK_REQUIRE_DRYAD is set but DRYAD_BIN is not"),
    }
}

/// Runs `main.dyd` in the project with extra flags; returns stdout.
fn run(world: &World, dryad: &PathBuf, flags: &[&str]) -> String {
    let output = Command::new(dryad)
        .args(flags)
        .arg("main.dyd")
        .current_dir(world.project_dir())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "dryad {flags:?} failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// `geom` (no scope) depends on `@acme/math` (scoped); the project imports `geom`.
fn project() -> World {
    let mut world = World::new();
    world.remote("acme-math").publish_raw(
        &[
            (
                "oak.toml",
                "[package]\nname = \"@acme/math\"\nversion = \"1.2.0\"\n",
            ),
            (
                "math.dyd",
                "export function Math_Double(x) { return x * 2; }\n",
            ),
        ],
        "v1.2.0",
    );
    world.remote("geom").publish_raw(
        &[
            (
                "oak.toml",
                &format!(
                    "[package]\nname = \"geom\"\nversion = \"0.3.0\"\n[dependencies]\n\"@acme/math\" = {{ git = \"{}\", version = \"^1\" }}\n",
                    url("acme-math")
                ),
            ),
            (
                "geom.dyd",
                "import { Math_Double } from \"@acme/math\";\nexport function Geom_Perimeter(side) { return Math_Double(side) * 2; }\n",
            ),
        ],
        "v0.3.0",
    );
    world.set_manifest(&World::dependency("geom", "^0.3"));
    std::fs::write(
        world.project_dir().join("main.dyd"),
        "import { Geom_Perimeter } from \"geom\";\nimport { Math_Double } from \"@acme/math\";\nprint(Geom_Perimeter(3));\nprint(Math_Double(4));\n",
    )
    .unwrap();
    world
}

#[test]
fn installed_packages_import_by_name_in_both_execution_tiers() {
    let Some(dryad) = dryad() else { return };
    let world = project();
    world.install(Mode::Normal).unwrap();
    assert_eq!(run(&world, &dryad, &[]), "12\n8\n");
    assert_eq!(run(&world, &dryad, &["--vm"]), "12\n8\n");
}

#[test]
fn a_locked_reinstall_still_runs() {
    let Some(dryad) = dryad() else { return };
    let world = project();
    world.install(Mode::Normal).unwrap();
    std::fs::remove_dir_all(world.modules()).unwrap();
    world.install(Mode::Locked).unwrap();
    assert_eq!(run(&world, &dryad, &[]), "12\n8\n");
}
