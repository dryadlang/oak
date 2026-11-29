//! `dryadup`: installs Dryad and Oak and switches between their versions.
//!
//! Everything lives below one directory (`~/.dryad`, or `DRYAD_HOME`): each
//! version in its own directory, and `bin/` with links to the ones in use. The
//! user's `PATH` names only `bin/`.
//!
//! Releases are read through the [`Source`] trait. [`GitHub`] is the one
//! implementation and also speaks to any server that answers like GitHub's
//! API (`DRYADUP_API`), so the project is not tied to one host.

mod checksum;
pub mod cli;
mod commands;
mod component;
mod error;
mod home;
mod install;
mod release;
mod shell;
mod source;
mod target;
mod unpack;

#[cfg(test)]
mod testing;

pub use checksum::{sha256_hex, verify};
pub use commands::{
    doctor_cmd, env_cmd, install_cmd, list_cmd, parse_spec, setup_cmd, uninstall_cmd, update_cmd,
    use_cmd, which_cmd, Context, InstallOptions, SetupOptions,
};
pub use component::{Component, Spec};
pub use error::Error;
pub use home::Home;
pub use install::{available, install, update, Event, Outcome, Request, Updated};
pub use release::{parse_releases, pick, Asset, Release, Selector, CHECKSUMS_ASSET};
pub use shell::{disable, enable, env_script, on_path, ProfileChange, Shell};
pub use source::{GitHub, Source, DEFAULT_API};
pub use target::Target;
pub use unpack::{unpack, unpack_tar_gz, unpack_zip};
