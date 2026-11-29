//! The `oak` command.

mod render;

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use oak_core::{Installer, Mode, Project};
use oak_store::Store;

/// The Dryad package manager.
#[derive(Debug, Parser)]
#[command(name = "oak", version, about)]
struct Cli {
    /// The project directory (default: the current directory).
    #[arg(short = 'C', long, global = true, value_name = "DIR")]
    project: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Install the dependencies in oak.toml into dryad_modules/.
    Install {
        /// Fail instead of changing oak.lock.
        #[arg(long)]
        locked: bool,
    },
}

fn run(cli: Cli) -> Result<(), Box<dyn Error>> {
    let project = Project::new(cli.project.unwrap_or_else(|| PathBuf::from(".")));
    match cli.command {
        Command::Install { locked } => {
            let mode = if locked { Mode::Locked } else { Mode::Normal };
            let installer = Installer::new(project, Store::open_default()?);
            let report = installer.install(mode, &mut |event| {
                if let Some(line) = render::event_line(&event) {
                    println!("{line}");
                }
            })?;
            println!("{}", render::summary(&report));
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
