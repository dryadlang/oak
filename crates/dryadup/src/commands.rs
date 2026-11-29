//! What each `dryadup` command does. Every command writes what it did to `out`
//! and returns an error instead of exiting, so each can be tested as a function.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use semver::Version;

use crate::error::io;
use crate::shell::{self, Shell};
use crate::{
    available, install, update, Component, Error, Event, Home, Request, Selector, Source, Target,
    Updated,
};

/// What commands run against.
pub struct Context<'a> {
    /// The installation.
    pub home: Home,
    /// Where releases come from.
    pub source: &'a dyn Source,
    /// The platform.
    pub target: Target,
    /// The user's shell.
    pub shell: Shell,
    /// The user's home directory (for shell profiles).
    pub user_home: PathBuf,
    /// The current `PATH`.
    pub path_var: String,
}

fn write_failed(error: std::io::Error) -> Error {
    io("<output>")(error)
}

macro_rules! say {
    ($out:expr, $($arg:tt)*) => {
        writeln!($out, $($arg)*).map_err(write_failed)?
    };
}

/// `dryad`, `oak@0.2.0`, `dryad@latest`.
pub fn parse_spec(text: &str) -> Result<(Component, Selector), Error> {
    let (name, version) = match text.split_once('@') {
        Some((name, version)) => (name, Some(version)),
        None => (text, None),
    };
    let component = Component::parse(name).ok_or_else(|| {
        Error::Usage(format!(
            "unknown tool {name:?}; the tools are dryad, oak and dryadup"
        ))
    })?;
    let selector = match version {
        None => Selector::Latest,
        Some(version) => Selector::parse(version).ok_or_else(|| {
            Error::Usage(format!("{version:?} is not a version; use 1.2.3 or latest"))
        })?,
    };
    Ok((component, selector))
}

/// The line shown for an installation event, if it has one.
fn describe(event: &Event) -> Option<String> {
    match event {
        Event::Resolved {
            component,
            version,
            cached: false,
        } => Some(format!("Installing {component} {version}")),
        Event::Resolved {
            component,
            version,
            cached: true,
        } => Some(format!("{component} {version} is already installed")),
        Event::Activated { component, version } => Some(format!("Now using {component} {version}")),
        Event::Downloading { .. } | Event::Verifying | Event::Unpacking => None,
    }
}

/// Options of `install`.
#[derive(Debug, Default, Clone, Copy)]
pub struct InstallOptions {
    /// Allow pre-releases for `latest`.
    pub prerelease: bool,
    /// Install without switching to it.
    pub no_activate: bool,
}

fn reminder(ctx: &Context<'_>, out: &mut dyn Write) -> Result<(), Error> {
    if !shell::on_path(&ctx.path_var, &ctx.home.bin()) {
        say!(
            out,
            "\n{} is not on your PATH yet. Run `dryadup setup`, or add it to your shell profile.",
            ctx.home.bin().display()
        );
    }
    Ok(())
}

/// `dryadup install [TOOL[@VERSION]]...`
pub fn install_cmd(
    ctx: &Context<'_>,
    specs: &[String],
    options: InstallOptions,
    out: &mut dyn Write,
) -> Result<(), Error> {
    let wanted: Vec<(Component, Selector)> = match specs.is_empty() {
        true => Component::DEFAULT
            .iter()
            .map(|c| (*c, Selector::Latest))
            .collect(),
        false => specs
            .iter()
            .map(|spec| parse_spec(spec))
            .collect::<Result<_, _>>()?,
    };
    for (component, selector) in wanted {
        let request = Request {
            component,
            selector,
            allow_prerelease: options.prerelease,
            activate: !options.no_activate,
        };
        let mut lines = Vec::new();
        let result = install(&ctx.home, ctx.source, &ctx.target, &request, &mut |event| {
            lines.extend(describe(&event));
        });
        for line in lines {
            say!(out, "{line}");
        }
        result?;
    }
    reminder(ctx, out)
}

/// `dryadup use TOOL[@VERSION]`: switch to an installed version.
pub fn use_cmd(ctx: &Context<'_>, spec: &str, out: &mut dyn Write) -> Result<(), Error> {
    let (component, selector) = parse_spec(spec)?;
    let installed = ctx.home.installed(component)?;
    let version = match selector {
        Selector::Exact(version) => version,
        Selector::Latest => installed
            .first()
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("no version of {component} is installed")))?,
    };
    ctx.home.activate(component, &version)?;
    say!(out, "Now using {component} {version}");
    Ok(())
}

fn mark(active: Option<&Version>, version: &Version) -> &'static str {
    match active == Some(version) {
        true => "*",
        false => " ",
    }
}

/// `dryadup list [TOOL] [--remote]`
pub fn list_cmd(
    ctx: &Context<'_>,
    only: Option<Component>,
    remote: bool,
    prerelease: bool,
    out: &mut dyn Write,
) -> Result<(), Error> {
    let components: Vec<Component> = only.map_or_else(|| Component::ALL.to_vec(), |c| vec![c]);
    for component in components {
        let active = ctx.home.active(component);
        let installed = ctx.home.installed(component)?;
        let versions = match remote {
            true => available(ctx.source, &ctx.target, component, prerelease)?,
            false => installed.clone(),
        };
        say!(out, "{component} ({})", component.spec().about);
        if versions.is_empty() {
            say!(
                out,
                "  {}",
                if remote {
                    "no releases for this platform"
                } else {
                    "not installed"
                }
            );
        }
        for version in &versions {
            let note = match (remote, installed.contains(version)) {
                (true, true) => "  installed",
                _ => "",
            };
            say!(out, "  {} {version}{note}", mark(active.as_ref(), version));
        }
    }
    Ok(())
}

/// `dryadup uninstall TOOL@VERSION`
pub fn uninstall_cmd(
    ctx: &Context<'_>,
    spec: &str,
    force: bool,
    out: &mut dyn Write,
) -> Result<(), Error> {
    let (component, selector) = parse_spec(spec)?;
    let Selector::Exact(version) = selector else {
        return Err(Error::Usage(format!(
            "name the version to remove, like {component}@1.2.3"
        )));
    };
    ctx.home.remove(component, &version, force)?;
    say!(out, "Removed {component} {version}");
    Ok(())
}

/// `dryadup update [TOOL]...`: with no tool, every tool that is installed.
pub fn update_cmd(
    ctx: &Context<'_>,
    tools: &[String],
    prerelease: bool,
    out: &mut dyn Write,
) -> Result<(), Error> {
    let components: Vec<Component> = match tools.is_empty() {
        true => Component::ALL
            .into_iter()
            .filter(|component| ctx.home.active(*component).is_some())
            .collect(),
        false => tools
            .iter()
            .map(|tool| parse_spec(tool).map(|(c, _)| c))
            .collect::<Result<_, _>>()?,
    };
    if components.is_empty() {
        say!(out, "Nothing is installed yet. Run `dryadup install`.");
    }
    for component in components {
        let mut lines = Vec::new();
        let updated = update(
            &ctx.home,
            ctx.source,
            &ctx.target,
            component,
            prerelease,
            &mut |event| {
                lines.extend(describe(&event));
            },
        );
        for line in lines {
            say!(out, "{line}");
        }
        match updated? {
            Updated::UpToDate(version) => say!(out, "{component} {version} is up to date"),
            Updated::Moved {
                from: Some(from),
                outcome,
            } => {
                say!(out, "Updated {component} {from} -> {}", outcome.version);
            }
            Updated::Moved {
                from: None,
                outcome,
            } => say!(out, "Installed {component} {}", outcome.version),
        }
    }
    Ok(())
}

/// `dryadup which TOOL`: the path of the version in use.
pub fn which_cmd(ctx: &Context<'_>, tool: &str, out: &mut dyn Write) -> Result<(), Error> {
    let (component, _) = parse_spec(tool)?;
    let version = ctx
        .home
        .active(component)
        .ok_or_else(|| Error::NotFound(format!("{component} is not installed")))?;
    say!(
        out,
        "{}",
        ctx.home.executable(component, &version).display()
    );
    Ok(())
}

/// `dryadup env`: the script that sets `PATH`.
pub fn env_cmd(ctx: &Context<'_>, shell: Option<Shell>, out: &mut dyn Write) -> Result<(), Error> {
    let script = shell::env_script(shell.unwrap_or(ctx.shell), &ctx.home.bin());
    write!(out, "{script}").map_err(write_failed)
}

/// Options of `setup`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SetupOptions {
    /// Allow pre-releases.
    pub prerelease: bool,
    /// Leave the shell profiles alone.
    pub no_modify_path: bool,
}

/// Makes the running program the active `dryadup`, without downloading it.
fn adopt_self(home: &Home, running: &Path) -> Result<Version, Error> {
    let version: Version = env!("CARGO_PKG_VERSION")
        .parse()
        .expect("the crate version is semver");
    if !home.is_installed(Component::Dryadup, &version) {
        let dest = home.executable(Component::Dryadup, &version);
        let parent = dest.parent().expect("an executable has a directory");
        fs::create_dir_all(parent).map_err(io(parent))?;
        fs::copy(running, &dest).map_err(io(&dest))?;
    }
    home.activate(Component::Dryadup, &version)?;
    Ok(version)
}

/// `dryadup setup`: what `install.sh` runs. Installs this program, the newest
/// Dryad and Oak, and puts `bin/` on `PATH`.
pub fn setup_cmd(
    ctx: &Context<'_>,
    options: SetupOptions,
    running: &Path,
    out: &mut dyn Write,
) -> Result<(), Error> {
    let version = adopt_self(&ctx.home, running)?;
    say!(
        out,
        "Installed dryadup {version} in {}",
        ctx.home.root().display()
    );

    let mut installed = 0;
    for component in Component::DEFAULT {
        let request = Request {
            allow_prerelease: options.prerelease,
            ..Request::latest(component)
        };
        let mut lines = Vec::new();
        let result = install(&ctx.home, ctx.source, &ctx.target, &request, &mut |event| {
            lines.extend(describe(&event));
        });
        for line in lines {
            say!(out, "{line}");
        }
        match result {
            Ok(_) => installed += 1,
            Err(Error::NotFound(message)) => say!(out, "Skipped {component}: {message}"),
            Err(error) => return Err(error),
        }
    }
    if installed == 0 {
        return Err(Error::NotFound(
            "there is nothing to install for this platform yet".to_owned(),
        ));
    }

    if options.no_modify_path {
        say!(
            out,
            "\nYour shell profile was not changed. Add {} to your PATH.",
            ctx.home.bin().display()
        );
        return Ok(());
    }
    for change in shell::enable(&ctx.home, ctx.shell, &ctx.user_home)? {
        let what = if change.changed {
            "Updated"
        } else {
            "Already set up:"
        };
        say!(out, "{what} {}", change.path.display());
    }
    say!(
        out,
        "\nOpen a new terminal, or run: . '{}'",
        ctx.home.root().join("env").display()
    );
    Ok(())
}

/// `dryadup doctor`: what is wrong, if anything. Returns whether all is well.
pub fn doctor_cmd(ctx: &Context<'_>, out: &mut dyn Write) -> Result<bool, Error> {
    let mut healthy = true;
    let mut report = |ok: bool, text: String, out: &mut dyn Write| -> Result<(), Error> {
        healthy &= ok;
        say!(out, "{} {text}", if ok { "ok " } else { "!! " });
        Ok(())
    };
    let on_path = shell::on_path(&ctx.path_var, &ctx.home.bin());
    report(
        on_path,
        format!("{} is on PATH", ctx.home.bin().display()),
        out,
    )?;
    for component in Component::ALL {
        let Some(version) = ctx.home.active(component) else {
            report(true, format!("{component}: not installed"), out)?;
            continue;
        };
        let linked = ctx.home.bin().join(component.executable()).exists();
        let present = ctx.home.is_installed(component, &version);
        report(
            linked && present,
            format!("{component} {version} is active and its program is there"),
            out,
        )?;
    }
    Ok(healthy)
}

#[cfg(test)]
mod tests;
