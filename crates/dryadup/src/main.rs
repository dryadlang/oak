//! The `dryadup` command.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use dryadup::cli::{execute, Cli};
use dryadup::{Context, Error, GitHub, Home, Shell, Target};

fn context(source: &GitHub) -> Result<Context<'_>, Error> {
    let shell = std::env::var("SHELL").ok();
    Ok(Context {
        home: Home::from_env()?,
        source,
        target: Target::current()?,
        shell: Shell::detect(shell.as_deref()),
        user_home: std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or(Error::NoHome)?,
        path_var: std::env::var("PATH").unwrap_or_default(),
    })
}

fn run(cli: Cli) -> Result<i32, Error> {
    let source = GitHub::from_env();
    let ctx = context(&source)?;
    let running = std::env::current_exe().map_err(|source| Error::Io {
        path: "the running program".into(),
        source,
    })?;
    execute(cli.command, &ctx, &running, &mut io::stdout())
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
