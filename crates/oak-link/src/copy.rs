use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use oak_spec::PackageName;

use crate::state::State;
use crate::{LinkEntry, LinkError, LinkReport, Linker};

/// Prefix of the scratch directories packages are built in.
const SCRATCH_PREFIX: &str = ".oak-tmp-";

/// Copies every package into `dryad_modules/<name>/`. Copies are writable, so a
/// project can patch an installed package; the store stays untouched.
#[derive(Debug, Clone, Copy, Default)]
pub struct CopyLinker;

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> LinkError + '_ {
    move |source| LinkError::Io {
        path: path.to_owned(),
        source,
    }
}

fn target_of(modules_dir: &Path, name: &PackageName) -> PathBuf {
    modules_dir.join(name.install_path())
}

/// Deletes scratch directories left by an interrupted run.
fn clear_scratch(modules_dir: &Path) -> Result<(), LinkError> {
    for entry in fs::read_dir(modules_dir).map_err(io_error(modules_dir))? {
        let path = entry.map_err(io_error(modules_dir))?.path();
        let is_scratch = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(SCRATCH_PREFIX));
        if is_scratch {
            fs::remove_dir_all(&path).map_err(io_error(&path))?;
        }
    }
    Ok(())
}

/// Deletes a package directory, and its `@vendor` directory when that is now empty.
fn remove_package(modules_dir: &Path, name: &PackageName) -> Result<(), LinkError> {
    let target = target_of(modules_dir, name);
    match fs::remove_dir_all(&target) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(LinkError::Io {
                path: target,
                source,
            })
        }
    }
    if name.scope().is_some() {
        if let Some(scope_dir) = target.parent() {
            // Fails, harmlessly, while other packages share the vendor directory.
            let _ = fs::remove_dir(scope_dir);
        }
    }
    Ok(())
}

/// Builds the package in a scratch directory and moves it into place, so a
/// failure leaves the previous install as it was.
fn install(modules_dir: &Path, entry: &LinkEntry, replacing: bool) -> Result<(), LinkError> {
    let target = target_of(modules_dir, &entry.name);
    if target.exists() && !replacing {
        return Err(LinkError::Occupied(target));
    }
    let scratch = tempfile::Builder::new()
        .prefix(SCRATCH_PREFIX)
        .tempdir_in(modules_dir)
        .map_err(io_error(modules_dir))?;
    oak_tree::copy_tree(&entry.source_dir, scratch.path())?;
    oak_tree::make_writable(scratch.path())?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(io_error(parent))?;
    }
    if replacing && target.exists() {
        fs::remove_dir_all(&target).map_err(io_error(&target))?;
    }
    fs::rename(scratch.path(), &target).map_err(io_error(&target))
}

impl Linker for CopyLinker {
    fn sync(&self, modules_dir: &Path, entries: &[LinkEntry]) -> Result<LinkReport, LinkError> {
        fs::create_dir_all(modules_dir).map_err(io_error(modules_dir))?;
        clear_scratch(modules_dir)?;
        let mut state = State::load(modules_dir)?;
        let mut report = LinkReport::default();

        let wanted: Vec<&PackageName> = entries.iter().map(|entry| &entry.name).collect();
        let stale: Vec<PackageName> = state
            .packages
            .keys()
            .filter(|name| !wanted.contains(name))
            .cloned()
            .collect();
        for name in stale {
            remove_package(modules_dir, &name)?;
            state.packages.remove(&name);
            state.save()?;
            report.removed.push(name);
        }

        for entry in entries {
            let installed = state.packages.get(&entry.name);
            let current = installed == Some(&entry.fingerprint)
                && !entry.mutable
                && target_of(modules_dir, &entry.name).is_dir();
            if current {
                report.unchanged.push(entry.name.clone());
                continue;
            }
            install(modules_dir, entry, installed.is_some())?;
            state
                .packages
                .insert(entry.name.clone(), entry.fingerprint.clone());
            state.save()?;
            report.linked.push(entry.name.clone());
        }
        Ok(report)
    }
}
