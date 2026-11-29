//! The command line: arguments and which command they run.

use std::io::Write;
use std::path::Path;

use clap::{Parser, Subcommand};

use crate::{
    doctor_cmd, env_cmd, install_cmd, list_cmd, setup_cmd, uninstall_cmd, update_cmd, use_cmd,
    which_cmd, Component, Context, Error, InstallOptions, SetupOptions, Shell,
};

/// Installs Dryad and Oak and switches between their versions.
#[derive(Debug, Parser)]
#[command(name = "dryadup", version, about, long_about = None)]
pub struct Cli {
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// A `dryadup` command.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Install tools (dryad and oak when none is named) and switch to them.
    ///
    /// A tool is `dryad`, `oak` or `dryadup`, optionally with a version:
    /// `oak@0.2.0`. Without one the newest stable version is installed.
    Install {
        /// What to install, like `dryad` or `oak@0.2.0`.
        tools: Vec<String>,
        /// Let `latest` be a pre-release.
        #[arg(long)]
        pre: bool,
        /// Install without switching to the new version.
        #[arg(long)]
        no_activate: bool,
    },
    /// Switch to an installed version.
    Use {
        /// The tool and version, like `dryad@2.0.0`.
        tool: String,
    },
    /// List installed versions, or with --remote those that can be installed.
    List {
        /// Only this tool.
        tool: Option<String>,
        /// List what can be installed instead.
        #[arg(long)]
        remote: bool,
        /// Include pre-releases.
        #[arg(long)]
        pre: bool,
    },
    /// Delete an installed version.
    Uninstall {
        /// The tool and version, like `oak@0.1.0`.
        tool: String,
        /// Allow deleting the version in use.
        #[arg(long)]
        force: bool,
    },
    /// Move installed tools (or the ones named) to their newest version.
    Update {
        /// Which tools; all installed ones if none.
        tools: Vec<String>,
        /// Allow pre-releases.
        #[arg(long)]
        pre: bool,
    },
    /// Print where the version in use of a tool is.
    Which {
        /// The tool.
        tool: String,
    },
    /// Print the shell commands that put dryadup's programs on PATH.
    Env {
        /// bash, zsh, fish or sh; the current shell by default.
        #[arg(long)]
        shell: Option<String>,
    },
    /// First-time setup: install dryadup, dryad and oak and set up PATH.
    Setup {
        /// Allow pre-releases.
        #[arg(long)]
        pre: bool,
        /// Do not touch shell profiles.
        #[arg(long)]
        no_modify_path: bool,
        /// Do not ask questions.
        #[arg(short, long)]
        yes: bool,
    },
    /// Check the installation.
    Doctor,
}

fn single_tool(text: &str) -> Result<Component, Error> {
    let (component, _) = crate::parse_spec(text)?;
    Ok(component)
}

/// Runs `command`. Returns the process exit code.
pub fn execute(
    command: Command,
    ctx: &Context<'_>,
    running: &Path,
    out: &mut dyn Write,
) -> Result<i32, Error> {
    match command {
        Command::Install {
            tools,
            pre,
            no_activate,
        } => {
            install_cmd(
                ctx,
                &tools,
                InstallOptions {
                    prerelease: pre,
                    no_activate,
                },
                out,
            )?;
        }
        Command::Use { tool } => use_cmd(ctx, &tool, out)?,
        Command::List { tool, remote, pre } => {
            let only = tool.as_deref().map(single_tool).transpose()?;
            list_cmd(ctx, only, remote, pre, out)?;
        }
        Command::Uninstall { tool, force } => uninstall_cmd(ctx, &tool, force, out)?,
        Command::Update { tools, pre } => update_cmd(ctx, &tools, pre, out)?,
        Command::Which { tool } => which_cmd(ctx, &tool, out)?,
        Command::Env { shell } => {
            let shell = shell
                .map(|name| {
                    Shell::parse(&name).ok_or_else(|| {
                        Error::Usage(format!(
                            "{name:?} is not a shell dryadup knows: bash, zsh, fish or sh"
                        ))
                    })
                })
                .transpose()?;
            env_cmd(ctx, shell, out)?;
        }
        Command::Setup {
            pre,
            no_modify_path,
            yes: _,
        } => {
            setup_cmd(
                ctx,
                SetupOptions {
                    prerelease: pre,
                    no_modify_path,
                },
                running,
                out,
            )?;
        }
        Command::Doctor => return Ok(i32::from(!doctor_cmd(ctx, out)?)),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn arguments_become_commands() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from(std::iter::once("dryadup").chain(args.iter().copied()))
        };
        assert!(matches!(
            parse(&["install", "oak@0.2.0", "--pre"]).unwrap().command,
            Command::Install { pre: true, no_activate: false, ref tools } if tools == &["oak@0.2.0"]
        ));
        assert!(matches!(
            parse(&["list", "--remote"]).unwrap().command,
            Command::List {
                remote: true,
                tool: None,
                ..
            }
        ));
        assert!(matches!(
            parse(&["setup", "-y"]).unwrap().command,
            Command::Setup { yes: true, .. }
        ));
        assert!(parse(&[]).is_err());
        assert!(parse(&["frobnicate"]).is_err());
        assert!(parse(&["use"]).is_err());
    }
}
