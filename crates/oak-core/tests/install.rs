//! End-to-end installs with real git repositories.
//!
//! Each "remote" is a local git repository standing in for
//! `https://example.test/<name>`: git's `insteadOf` rewrites the URL to the
//! directory, and the `file` transport is allowed for these tests only.

mod common;

use std::fs;

use common::*;
use oak_core::{Event, InstallError, Mode, Report};

#[test]
fn a_fresh_install_resolves_fetches_locks_and_links() {
    let world = standard();
    let (report, events) = world.install(Mode::Normal).unwrap();
    assert_eq!(
        report,
        Report {
            lock_written: true,
            packages: 2,
            fetched: 2,
            cached: 0,
            linked: 2,
            removed: 0
        }
    );
    assert_eq!(
        read(&world.modules().join("geom/geom.dyd")),
        "export let version = \"0.3.0\";\n"
    );
    assert_eq!(
        read(&world.modules().join("math/math.dyd")),
        "export let version = \"1.2.0\";\n"
    );
    assert!(world.modules().join(".oak-state.toml").exists());
    assert_eq!(events.first(), Some(&Event::Resolving));
    assert!(events.contains(&Event::LockWritten));
    assert_eq!(linked(&events), ["geom 0.3.0", "math 1.2.0"]);

    let lock = world.lock();
    assert!(
        lock.contains("[requires]")
            && lock.contains("geom = \"^0.3 from https://example.test/geom\""),
        "{lock}"
    );
    assert!(
        lock.contains("name = \"math\"\nversion = \"1.2.0\""),
        "{lock}"
    );
    assert!(lock.contains("dependencies = [\"math\"]"), "{lock}");
    assert!(lock.matches("checksum = \"sha256:").count() == 2, "{lock}");
}

#[test]
fn installing_again_changes_nothing_and_fetches_nothing() {
    let world = standard();
    world.install(Mode::Normal).unwrap();
    let before = world.lock();
    fs::write(world.modules().join("geom/marker"), "kept").unwrap();
    let (report, events) = world.install(Mode::Normal).unwrap();
    assert_eq!(
        report,
        Report {
            lock_written: false,
            packages: 2,
            fetched: 0,
            cached: 2,
            linked: 0,
            removed: 0
        }
    );
    assert_eq!(world.lock(), before);
    assert!(!events.contains(&Event::Resolving));
    assert!(linked(&events).is_empty());
    assert_eq!(read(&world.modules().join("geom/marker")), "kept");
}

#[test]
fn a_new_release_does_not_move_locked_versions_until_update() {
    let world = standard();
    world.install(Mode::Normal).unwrap();
    world.remotes[0].1.publish("math", "1.3.0", &[]);
    world.install(Mode::Normal).unwrap();
    assert!(world.lock().contains("version = \"1.2.0\""));
    let (report, events) = world.install(Mode::Update).unwrap();
    assert!(events.contains(&Event::Resolving));
    assert_eq!(report.linked, 1);
    assert_eq!(
        read(&world.modules().join("math/math.dyd")),
        "export let version = \"1.3.0\";\n"
    );
    assert!(world.lock().contains("version = \"1.3.0\""));
}

#[test]
fn a_changed_manifest_resolves_again_but_keeps_what_still_fits() {
    let mut world = standard();
    world.install(Mode::Normal).unwrap();
    world.remotes[0].1.publish("math", "1.3.0", &[]);
    let color = world.remote("color");
    color.publish("color", "0.1.0", &[]);
    world.set_manifest(&format!(
        "{}{}",
        World::dependency("geom", "^0.3"),
        World::dependency("color", "^0.1")
    ));
    let (report, events) = world.install(Mode::Normal).unwrap();
    assert!(events.contains(&Event::Resolving));
    assert_eq!(report.packages, 3);
    assert_eq!(
        read(&world.modules().join("math/math.dyd")),
        "export let version = \"1.2.0\";\n",
        "locked math stays"
    );
    assert!(world.modules().join("color/color.dyd").exists());
}

#[test]
fn removing_a_dependency_removes_its_package_and_leaves_foreign_files() {
    let mut world = standard();
    let color = world.remote("color");
    color.publish("color", "0.1.0", &[]);
    world.set_manifest(&format!(
        "{}{}",
        World::dependency("geom", "^0.3"),
        World::dependency("color", "^0.1")
    ));
    world.install(Mode::Normal).unwrap();
    fs::create_dir_all(world.modules().join("foreign")).unwrap();
    fs::write(world.modules().join("foreign/lib.dyd"), "mine").unwrap();
    world.set_manifest(&World::dependency("geom", "^0.3"));
    let (report, events) = world.install(Mode::Normal).unwrap();
    assert_eq!(report.removed, 1);
    assert!(events.contains(&Event::Removed {
        name: "color".parse().unwrap()
    }));
    assert!(!world.modules().join("color").exists());
    assert_eq!(read(&world.modules().join("foreign/lib.dyd")), "mine");
    assert!(!world.lock().contains("color"));
}

#[test]
fn locked_mode_installs_from_the_lock_and_never_writes_it() {
    let world = standard();
    world.install(Mode::Normal).unwrap();
    fs::remove_dir_all(world.modules()).unwrap();
    let before = world.lock();
    let (report, events) = world.install(Mode::Locked).unwrap();
    assert_eq!(report.linked, 2);
    assert!(!events.contains(&Event::Resolving));
    assert_eq!(world.lock(), before);
}

#[test]
fn locked_mode_refuses_a_missing_or_stale_lock_and_touches_nothing() {
    let world = standard();
    assert!(matches!(
        world.install(Mode::Locked),
        Err(InstallError::LockMissing)
    ));
    assert!(!world.modules().exists());
    world.install(Mode::Normal).unwrap();
    world.set_manifest(&World::dependency("geom", "^0.3, <0.3.5"));
    let error = world.install(Mode::Locked).unwrap_err();
    assert!(
        matches!(&error, InstallError::LockOutOfDate(reason) if reason == "geom changed"),
        "{error}"
    );
    assert!(error.to_string().contains("--locked"));
}

#[test]
fn a_damaged_store_entry_is_repaired() {
    let world = standard();
    world.install(Mode::Normal).unwrap();
    let store = world.store();
    let hash = store.list().unwrap()[0];
    let file = fs::read_dir(store.entry_path(&hash))
        .unwrap()
        .filter_map(Result::ok)
        .find(|e| e.path().extension().is_some_and(|x| x == "dyd"))
        .unwrap()
        .path();
    oak_tree::make_writable(&store.entry_path(&hash)).unwrap();
    fs::write(&file, "tampered").unwrap();
    fs::remove_dir_all(world.modules()).unwrap();
    let (_, events) = world.install(Mode::Locked).unwrap();
    assert!(
        events.iter().any(|e| matches!(e, Event::Repaired { .. })),
        "{events:?}"
    );
    assert!(store.verify(&hash).is_ok());
    assert!(!read(&world.modules().join("math/math.dyd")).contains("tampered"));
    assert!(!read(&world.modules().join("geom/geom.dyd")).contains("tampered"));
}

#[test]
fn the_lock_pins_commits_so_a_moved_tag_changes_nothing() {
    let world = standard();
    world.install(Mode::Normal).unwrap();
    // A compromised remote moves v1.2.0 to a commit with different files.
    world.remotes[0].1.publish_as(
        "math",
        "1.2.0",
        &[],
        "v1.2.0",
        &[("math.dyd", "export let version = \"evil\";\n")],
    );
    fs::remove_dir_all(world.modules()).unwrap();
    world.wipe_store();
    world.install(Mode::Locked).unwrap();
    assert_eq!(
        read(&world.modules().join("math/math.dyd")),
        "export let version = \"1.2.0\";\n"
    );
}

#[test]
fn a_pinned_commit_with_the_wrong_content_is_a_checksum_mismatch() {
    let world = standard();
    world.install(Mode::Normal).unwrap();
    let lock = world.lock();
    let hash_line = lock
        .lines()
        .find(|l| l.starts_with("checksum"))
        .unwrap()
        .to_owned();
    let forged = lock.replacen(
        &hash_line,
        &format!("checksum = \"sha256:{}\"", "0".repeat(64)),
        1,
    );
    fs::write(world.project_dir().join("oak.lock"), forged).unwrap();
    fs::remove_dir_all(world.modules()).unwrap();
    world.wipe_store();
    let error = world.install(Mode::Locked).unwrap_err();
    assert!(error.to_string().contains("checksum mismatch"), "{error}");
    assert!(!world.modules().join("geom").exists() || !world.modules().join("math").exists());
}

fn install_error(world: &World, mode: Mode) -> String {
    world.install(mode).unwrap_err().to_string()
}

#[test]
fn a_package_that_declares_another_name_is_rejected() {
    let mut world = World::new();
    world
        .remote("math")
        .publish_as("other", "1.0.0", &[], "v1.0.0", &[]);
    world.set_manifest(&World::dependency("math", "1"));
    let message = install_error(&world, Mode::Normal);
    assert!(
        message.contains("is named other in its oak.toml, but it is used as math"),
        "{message}"
    );
    assert!(!world.modules().join("math").exists());
}

#[test]
fn a_tag_and_the_version_inside_must_agree() {
    let mut world = World::new();
    world
        .remote("math")
        .publish_as("math", "1.9.0", &[], "v1.2.0", &[]);
    world.set_manifest(&World::dependency("math", "1"));
    let message = install_error(&world, Mode::Normal);
    assert!(
        message.contains("declares version 1.9.0 in its oak.toml, but is tagged 1.2.0"),
        "{message}"
    );
}

#[test]
fn a_repository_without_an_oak_toml_is_not_a_package() {
    let mut world = World::new();
    world
        .remote("math")
        .publish_raw(&[("math.dyd", "x")], "v1.0.0");
    world.set_manifest(&World::dependency("math", "1"));
    let message = install_error(&world, Mode::Normal);
    assert!(
        message.contains("has no oak.toml, so it is not an Oak package"),
        "{message}"
    );
}

#[test]
fn only_the_project_may_use_path_dependencies() {
    let mut world = World::new();
    let manifest = "[package]\nname = \"math\"\nversion = \"1.0.0\"\n[dependencies]\nlocal = { path = \"../local\" }\n";
    world
        .remote("math")
        .publish_raw(&[("oak.toml", manifest)], "v1.0.0");
    world.set_manifest(&World::dependency("math", "1"));
    let message = install_error(&world, Mode::Normal);
    assert!(
        message.contains(
            "math depends on local by path: only the project itself may use path dependencies"
        ),
        "{message}"
    );
}

#[test]
fn a_conflict_is_explained() {
    let mut world = World::new();
    world.remote("a").publish("a", "1.0.0", &[("c", "^1")]);
    world.remote("b").publish("b", "1.0.0", &[("c", "^2")]);
    let c = world.remote("c");
    c.publish("c", "1.0.0", &[]);
    c.publish("c", "2.0.0", &[]);
    world.set_manifest(&format!(
        "{}{}",
        World::dependency("a", "1"),
        World::dependency("b", "1")
    ));
    let message = install_error(&world, Mode::Normal);
    assert!(
        message.starts_with("no version of c satisfies every requirement"),
        "{message}"
    );
    assert!(
        message.contains("a 1.0.0 requires ^1 from https://example.test/c: 1.0.0"),
        "{message}"
    );
    assert!(
        message.contains("b 1.0.0 requires ^2 from https://example.test/c: 2.0.0"),
        "{message}"
    );
    assert!(
        !world.project_dir().join("oak.lock").exists(),
        "a failed resolution writes no lock"
    );
}

#[test]
fn a_repository_that_cannot_be_reached_is_a_git_error() {
    let world = World::new();
    world.set_manifest(&World::dependency("ghost", "1"));
    let message = install_error(&world, Mode::Normal);
    assert!(message.contains("git ls-remote failed"), "{message}");
}

#[test]
fn path_dependencies_are_linked_and_followed() {
    let world = World::new();
    let local = world.project_dir().join("libs/local");
    fs::create_dir_all(&local).unwrap();
    fs::write(
        local.join("oak.toml"),
        "[package]\nname = \"local\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(local.join("local.dyd"), "v1").unwrap();
    world.set_manifest("local = { path = \"libs/local\" }\n");
    let (report, _) = world.install(Mode::Normal).unwrap();
    assert_eq!((report.fetched, report.cached, report.linked), (0, 0, 1));
    assert_eq!(read(&world.modules().join("local/local.dyd")), "v1");
    let lock = world.lock();
    assert!(
        lock.contains("source = \"path+libs/local\"") && !lock.contains("checksum"),
        "{lock}"
    );
    assert!(lock.contains("local = \"path libs/local\""), "{lock}");

    fs::write(local.join("local.dyd"), "v2").unwrap();
    let (report, _) = world.install(Mode::Locked).unwrap();
    assert_eq!(
        report.linked, 1,
        "a local directory is installed again every time"
    );
    assert_eq!(read(&world.modules().join("local/local.dyd")), "v2");
}

#[test]
fn project_file_problems_are_reported_with_the_file() {
    let world = World::new();
    let message = install_error(&world, Mode::Normal);
    assert!(message.contains("oak.toml not found"), "{message}");
    fs::write(
        world.project_dir().join("oak.toml"),
        "[package]\nname = \"Bad Name\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    let message = install_error(&world, Mode::Normal);
    assert!(
        message.contains("oak.toml") && message.contains("package.name"),
        "{message}"
    );
    world.set_manifest("");
    fs::write(world.project_dir().join("oak.lock"), "version = 9\n").unwrap();
    let message = install_error(&world, Mode::Normal);
    assert!(
        message.contains("oak.lock") && message.contains("delete it to resolve again"),
        "{message}"
    );
}

#[test]
fn a_project_without_dependencies_installs_nothing() {
    let world = World::new();
    world.set_manifest("");
    let (report, _) = world.install(Mode::Normal).unwrap();
    assert_eq!(report.packages, 0);
    assert!(world.modules().is_dir());
}

#[test]
fn tag_and_branch_dependencies_take_their_version_from_the_package() {
    let mut world = World::new();
    let tools = world.remote("tools");
    tools.publish("tools", "1.0.0", &[]);
    tools.publish("tools", "1.1.0", &[]);
    let edge = world.remote("edge");
    edge.publish("edge", "0.5.0", &[]);
    world.set_manifest(&format!(
        "tools = {{ git = \"{}\", tag = \"v1.0.0\" }}\nedge = {{ git = \"{}\", branch = \"main\" }}\n",
        url("tools"),
        url("edge")
    ));
    let (report, events) = world.install(Mode::Normal).unwrap();
    assert_eq!(report.packages, 2);
    assert_eq!(linked(&events), ["edge 0.5.0", "tools 1.0.0"]);
    assert_eq!(
        read(&world.modules().join("tools/tools.dyd")),
        "export let version = \"1.0.0\";\n"
    );
    let lock = world.lock();
    assert!(
        lock.contains("tools = \"tag v1.0.0 from https://example.test/tools\""),
        "{lock}"
    );
    assert!(
        lock.contains("edge = \"branch main from https://example.test/edge\""),
        "{lock}"
    );
}

#[test]
fn changing_the_tag_in_the_manifest_is_noticed() {
    let mut world = World::new();
    let tools = world.remote("tools");
    tools.publish("tools", "1.0.0", &[]);
    tools.publish("tools", "1.1.0", &[]);
    let with_tag = |tag: &str| {
        format!(
            "tools = {{ git = \"{}\", tag = \"{tag}\" }}\n",
            url("tools")
        )
    };
    world.set_manifest(&with_tag("v1.0.0"));
    world.install(Mode::Normal).unwrap();
    world.set_manifest(&with_tag("v1.1.0"));
    assert!(matches!(
        world.install(Mode::Locked),
        Err(InstallError::LockOutOfDate(_))
    ));
    world.install(Mode::Normal).unwrap();
    assert_eq!(
        read(&world.modules().join("tools/tools.dyd")),
        "export let version = \"1.1.0\";\n"
    );
}

#[test]
fn a_package_is_replaced_completely_when_its_version_changes() {
    let mut world = World::new();
    let math = world.remote("math");
    math.publish_as(
        "math",
        "1.0.0",
        &[],
        "v1.0.0",
        &[("old.dyd", "gone in 1.1")],
    );
    world.set_manifest(&World::dependency("math", "1"));
    world.install(Mode::Normal).unwrap();
    assert!(world.modules().join("math/old.dyd").exists());
    world.remotes[0].1.git(&["rm", "--quiet", "old.dyd"]);
    world.remotes[0].1.publish("math", "1.1.0", &[]);
    world.install(Mode::Update).unwrap();
    assert!(!world.modules().join("math/old.dyd").exists());
    assert!(world.modules().join("math/math.dyd").exists());
}

fn fetching(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Fetching {
                name,
                position,
                total,
                ..
            } => Some(format!("{name} {position}/{total}")),
            _ => None,
        })
        .collect()
}

#[test]
fn fetches_are_announced_in_order_and_only_when_needed() {
    let world = standard();
    let (_, events) = world.install(Mode::Normal).unwrap();
    assert_eq!(fetching(&events), ["geom 1/2", "math 2/2"]);
    // Each announcement comes before the package is reported stored.
    let position = |wanted: &Event| events.iter().position(|e| e == wanted).unwrap();
    let announced = position(
        &events[events
            .iter()
            .position(|e| matches!(e, Event::Fetching { .. }))
            .unwrap()],
    );
    let stored = events
        .iter()
        .position(|e| matches!(e, Event::Stored { .. }))
        .unwrap();
    assert!(announced < stored);
    // Linking is announced once, after everything is stored and before anything is linked.
    let linking = events.iter().position(|e| *e == Event::Linking).unwrap();
    assert_eq!(events.iter().filter(|e| **e == Event::Linking).count(), 1);
    assert!(
        events
            .iter()
            .rposition(|e| matches!(e, Event::Stored { .. }))
            .unwrap()
            < linking
    );
    assert!(
        linking
            < events
                .iter()
                .position(|e| matches!(e, Event::Linked { .. }))
                .unwrap()
    );

    let (_, again) = world.install(Mode::Normal).unwrap();
    assert!(fetching(&again).is_empty(), "{again:?}");
    assert_eq!(again.iter().filter(|e| **e == Event::Linking).count(), 1);
}
