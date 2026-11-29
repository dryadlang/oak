//! Dependency resolution.
//!
//! Given the root package's manifest and a [`Provider`] (the thing that knows
//! which revisions exist and what they depend on), [`resolve`] picks **one
//! version per package name**, because the Dryad runtime loads modules by name.
//! It searches with backtracking: when a choice leads to a conflict, the next
//! newest candidate is tried. When nothing works, the error lists every
//! requirement on the package that could not be satisfied and who made it.
//!
//! This crate does no IO. A real provider fetches through `oak-source` and
//! `oak-store`; tests use an in-memory one.

mod error;
mod provider;
mod resolution;
mod solver;

pub use error::{Conflict, RequirementInfo, ResolveError};
pub use provider::{Candidate, Metadata, Provider, ProviderError};
pub use resolution::{Resolution, ResolvedPackage};
pub use solver::{resolve, Options};

#[cfg(test)]
mod tests;
