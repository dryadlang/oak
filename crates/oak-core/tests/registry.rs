//! Adding a package by name, against real git repositories: a registry and the
//! packages it lists.

mod common;

use std::fs;

use common::*;
use oak_core::{Event, InstallError, Mode, Origin, SelectorFlags};
use oak_registry::GitIndex;
use oak_spec::Selector;

const REGISTRY: &str = "registry";

/// A world with a registry listing `listed` as `(name, repository url name)`.
fn world_with_registry(listed: &[(&str, &str)]) -> World {
    let mut world = World::new();
    let mut files = vec![("registry.toml".to_owned(), "version = 1\n".to_owned())];
    for (name, repository) in listed {
        let path = oak_spec::registry_entry_path(&name.parse().unwrap());
        files.push((path, format!("repository = \"{}\"\n", url(repository))));
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect();
    world.remote(REGISTRY).publish_raw(&files, "registry-1");
    world
}

fn with_registry(world: &World) -> oak_core::Installer {
    let home = world.root.path().join("home");
    let index = GitIndex::new(url(REGISTRY), &home, world.git_options());
    world.installer().with_registry(Box::new(index))
}

fn name_origin(spec: &str) -> Origin {
    oak_core::parse_origin(spec, &SelectorFlags::default()).unwrap()
}

fn manifest(world: &World) -> String {
    fs::read_to_string(world.project_dir().join("oak.toml")).unwrap()
}

fn start(world: &World) {
    world.set_manifest("");
}

#[test]
fn a_name_is_resolved_and_the_repository_is_what_is_written() {
    let mut world = world_with_registry(&[("@acme/math", "acme-math"), ("geom", "geom")]);
    world
        .remote("acme-math")
        .publish("@acme/math", "1.2.0", &[]);
    world.remote("geom").publish("geom", "0.3.0", &[]);
    start(&world);

    let mut events = Vec::new();
    let added = with_registry(&world)
        .add(&name_origin("@acme/math"), &mut |event| events.push(event))
        .unwrap();
    assert_eq!(added.name.to_string(), "@acme/math");
    assert_eq!(added.version.to_string(), "1.2.0");
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::LookingUp { name } if name.to_string() == "@acme/math")));

    let text = manifest(&world);
    assert!(text.contains(&url("acme-math")), "{text}");
    assert!(
        !text.contains(REGISTRY),
        "the registry is not recorded: {text}"
    );
    with_registry(&world)
        .add(&name_origin("geom"), &mut |_| {})
        .unwrap();
    assert!(world.modules().join("geom").exists());
}

#[test]
fn installing_afterwards_never_needs_the_registry() {
    let mut world = world_with_registry(&[("geom", "geom")]);
    world.remote("geom").publish("geom", "0.3.0", &[]);
    start(&world);
    with_registry(&world)
        .add(&name_origin("geom"), &mut |_| {})
        .unwrap();

    // The registry disappears: a plain installer, without one, still installs.
    world.remotes.retain(|(name, _)| name != REGISTRY);
    world.wipe_store();
    fs::remove_dir_all(world.modules()).unwrap();
    let (report, _) = world.install(Mode::Locked).unwrap();
    assert_eq!(report.packages, 1);
    assert!(world.modules().join("geom").exists());
}

#[test]
fn a_range_or_a_flag_selects_the_version() {
    let mut world = world_with_registry(&[("geom", "geom")]);
    let geom = world.remote("geom");
    geom.publish("geom", "1.0.0", &[]);
    geom.publish("geom", "2.0.0", &[]);
    start(&world);

    let added = with_registry(&world)
        .add(&name_origin("geom@^1"), &mut |_| {})
        .unwrap();
    assert_eq!(added.version.to_string(), "1.0.0");

    let flags = SelectorFlags {
        tag: Some("v2.0.0".into()),
        ..SelectorFlags::default()
    };
    let origin = oak_core::parse_origin("geom", &flags).unwrap();
    assert!(matches!(
        &origin,
        Origin::Name {
            selector: Some(Selector::Tag(_)),
            ..
        }
    ));
    let added = with_registry(&world).add(&origin, &mut |_| {}).unwrap();
    assert_eq!(added.version.to_string(), "2.0.0");
}

#[test]
fn a_name_the_registry_does_not_list_says_what_to_do_instead() {
    let world = world_with_registry(&[]);
    start(&world);
    let before = manifest(&world);
    let error = with_registry(&world)
        .add(&name_origin("geom"), &mut |_| {})
        .unwrap_err();
    assert!(matches!(error, InstallError::NotInRegistry(_)), "{error}");
    assert!(error.to_string().contains("github:owner/repo"), "{error}");
    assert_eq!(manifest(&world), before);
}

#[test]
fn without_a_registry_a_name_cannot_be_added() {
    let world = world_with_registry(&[("geom", "geom")]);
    start(&world);
    let error = world
        .installer()
        .add(&name_origin("geom"), &mut |_| {})
        .unwrap_err();
    assert!(matches!(error, InstallError::NoRegistry(_)), "{error}");
    assert!(
        error.to_string().contains("no registry is configured"),
        "{error}"
    );
}

#[test]
fn a_repository_that_is_another_package_is_refused_and_nothing_changes() {
    let mut world = world_with_registry(&[("geom", "geom")]);
    world.remote("geom").publish("other", "1.0.0", &[]);
    start(&world);
    let before = manifest(&world);
    let error = with_registry(&world)
        .add(&name_origin("geom"), &mut |_| {})
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("geom") && message.contains("other"),
        "{message}"
    );
    assert_eq!(manifest(&world), before);
}

#[test]
fn a_stale_registry_copy_is_used_with_a_warning() {
    let mut world = world_with_registry(&[("geom", "geom")]);
    world.remote("geom").publish("geom", "0.3.0", &[]);
    start(&world);
    with_registry(&world)
        .add(&name_origin("geom"), &mut |_| {})
        .unwrap();

    // Remove it and add again with the registry unreachable, but already copied.
    with_registry(&world)
        .remove(&"geom".parse().unwrap(), &mut |_| {})
        .unwrap();
    world.remotes.retain(|(name, _)| name != REGISTRY);
    let mut events = Vec::new();
    let result = with_registry(&world).add(&name_origin("geom"), &mut |e| events.push(e));
    assert!(
        result.is_ok(),
        "the earlier copy of the registry still answers: {result:?}"
    );
    assert!(events.iter().any(|e| matches!(e, Event::Warning { message } if message.contains("last successful update"))), "{events:?}");
}
