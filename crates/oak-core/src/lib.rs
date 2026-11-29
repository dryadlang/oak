//! Oak's operations. [`Installer::install`] makes a project's `dryad_modules/`
//! match its `oak.toml`:
//!
//! 1. read the manifest and the lockfile;
//! 2. use the lockfile if it is current, otherwise resolve (preferring what the
//!    lockfile had) and write a new one;
//! 3. make sure every locked package is in the store, with the hash the
//!    lockfile records (a damaged store entry is repaired);
//! 4. link the packages into `dryad_modules/` and remove the ones that are gone.
//!
//! Progress is reported as [`Event`]s, so a plain printer and a terminal UI can
//! be two views of the same run.

mod error;
mod event;
mod install;
mod project;
mod provider;

pub use error::InstallError;
pub use event::Event;
pub use install::{Installer, Mode, Report};
pub use project::Project;
pub use provider::{ProviderFailure, SourceProvider};
