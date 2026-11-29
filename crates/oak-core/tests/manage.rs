//! `init`, `add`, `remove` and reading the lock, against real git repositories.

mod common;

use std::fs;

use common::*;
use oak_core::{init, read_lock, EditError, InstallError, Mode, Origin, Project, SelectorFlags};
use oak_spec::Selector;

fn manifest(world: &World) -> String {
    fs::read_to_string(world.project_dir().join("oak.toml")).unwrap()
}

fn origin(spec: &str, flags: &SelectorFlags) -> Origin {
    oak_core::parse_origin(spec, flags).unwrap()
}

fn add(world: &World, spec: &str, flags: &SelectorFlags) -> Result<oak_core::Added, InstallError> {
    world.installer().add(&origin(spec, flags), &mut |_| {})
}

fn no_flags() -> SelectorFlags {
    SelectorFlags::default()
}

/// math 1.0.0 and 1.2.0, and an empty project.
fn world_with_math() -> World {
    let mut world = World::new();
    let math = world.remote("math");
    math.publish("math", "1.0.0", &[]);
    math.publish("math", "1.2.0", &[]);
    world.set_manifest("");
    world
}

#[test]
fn adding_with_no_revision_takes_the_newest_version() {
    let world = world_with_math();
    let added = add(&world, &url("math"), &no_flags()).unwrap();
    assert_eq!(added.name.to_string(), "math");
    assert_eq!(added.version.to_string(), "1.2.0");
    assert!(!added.replaced);
    assert_eq!(added.report.linked, 1);
    assert!(manifest(&world).ends_with(&format!(
        "math = {{ git = \"{}\", version = \"^1.2.0\" }}\n",
        url("math")
    )));
    assert_eq!(
        read(&world.modules().join("math/math.dyd")),
        "export let version = \"1.2.0\";\n"
    );
    assert!(world.lock().contains("version = \"1.2.0\""));
}

#[test]
fn a_given_revision_is_kept_as_written() {
    let cases = [
        (
            SelectorFlags {
                version: Some("^1.0".into()),
                ..no_flags()
            },
            "version = \"^1.0\"",
            "1.2.0",
        ),
        (
            SelectorFlags {
                tag: Some("v1.0.0".into()),
                ..no_flags()
            },
            "tag = \"v1.0.0\"",
            "1.0.0",
        ),
        (
            SelectorFlags {
                branch: Some("main".into()),
                ..no_flags()
            },
            "branch = \"main\"",
            "1.2.0",
        ),
    ];
    for (flags, written, version) in cases {
        let world = world_with_math();
        let added = add(&world, &url("math"), &flags).unwrap();
        assert!(
            manifest(&world).contains(written),
            "{written}: {}",
            manifest(&world)
        );
        assert_eq!(added.version.to_string(), version, "{written}");
    }
}

#[test]
fn the_name_comes_from_the_package_not_from_the_url() {
    let mut world = World::new();
    world.remote("some-repo").publish_as(
        "@acme/tool",
        "0.3.0",
        &[],
        "v0.3.0",
        &[("tool.dyd", "x")],
    );
    world.set_manifest("");
    let added = add(&world, &url("some-repo"), &no_flags()).unwrap();
    assert_eq!(added.name.to_string(), "@acme/tool");
    assert!(manifest(&world).contains("\"@acme/tool\" = {"));
    assert!(world.modules().join("@acme/tool/tool.dyd").exists());
}

#[test]
fn adding_again_replaces_the_entry_and_keeps_the_comments() {
    let world = world_with_math();
    fs::write(
        world.project_dir().join("oak.toml"),
        format!(
            "# my app\n[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n# maths\nmath = {{ git = \"{}\", version = \"^1.0\" }}   # old range\n",
            url("math")
        ),
    )
    .unwrap();
    let added = add(&world, &url("math"), &no_flags()).unwrap();
    assert!(added.replaced);
    let text = manifest(&world);
    assert!(text.starts_with("# my app\n"), "{text}");
    assert!(text.contains("# maths\nmath = { git = "), "{text}");
    assert!(
        text.contains("version = \"^1.2.0\" }   # old range"),
        "{text}"
    );
    assert_eq!(text.matches("math =").count(), 1);
}

#[test]
fn a_failed_add_leaves_the_project_as_it_was() {
    let mut world = World::new();
    world.remote("a").publish("a", "1.0.0", &[("c", "^1")]);
    world.remote("b").publish("b", "1.0.0", &[("c", "^2")]);
    let c = world.remote("c");
    c.publish("c", "1.0.0", &[]);
    c.publish("c", "2.0.0", &[]);
    world.set_manifest(&World::dependency("a", "1"));
    add_ok(&world);
    let (manifest_before, lock_before) = (manifest(&world), world.lock());

    let error = add(&world, &url("b"), &no_flags()).unwrap_err();
    assert!(
        error.to_string().starts_with("no version of c satisfies"),
        "{error}"
    );
    assert_eq!(manifest(&world), manifest_before);
    assert_eq!(world.lock(), lock_before);
    assert!(!world.modules().join("b").exists());
}

fn add_ok(world: &World) {
    world.install(oak_core::Mode::Normal).unwrap();
}

#[test]
fn a_repository_without_version_tags_asks_for_a_revision() {
    let mut world = World::new();
    world.remote("raw").publish_raw(
        &[(
            "oak.toml",
            "[package]\nname = \"raw\"\nversion = \"0.1.0\"\n",
        )],
        "not-a-version",
    );
    world.set_manifest("");
    let before = manifest(&world);
    let error = add(&world, &url("raw"), &no_flags()).unwrap_err();
    assert!(
        error.to_string().contains("has no version tags") && error.to_string().contains("--branch"),
        "{error}"
    );
    assert_eq!(manifest(&world), before);

    let flags = SelectorFlags {
        branch: Some("main".into()),
        ..no_flags()
    };
    let added = add(&world, &url("raw"), &flags).unwrap();
    assert_eq!(added.version.to_string(), "0.1.0");
}

#[test]
fn a_missing_tag_or_repository_is_reported() {
    let world = world_with_math();
    let flags = SelectorFlags {
        tag: Some("v9".into()),
        ..no_flags()
    };
    let error = add(&world, &url("math"), &flags).unwrap_err();
    assert!(error.to_string().contains("v9"), "{error}");
    let error = add(&world, &url("ghost"), &no_flags()).unwrap_err();
    assert!(
        error.to_string().contains("git ls-remote failed"),
        "{error}"
    );
}

#[test]
fn a_local_directory_is_added_by_path() {
    let world = World::new();
    let local = world.project_dir().join("libs/local");
    fs::create_dir_all(&local).unwrap();
    fs::write(
        local.join("oak.toml"),
        "[package]\nname = \"local\"\nversion = \"0.2.0\"\n",
    )
    .unwrap();
    fs::write(local.join("local.dyd"), "v1").unwrap();
    world.set_manifest("");
    let added = add(&world, "./libs/local", &no_flags()).unwrap();
    assert_eq!(
        (added.name.to_string(), added.version.to_string()),
        ("local".into(), "0.2.0".into())
    );
    assert!(manifest(&world).contains("local = { path = \"./libs/local\" }"));
    assert_eq!(read(&world.modules().join("local/local.dyd")), "v1");

    let error = add(&world, "./libs/nothing", &no_flags()).unwrap_err();
    assert!(error.to_string().contains("has no oak.toml"), "{error}");
}

#[test]
fn adding_to_a_directory_without_a_project_fails() {
    let world = World::new();
    let error = add(&world, "./x", &no_flags()).unwrap_err();
    assert!(matches!(error, InstallError::NoManifest(_)), "{error}");
}

#[test]
fn a_package_cannot_depend_on_itself() {
    let mut world = World::new();
    world.remote("app").publish("app", "1.0.0", &[]);
    world.set_manifest("");
    let before = manifest(&world);
    let error = add(&world, &url("app"), &no_flags()).unwrap_err();
    assert!(
        matches!(error, InstallError::Edit(EditError::Invalid(_))),
        "{error}"
    );
    assert_eq!(manifest(&world), before);
}

#[test]
fn removing_deletes_the_entry_the_package_and_its_lock_entries() {
    let mut world = World::new();
    world.remote("math").publish("math", "1.0.0", &[]);
    world
        .remote("geom")
        .publish("geom", "0.3.0", &[("math", "^1")]);
    world.set_manifest(&format!(
        "{}{}",
        World::dependency("geom", "^0.3"),
        World::dependency("math", "1")
    ));
    world.install(Mode::Normal).unwrap();

    world
        .installer()
        .remove(&"geom".parse().unwrap(), &mut |_| {})
        .unwrap();
    assert!(!manifest(&world).contains("geom"));
    assert!(!world.modules().join("geom").exists());
    assert!(
        world.modules().join("math").exists(),
        "math is still required directly"
    );
    assert!(!world.lock().contains("geom"));

    world
        .installer()
        .remove(&"math".parse().unwrap(), &mut |_| {})
        .unwrap();
    assert!(!world.modules().join("math").exists());
    assert!(!world.lock().contains("[[package]]"));
}

#[test]
fn removing_what_is_not_a_dependency_changes_nothing() {
    let world = world_with_math();
    let before = manifest(&world);
    let error = world
        .installer()
        .remove(&"math".parse().unwrap(), &mut |_| {})
        .unwrap_err();
    assert!(
        matches!(error, InstallError::Edit(EditError::NotADependency(_))),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "math is not a dependency of this project"
    );
    assert_eq!(manifest(&world), before);
}

#[test]
fn init_creates_a_valid_manifest_once() {
    let world = World::new();
    let project = Project::new(world.root.path().join("fresh/project"));
    init(&project, &"@me/thing".parse().unwrap()).unwrap();
    let text = fs::read_to_string(project.manifest_path()).unwrap();
    assert!(
        text.contains("name = \"@me/thing\"") && text.contains("[dependencies]"),
        "{text}"
    );
    let error = init(&project, &"other".parse().unwrap()).unwrap_err();
    assert!(matches!(error, InstallError::AlreadyExists(_)), "{error}");
    assert_eq!(fs::read_to_string(project.manifest_path()).unwrap(), text);
    assert!(!project.dir().join("oak.toml.oak-new").exists());
}

#[test]
fn the_lock_is_read_back_or_reported_missing() {
    let mut world = World::new();
    world.remote("math").publish("math", "1.0.0", &[]);
    world.set_manifest(&World::dependency("math", "1"));
    let project = Project::new(world.project_dir());
    assert!(matches!(read_lock(&project), Err(InstallError::NoLock)));
    world.install(Mode::Normal).unwrap();
    let lock = read_lock(&project).unwrap();
    assert_eq!(lock.packages.len(), 1);
    fs::write(project.lock_path(), "version = 9\n").unwrap();
    assert!(read_lock(&project)
        .unwrap_err()
        .to_string()
        .contains("delete it"));
}

#[test]
fn selectors_survive_the_round_trip_through_the_manifest() {
    let world = world_with_math();
    let flags = SelectorFlags {
        rev: Some(world.remotes[0].1.git(&["rev-parse", "HEAD"])),
        ..no_flags()
    };
    add(&world, &url("math"), &flags).unwrap();
    let parsed = oak_spec::Manifest::parse(&manifest(&world)).unwrap();
    let dependency = &parsed.dependencies[&"math".parse().unwrap()];
    assert!(matches!(
        &dependency.source,
        oak_spec::Source::Git {
            selector: Selector::Rev(_),
            ..
        }
    ));
}
