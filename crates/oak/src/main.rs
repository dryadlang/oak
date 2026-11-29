//! The `oak` command.

mod config;
mod render;
mod ui;

use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use oak_core::{
    default_package_name, init, parse_origin, read_lock, tree, why, InstallError, Installer, Mode,
    Origin, Project, Report, SelectorFlags,
};
use oak_registry::Registry;
use oak_source::GitOptions;
use oak_spec::PackageName;
use oak_store::Store;
use ui::{ColorChoice, Output};

/// The Dryad package manager.
#[derive(Debug, Parser)]
#[command(name = "oak", version, about)]
struct Cli {
    /// The project directory (default: the current directory).
    #[arg(short = 'C', long, global = true, value_name = "DIR")]
    project: Option<PathBuf>,

    /// When to use colour.
    #[arg(
        long,
        global = true,
        value_enum,
        value_name = "WHEN",
        default_value = "auto"
    )]
    color: ColorChoice,

    #[command(subcommand)]
    command: Command,
}

/// Which revision of a package to depend on. At most one.
#[derive(Debug, Args)]
struct Revision {
    /// A version range, like "^1.2".
    #[arg(long, value_name = "RANGE")]
    version: Option<String>,
    /// A tag.
    #[arg(long, value_name = "TAG")]
    tag: Option<String>,
    /// A branch.
    #[arg(long, value_name = "BRANCH")]
    branch: Option<String>,
    /// A commit.
    #[arg(long, value_name = "COMMIT")]
    rev: Option<String>,
}

impl From<Revision> for SelectorFlags {
    fn from(revision: Revision) -> Self {
        Self {
            version: revision.version,
            tag: revision.tag,
            branch: revision.branch,
            rev: revision.rev,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create an oak.toml.
    Init {
        /// The package name (default: from the directory name).
        name: Option<PackageName>,
    },
    /// Install the dependencies in oak.toml into dryad_modules/.
    Install {
        /// Fail instead of changing oak.lock.
        #[arg(long)]
        locked: bool,
    },
    /// Add a dependency and install it.
    ///
    /// SPEC is a package name (@acme/math, geom), github:owner/repo@RANGE
    /// (also gitlab: and codeberg:), a git URL, or a local directory (starting
    /// with ./, ../ or /). Without a revision the newest version tag is used.
    ///
    /// A name is looked up in a registry, which is chosen by --registry, then
    /// the OAK_REGISTRY environment variable, then `registry = "URL"` in
    /// config.toml in the Oak home (OAK_HOME, or ~/.oak). The registry is only
    /// used here: what is written to oak.toml is the package's repository, so
    /// installing never needs it.
    Add {
        /// What to add.
        spec: String,
        /// The registry to look a package name up in.
        #[arg(long, value_name = "URL")]
        registry: Option<String>,
        #[command(flatten)]
        revision: Revision,
    },
    /// Remove a dependency.
    Remove {
        /// The package.
        name: PackageName,
    },
    /// Install the newest versions that oak.toml allows, ignoring oak.lock.
    Update,
    /// Show the installed packages as a tree.
    Tree {
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show why a package is installed.
    Why {
        /// The package.
        name: PackageName,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

fn installer(project: Project) -> Result<Installer, Box<dyn Error>> {
    Ok(Installer::new(project, Store::open_default()?))
}

/// The registry package names are looked up in, if one is configured.
fn registry(flag: Option<String>) -> Result<Option<Box<dyn Registry>>, Box<dyn Error>> {
    let home = Store::default_root()?;
    let file = config::load(&home)?.registry;
    let chosen = config::choose_registry(flag, std::env::var("OAK_REGISTRY").ok(), file);
    let Some((location, setting)) = chosen else {
        return Ok(None);
    };
    let registry = oak_registry::open(&location, &home, GitOptions::default())
        .map_err(|error| format!("{}: {error}", setting.label()))?;
    Ok(Some(registry))
}

fn print_summary(report: &Report, output: &Output) {
    println!("{}", render::summary(report, output.out()));
}

fn run(cli: Cli, output: &Output) -> Result<(), Box<dyn Error>> {
    let theme = output.out();
    let directory = cli.project.unwrap_or_else(|| PathBuf::from("."));
    let project = Project::new(&directory);
    match cli.command {
        Command::Init { name } => {
            let name = match name {
                Some(name) => name,
                None => {
                    let absolute = std::fs::canonicalize(&directory)?;
                    let directory = absolute
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    default_package_name(&directory)
                }
            };
            init(&project, &name)?;
            println!("{} oak.toml for {name}", theme.accent("Created"));
        }
        Command::Install { locked } => {
            let mode = match locked {
                true => Mode::Locked,
                false => Mode::Normal,
            };
            let installer = installer(project)?;
            let report =
                output.track(io::stdout(), |on_event| installer.install(mode, on_event))?;
            print_summary(&report, output);
        }
        Command::Add {
            spec,
            registry: registry_flag,
            revision,
        } => {
            let origin = parse_origin(&spec, &revision.into())?;
            let mut installer = installer(project)?;
            if matches!(origin, Origin::Name { .. }) {
                if let Some(registry) = registry(registry_flag)? {
                    installer = installer.with_registry(registry);
                }
            }
            let added = output.track(io::stdout(), |on_event| installer.add(&origin, on_event))?;
            println!("{}", render::added(&added, theme));
            print_summary(&added.report, output);
        }
        Command::Remove { name } => {
            let installer = installer(project)?;
            output.track(io::stdout(), |on_event| installer.remove(&name, on_event))?;
            println!("{} {name}", theme.accent("Removed"));
        }
        Command::Update => {
            let installer = installer(project)?;
            let report = output.track(io::stdout(), |on_event| {
                installer.install(Mode::Update, on_event)
            })?;
            print_summary(&report, output);
        }
        Command::Tree { json } => {
            let roots = tree(&read_lock(&project)?);
            match json {
                true => println!("{}", render::tree_json(&roots)),
                false => print!("{}", render::tree_text(&roots, theme)),
            }
        }
        Command::Why { name, json } => {
            let paths = why(&read_lock(&project)?, &name)
                .ok_or_else(|| InstallError::NotInstalled(name.clone()))?;
            match json {
                true => println!("{}", render::why_json(&name, &paths)),
                false => print!("{}", render::why_text(&name, &paths, theme)),
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let output = Output::detect(cli.color);
    match run(cli, &output) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", render::error_text(error.as_ref(), output.err()));
            ExitCode::FAILURE
        }
    }
}
