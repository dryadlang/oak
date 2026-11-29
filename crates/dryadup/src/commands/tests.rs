use super::*;
use crate::testing::FakeSource;

fn target() -> Target {
    Target::from_parts("linux", "x86_64").unwrap()
}

struct World {
    dir: tempfile::TempDir,
    source: FakeSource,
}

impl World {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            source: FakeSource::default(),
        }
    }

    fn ctx(&self) -> Context<'_> {
        let home = Home::new(self.dir.path().join("dryad"));
        let path_var = format!("/usr/bin:{}", home.bin().display());
        Context {
            home,
            source: &self.source,
            target: target(),
            shell: Shell::Bash,
            user_home: self.dir.path().join("user"),
            path_var,
        }
    }

    fn publish(&mut self, component: Component, versions: &[&str]) {
        for version in versions {
            self.source.publish(component, version, &target());
        }
    }
}

fn text(out: Vec<u8>) -> String {
    String::from_utf8(out).unwrap()
}

fn run(f: impl FnOnce(&mut Vec<u8>) -> Result<(), Error>) -> String {
    let mut out = Vec::new();
    f(&mut out).unwrap();
    text(out)
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn specs_name_a_tool_and_optionally_a_version() {
    let ok = |s: &str| parse_spec(s).unwrap();
    assert_eq!(ok("dryad"), (Component::Dryad, Selector::Latest));
    assert_eq!(ok("oak@latest"), (Component::Oak, Selector::Latest));
    assert_eq!(
        ok("oak@v0.2.0"),
        (Component::Oak, Selector::Exact("0.2.0".parse().unwrap()))
    );
    assert_eq!(ok("dryadup@1.0.0-rc.1").0, Component::Dryadup);
    for bad in [
        "",
        "rust",
        "dryad@",
        "dryad@1.2",
        "Dryad",
        "@1.0.0",
        "dryad@@1",
    ] {
        assert!(matches!(parse_spec(bad), Err(Error::Usage(_))), "{bad:?}");
    }
    assert!(parse_spec("rust")
        .unwrap_err()
        .to_string()
        .contains("dryad, oak and dryadup"));
}

#[test]
fn install_with_no_tools_installs_the_language_and_the_package_manager() {
    let mut world = World::new();
    world.publish(Component::Dryad, &["2.0.0"]);
    world.publish(Component::Oak, &["0.1.0", "0.2.0"]);
    let ctx = world.ctx();
    let output = run(|out| install_cmd(&ctx, &[], InstallOptions::default(), out));
    assert_eq!(
        output,
        "Installing dryad 2.0.0\nNow using dryad 2.0.0\nInstalling oak 0.2.0\nNow using oak 0.2.0\n"
    );
    assert_eq!(
        ctx.home.active(Component::Oak),
        Some("0.2.0".parse().unwrap())
    );
}

#[test]
fn install_says_when_bin_is_not_on_the_path() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0"]);
    let mut ctx = world.ctx();
    ctx.path_var = "/usr/bin".to_owned();
    let output = run(|out| install_cmd(&ctx, &strings(&["oak"]), InstallOptions::default(), out));
    assert!(
        output.contains("is not on your PATH yet. Run `dryadup setup`"),
        "{output}"
    );
}

#[test]
fn install_a_named_version_without_switching_and_see_it_in_the_list() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0", "0.2.0"]);
    let ctx = world.ctx();
    run(|out| {
        install_cmd(
            &ctx,
            &strings(&["oak@0.1.0"]),
            InstallOptions::default(),
            out,
        )
    });
    let options = InstallOptions {
        no_activate: true,
        ..InstallOptions::default()
    };
    let output = run(|out| install_cmd(&ctx, &strings(&["oak@0.2.0"]), options, out));
    assert_eq!(output, "Installing oak 0.2.0\n");
    let listing = run(|out| list_cmd(&ctx, Some(Component::Oak), false, false, out));
    assert_eq!(listing, "oak (the package manager)\n    0.2.0\n  * 0.1.0\n");
    let again = run(|out| {
        install_cmd(
            &ctx,
            &strings(&["oak@0.2.0"]),
            InstallOptions::default(),
            out,
        )
    });
    assert!(
        again.starts_with("oak 0.2.0 is already installed\nNow using oak 0.2.0"),
        "{again}"
    );
}

#[test]
fn a_failing_install_reports_what_it_did_before_the_error() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0"]);
    let ctx = world.ctx();
    let mut out = Vec::new();
    let error = install_cmd(
        &ctx,
        &strings(&["oak@9.9.9"]),
        InstallOptions::default(),
        &mut out,
    )
    .unwrap_err();
    assert!(matches!(error, Error::NotFound(_)));
    let error = install_cmd(
        &ctx,
        &strings(&["nonsense"]),
        InstallOptions::default(),
        &mut out,
    )
    .unwrap_err();
    assert!(matches!(error, Error::Usage(_)));
}

#[test]
fn use_switches_between_installed_versions_and_refuses_the_rest() {
    let mut world = World::new();
    world.publish(Component::Dryad, &["1.0.0", "2.0.0"]);
    let ctx = world.ctx();
    let no_activate = InstallOptions {
        no_activate: true,
        ..InstallOptions::default()
    };
    run(|out| {
        install_cmd(
            &ctx,
            &strings(&["dryad@1.0.0", "dryad@2.0.0"]),
            no_activate,
            out,
        )
    });
    assert_eq!(
        run(|out| use_cmd(&ctx, "dryad@1.0.0", out)),
        "Now using dryad 1.0.0\n"
    );
    assert_eq!(
        run(|out| use_cmd(&ctx, "dryad", out)),
        "Now using dryad 2.0.0\n",
        "latest means newest installed"
    );
    let mut out = Vec::new();
    assert!(matches!(
        use_cmd(&ctx, "dryad@3.0.0", &mut out),
        Err(Error::NotInstalled { .. })
    ));
    assert!(matches!(
        use_cmd(&ctx, "oak", &mut out),
        Err(Error::NotFound(_))
    ));
    assert_eq!(
        ctx.home.active(Component::Dryad),
        Some("2.0.0".parse().unwrap())
    );
}

#[test]
fn listing_shows_installed_versions_marks_the_active_one_and_says_when_empty() {
    let mut world = World::new();
    world.publish(Component::Dryad, &["1.0.0"]);
    let ctx = world.ctx();
    let all = run(|out| list_cmd(&ctx, None, false, false, out));
    assert_eq!(
        all,
        "dryad (the Dryad language)\n  not installed\noak (the package manager)\n  not installed\ndryadup (this installer)\n  not installed\n"
    );
    run(|out| install_cmd(&ctx, &strings(&["dryad"]), InstallOptions::default(), out));
    let after = run(|out| list_cmd(&ctx, Some(Component::Dryad), false, false, out));
    assert_eq!(after, "dryad (the Dryad language)\n  * 1.0.0\n");
}

#[test]
fn the_remote_list_marks_what_is_installed_and_hides_prereleases_by_default() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0", "0.2.0", "0.3.0-rc.1"]);
    let ctx = world.ctx();
    run(|out| {
        install_cmd(
            &ctx,
            &strings(&["oak@0.1.0"]),
            InstallOptions::default(),
            out,
        )
    });
    let stable = run(|out| list_cmd(&ctx, Some(Component::Oak), true, false, out));
    assert_eq!(
        stable,
        "oak (the package manager)\n    0.2.0\n  * 0.1.0  installed\n"
    );
    let all = run(|out| list_cmd(&ctx, Some(Component::Oak), true, true, out));
    assert!(all.contains("0.3.0-rc.1"));
    let none = run(|out| list_cmd(&ctx, Some(Component::Dryad), true, false, out));
    assert!(none.contains("no releases for this platform"), "{none}");
}

#[test]
fn uninstall_needs_a_version_and_protects_the_active_one() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0", "0.2.0"]);
    let ctx = world.ctx();
    let no_activate = InstallOptions {
        no_activate: true,
        ..InstallOptions::default()
    };
    run(|out| {
        install_cmd(
            &ctx,
            &strings(&["oak@0.1.0"]),
            InstallOptions::default(),
            out,
        )
    });
    run(|out| install_cmd(&ctx, &strings(&["oak@0.2.0"]), no_activate, out));
    let mut out = Vec::new();
    assert!(matches!(
        uninstall_cmd(&ctx, "oak", false, &mut out),
        Err(Error::Usage(_))
    ));
    assert!(matches!(
        uninstall_cmd(&ctx, "oak@0.1.0", false, &mut out),
        Err(Error::Active { .. })
    ));
    assert_eq!(
        run(|out| uninstall_cmd(&ctx, "oak@0.2.0", false, out)),
        "Removed oak 0.2.0\n"
    );
    assert_eq!(
        run(|out| uninstall_cmd(&ctx, "oak@0.1.0", true, out)),
        "Removed oak 0.1.0\n"
    );
    assert_eq!(ctx.home.active(Component::Oak), None);
}

#[test]
fn update_moves_what_is_installed_and_leaves_the_rest() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0"]);
    world.publish(Component::Dryad, &["1.0.0"]);
    {
        let ctx = world.ctx();
        run(|out| install_cmd(&ctx, &strings(&["oak"]), InstallOptions::default(), out));
        let nothing = run(|out| update_cmd(&ctx, &[], false, out));
        assert_eq!(nothing, "oak 0.1.0 is up to date\n");
    }
    world.publish(Component::Oak, &["0.2.0"]);
    let ctx = world.ctx();
    let moved = run(|out| update_cmd(&ctx, &[], false, out));
    assert!(moved.contains("Updated oak 0.1.0 -> 0.2.0"), "{moved}");
    assert_eq!(
        ctx.home.active(Component::Dryad),
        None,
        "dryad was not installed, so it is not touched"
    );
    let named = run(|out| update_cmd(&ctx, &strings(&["dryad"]), false, out));
    assert!(named.contains("Installed dryad 1.0.0"), "{named}");
}

#[test]
fn update_with_nothing_installed_points_at_install() {
    let world = World::new();
    let ctx = world.ctx();
    assert_eq!(
        run(|out| update_cmd(&ctx, &[], false, out)),
        "Nothing is installed yet. Run `dryadup install`.\n"
    );
}

#[test]
fn which_prints_the_program_in_use() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0"]);
    let ctx = world.ctx();
    let mut out = Vec::new();
    assert!(matches!(
        which_cmd(&ctx, "oak", &mut out),
        Err(Error::NotFound(_))
    ));
    run(|out| install_cmd(&ctx, &strings(&["oak"]), InstallOptions::default(), out));
    let path = run(|out| which_cmd(&ctx, "oak", out));
    assert_eq!(
        path.trim(),
        ctx.home
            .executable(Component::Oak, &"0.1.0".parse().unwrap())
            .display()
            .to_string()
    );
}

#[test]
fn env_prints_the_script_for_the_chosen_shell() {
    let world = World::new();
    let ctx = world.ctx();
    assert!(run(|out| env_cmd(&ctx, None, out)).contains("case \":${PATH}:\" in"));
    assert!(run(|out| env_cmd(&ctx, Some(Shell::Fish), out)).contains("set -gx PATH"));
}

#[test]
fn setup_adopts_the_running_program_installs_both_tools_and_edits_the_profile() {
    let mut world = World::new();
    world.publish(Component::Dryad, &["2.0.0"]);
    world.publish(Component::Oak, &["0.1.0"]);
    let ctx = world.ctx();
    let running = world.dir.path().join("running-dryadup");
    fs::write(&running, "the installer").unwrap();
    let output = run(|out| setup_cmd(&ctx, SetupOptions::default(), &running, out));
    assert!(
        output.contains(&format!("Installed dryadup {}", env!("CARGO_PKG_VERSION"))),
        "{output}"
    );
    assert!(
        output.contains("Installing dryad 2.0.0") && output.contains("Installing oak 0.1.0"),
        "{output}"
    );
    assert!(
        output.contains("Open a new terminal, or run: . '"),
        "{output}"
    );
    let own: Version = env!("CARGO_PKG_VERSION").parse().unwrap();
    assert_eq!(
        fs::read_to_string(ctx.home.executable(Component::Dryadup, &own)).unwrap(),
        "the installer"
    );
    assert_eq!(ctx.home.active(Component::Dryadup), Some(own));
    assert!(fs::read_to_string(ctx.user_home.join(".bashrc"))
        .unwrap()
        .contains("dryadup"));

    // Running it again changes nothing and says so.
    let again = run(|out| setup_cmd(&ctx, SetupOptions::default(), &running, out));
    assert!(again.contains("Already set up:"), "{again}");
}

#[test]
fn setup_can_leave_the_shell_alone_and_skips_tools_with_no_release_for_the_platform() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0"]);
    let ctx = world.ctx();
    let running = world.dir.path().join("running");
    fs::write(&running, "x").unwrap();
    let options = SetupOptions {
        no_modify_path: true,
        ..SetupOptions::default()
    };
    let output = run(|out| setup_cmd(&ctx, options, &running, out));
    assert!(
        output.contains("Skipped dryad: there is no release of dryad for x86_64-linux yet"),
        "{output}"
    );
    assert!(
        output.contains("Your shell profile was not changed."),
        "{output}"
    );
    assert!(!ctx.user_home.join(".bashrc").exists());
}

#[test]
fn setup_with_nothing_to_install_fails() {
    let world = World::new();
    let ctx = world.ctx();
    let running = world.dir.path().join("running");
    fs::write(&running, "x").unwrap();
    let mut out = Vec::new();
    let error = setup_cmd(&ctx, SetupOptions::default(), &running, &mut out).unwrap_err();
    assert!(matches!(error, Error::NotFound(_)), "{error}");
}

#[test]
fn setup_stops_on_a_real_failure_instead_of_skipping_it() {
    let mut world = World::new();
    let archive = crate::testing::tarball(&[("t/README", b'0', "no executable", 0o644)]);
    world
        .source
        .publish_files(Component::Dryad, "2.0.0", &target(), archive, true);
    let ctx = world.ctx();
    let running = world.dir.path().join("running");
    fs::write(&running, "x").unwrap();
    let mut out = Vec::new();
    let error = setup_cmd(&ctx, SetupOptions::default(), &running, &mut out).unwrap_err();
    assert!(matches!(error, Error::NotARelease { .. }), "{error}");
}

#[test]
fn doctor_reports_each_tool_and_the_path_and_flags_problems() {
    let mut world = World::new();
    world.publish(Component::Oak, &["0.1.0"]);
    let mut ctx = world.ctx();
    run(|out| install_cmd(&ctx, &strings(&["oak"]), InstallOptions::default(), out));

    let mut out = Vec::new();
    assert!(doctor_cmd(&ctx, &mut out).unwrap());
    let report = text(out);
    assert!(
        report.contains("ok  oak 0.1.0 is active") && report.contains("ok  dryad: not installed"),
        "{report}"
    );

    ctx.path_var = "/usr/bin".to_owned();
    let mut out = Vec::new();
    assert!(!doctor_cmd(&ctx, &mut out).unwrap());
    assert!(text(out).contains("!!  "), "the PATH problem is flagged");

    fs::remove_file(
        ctx.home
            .executable(Component::Oak, &"0.1.0".parse().unwrap()),
    )
    .unwrap();
    let mut out = Vec::new();
    assert!(!doctor_cmd(&ctx, &mut out).unwrap());
    assert!(text(out).contains("!!  oak 0.1.0"));
}
