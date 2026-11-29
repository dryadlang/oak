# Resolution

The resolver picks **one version of every package** the project needs. The Dryad
runtime loads modules by name, so two versions of one name cannot coexist; Oak
reports a conflict instead of nesting copies.

## Inputs and output

`resolve(root, provider, options)` takes the root package's manifest and a
`Provider`, and returns a `Resolution`: for each package, its version, exact
revision, checksum and the names it depends on. `Resolution::into_lockfile`
turns it into an `oak.lock`.

The resolver does no IO. A `Provider` answers two questions:

| Question | Answer |
|----------|--------|
| `candidates(name, source)` | The revisions that satisfy a dependency, newest first. A range gives every matching tag; a tag, branch, revision or path gives one. Empty when nothing matches |
| `metadata(name, candidate)` | What it depends on, and its tree hash |

Each distinct question is asked once, however much the search backtracks. The
real provider (later) fetches through `oak-source` and `oak-store`; tests use an
in-memory one.

## How it chooses

1. Requirements are processed in order, starting with the root's dependencies.
2. For a package not chosen yet, the candidates are those that satisfy **every**
   requirement made on it so far, including requirements still waiting. A
   candidate satisfies a requirement when the provider lists its exact revision
   for that requirement, which covers ranges, tags, branches and revisions
   uniformly. Two different repositories for one name never intersect.
3. The newest candidate is tried first. A locked revision from a previous
   `oak.lock` goes first when it still fits, so installing does not move
   versions. `oak update` leaves the lockfile out and takes the newest.
4. If a choice leads to a conflict, the search backs up and tries the next
   candidate.
5. The search is deterministic: the same inputs give the same result, whatever
   order things were declared in.

A search gives up after 10 000 steps rather than run forever.

## Conflicts

When nothing works, the error lists every requirement on the package that got
furthest, who made it, and the versions that satisfy each on its own:

```text
no version of c satisfies every requirement
  a 1.0.0 requires ^1 from https://example.test/c: 1.1.0, 1.0.0
  b 2.3.0 requires ^2 from https://example.test/c: 2.0.0
```

Other errors: a provider failure (with the package name), a dependency on the
root package itself, and a git package without a checksum when writing a
lockfile.

Dependency cycles between packages are allowed.
