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

mod edit;
mod error;
mod event;
mod graph;
mod install;
mod manage;
mod project;
mod provider;
mod spec;

pub use edit::{add_dependency, default_package_name, new_manifest, remove_dependency, EditError};
pub use error::InstallError;
pub use event::Event;
pub use graph::{tree, why, TreeNode};
pub use install::{Installer, Mode, Report};
pub use manage::{init, read_lock, Added};
pub use project::Project;
pub use provider::{Found, ProviderFailure, SourceProvider};
pub use spec::{parse_origin, Origin, Place, SelectorFlags, SpecError};
