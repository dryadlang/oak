use std::collections::{BTreeMap, VecDeque};

use oak_spec::{Dependency, Lockfile, Manifest, PackageName, Source};
use semver::Version;

use crate::error::{Conflict, RequirementInfo, ResolveError};
use crate::provider::{Candidate, Metadata, Provider};
use crate::resolution::{Resolution, ResolvedPackage};

/// Knobs for [`resolve`].
#[derive(Debug, Clone)]
pub struct Options<'a> {
    /// A previous lockfile. Where it still satisfies the requirements its
    /// revisions are preferred, so installing does not move versions. Leave it
    /// out to take the newest of everything (an update).
    pub locked: Option<&'a Lockfile>,
    /// How many requirements to process before giving up.
    pub max_steps: usize,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            locked: None,
            max_steps: 10_000,
        }
    }
}

/// Picks one version of every package the root depends on, directly or not.
pub fn resolve(
    root: &Manifest,
    provider: &dyn Provider,
    options: &Options<'_>,
) -> Result<Resolution, ResolveError> {
    let mut solver = Solver::new(root, provider, options);
    let mut state = State::default();
    for (name, dependency) in &root.dependencies {
        state.queue.push_back(Requirement {
            name: name.clone(),
            dependency: dependency.clone(),
            requirer: Requirer::Root,
        });
    }
    match solver.solve(state) {
        Ok(state) => {
            let mut resolution = state.into_resolution();
            resolution.requires = root
                .dependencies
                .iter()
                .map(|(name, dependency)| (name.clone(), dependency.source.to_string()))
                .collect();
            Ok(resolution)
        }
        Err(Failure::Fatal(error)) => Err(error),
        Err(Failure::Conflict) => {
            let (_, conflict) = solver
                .deepest
                .expect("a conflict is recorded before it is reported");
            Err(ResolveError::Conflict(conflict))
        }
    }
}

#[derive(Debug, Clone)]
enum Requirer {
    Root,
    Package { name: PackageName, version: Version },
}

#[derive(Debug, Clone)]
struct Requirement {
    name: PackageName,
    dependency: Dependency,
    requirer: Requirer,
}

#[derive(Debug, Clone)]
struct Chosen {
    candidate: Candidate,
    metadata: Metadata,
}

/// The search position: what is chosen, what is still to be looked at, and every
/// requirement seen per package (for error messages).
#[derive(Debug, Clone, Default)]
struct State {
    chosen: BTreeMap<PackageName, Chosen>,
    queue: VecDeque<Requirement>,
    seen: BTreeMap<PackageName, Vec<Requirement>>,
}

impl State {
    fn into_resolution(self) -> Resolution {
        let packages = self
            .chosen
            .into_iter()
            .map(|(name, chosen)| {
                let package = ResolvedPackage {
                    version: chosen.candidate.version,
                    pin: chosen.candidate.pin,
                    checksum: chosen.metadata.checksum,
                    dependencies: chosen.metadata.dependencies.into_keys().collect(),
                };
                (name, package)
            })
            .collect();
        Resolution {
            requires: BTreeMap::new(),
            packages,
        }
    }

    /// Every requirement on `name`: the ones looked at and the ones waiting.
    fn requirements_on(&self, name: &PackageName) -> Vec<Requirement> {
        let seen = self.seen.get(name).into_iter().flatten();
        let queued = self.queue.iter().filter(|r| &r.name == name);
        seen.chain(queued).cloned().collect()
    }
}

enum Failure {
    /// The requirements cannot be met along this path; the details are in
    /// `Solver::deepest`. Try something else.
    Conflict,
    /// Stop: a provider failure or the step limit.
    Fatal(ResolveError),
}

struct Solver<'a> {
    provider: &'a dyn Provider,
    options: &'a Options<'a>,
    root_name: &'a PackageName,
    root_version: &'a Version,
    candidates: Vec<(PackageName, Source, Vec<Candidate>)>,
    metadata: BTreeMap<(PackageName, String), Metadata>,
    steps: usize,
    /// The conflict found with the most packages already chosen: the one that
    /// got furthest, so the most informative.
    deepest: Option<(usize, Conflict)>,
}

impl<'a> Solver<'a> {
    fn new(root: &'a Manifest, provider: &'a dyn Provider, options: &'a Options<'a>) -> Self {
        Self {
            provider,
            options,
            root_name: &root.package.name,
            root_version: &root.package.version,
            candidates: Vec::new(),
            metadata: BTreeMap::new(),
            steps: 0,
            deepest: None,
        }
    }

    fn label(&self, requirer: &Requirer) -> String {
        match requirer {
            Requirer::Root => format!("{} {} (this package)", self.root_name, self.root_version),
            Requirer::Package { name, version } => format!("{name} {version}"),
        }
    }

    /// The provider's answer for (`name`, `source`), asked once.
    fn candidates_for(
        &mut self,
        name: &PackageName,
        source: &Source,
    ) -> Result<Vec<Candidate>, Failure> {
        if let Some((_, _, found)) = self
            .candidates
            .iter()
            .find(|(n, s, _)| n == name && s == source)
        {
            return Ok(found.clone());
        }
        let found = self.provider.candidates(name, source).map_err(|error| {
            Failure::Fatal(ResolveError::Provider {
                name: name.clone(),
                error,
            })
        })?;
        self.candidates
            .push((name.clone(), source.clone(), found.clone()));
        Ok(found)
    }

    /// The provider's metadata for a candidate, asked once.
    fn metadata_for(
        &mut self,
        name: &PackageName,
        candidate: &Candidate,
    ) -> Result<Metadata, Failure> {
        let key = (name.clone(), candidate.pin.to_string());
        if let Some(found) = self.metadata.get(&key) {
            return Ok(found.clone());
        }
        let found = self.provider.metadata(name, candidate).map_err(|error| {
            Failure::Fatal(ResolveError::Provider {
                name: name.clone(),
                error,
            })
        })?;
        self.metadata.insert(key, found.clone());
        Ok(found)
    }

    fn tick(&mut self) -> Result<(), Failure> {
        self.steps += 1;
        match self.steps > self.options.max_steps {
            true => Err(Failure::Fatal(ResolveError::TooComplex(
                self.options.max_steps,
            ))),
            false => Ok(()),
        }
    }

    /// Remembers a conflict on `name` if it is the furthest one so far.
    fn record_conflict(&mut self, state: &State, name: &PackageName) -> Result<(), Failure> {
        let mut requirements = Vec::new();
        for requirement in state.requirements_on(name) {
            let versions = self
                .candidates_for(name, &requirement.dependency.source)?
                .into_iter()
                .map(|c| c.version)
                .collect();
            requirements.push(RequirementInfo {
                requirer: self.label(&requirement.requirer),
                wants: requirement.dependency.source.to_string(),
                versions,
            });
        }
        let depth = state.chosen.len();
        if self.deepest.as_ref().is_none_or(|(best, _)| depth > *best) {
            self.deepest = Some((
                depth,
                Conflict {
                    name: name.clone(),
                    requirements,
                },
            ));
        }
        Ok(())
    }

    /// Processes requirements until the queue is empty. Returns the finished
    /// state, or a failure when the choices so far cannot work.
    fn solve(&mut self, mut state: State) -> Result<State, Failure> {
        while let Some(requirement) = state.queue.pop_front() {
            self.tick()?;
            let name = requirement.name.clone();
            if &name == self.root_name {
                let requirer = self.label(&requirement.requirer);
                return Err(Failure::Fatal(ResolveError::DependsOnRoot {
                    root: name,
                    requirer,
                }));
            }
            state
                .seen
                .entry(name.clone())
                .or_default()
                .push(requirement.clone());
            let Some(chosen) = state.chosen.get(&name) else {
                return self.choose(state, &name);
            };
            let pin = chosen.candidate.pin.clone();
            let satisfied = self
                .candidates_for(&name, &requirement.dependency.source)?
                .iter()
                .any(|candidate| candidate.pin == pin);
            if !satisfied {
                self.record_conflict(&state, &name)?;
                return Err(Failure::Conflict);
            }
        }
        Ok(state)
    }

    /// The candidates of `name` that satisfy every requirement on it, preferred
    /// first: the locked revision, then the provider's order (newest first).
    fn options_for(
        &mut self,
        state: &State,
        name: &PackageName,
    ) -> Result<Vec<Candidate>, Failure> {
        let mut sets = Vec::new();
        for requirement in state.requirements_on(name) {
            sets.push(self.candidates_for(name, &requirement.dependency.source)?);
        }
        let Some((first, rest)) = sets.split_first() else {
            return Ok(Vec::new());
        };
        let mut options: Vec<Candidate> = first
            .iter()
            .filter(|candidate| {
                rest.iter()
                    .all(|set| set.iter().any(|other| other.pin == candidate.pin))
            })
            .cloned()
            .collect();
        let locked = self
            .options
            .locked
            .and_then(|lock| lock.packages.get(name))
            .map(|package| &package.source);
        // `false` sorts first, and the sort is stable.
        options.sort_by_key(|candidate| Some(&candidate.pin) != locked);
        Ok(options)
    }

    /// Chooses a candidate for `name` and keeps solving; backs up to the next
    /// candidate when that fails.
    fn choose(&mut self, state: State, name: &PackageName) -> Result<State, Failure> {
        let options = self.options_for(&state, name)?;
        if options.is_empty() {
            self.record_conflict(&state, name)?;
            return Err(Failure::Conflict);
        }
        for candidate in options {
            let metadata = self.metadata_for(name, &candidate)?;
            let mut next = state.clone();
            for (dependency_name, dependency) in &metadata.dependencies {
                next.queue.push_back(Requirement {
                    name: dependency_name.clone(),
                    dependency: dependency.clone(),
                    requirer: Requirer::Package {
                        name: name.clone(),
                        version: candidate.version.clone(),
                    },
                });
            }
            next.chosen.insert(
                name.clone(),
                Chosen {
                    candidate,
                    metadata,
                },
            );
            match self.solve(next) {
                Ok(done) => return Ok(done),
                Err(Failure::Conflict) => continue,
                Err(fatal) => return Err(fatal),
            }
        }
        Err(Failure::Conflict)
    }
}
