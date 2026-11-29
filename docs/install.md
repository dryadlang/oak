# Installing

```sh
oak install              # make dryad_modules/ match oak.toml
oak install --locked     # fail instead of changing oak.lock
oak install -C path/to/project
```

## What happens

1. **Read** `oak.toml` and, if there is one, `oak.lock`.
2. **Decide what to install from.** The lockfile is *current* when its
   `[requires]` table equals what `oak.toml` asks for. A current lockfile is used
   as it is. Otherwise Oak resolves (see [resolver.md](resolver.md)), keeping the
   locked versions that still fit, and writes a new `oak.lock`.
3. **Store.** Every locked git package is put in the [store](store.md) with the
   hash the lockfile records. An entry that is already there is verified, and a
   damaged one is deleted and fetched again. A fetch that does not match the hash
   stores nothing and fails.
4. **Link.** Packages are copied from the store (or from their directory, for
   path dependencies) into `dryad_modules/<name>/`. Packages Oak installed that
   are no longer wanted are removed.

## Modes

| Mode | Lockfile |
|------|----------|
| default | Used while current; otherwise resolve and rewrite |
| `--locked` | Never changed. A missing or out-of-date lockfile is an error. Use it in CI |
| update (library API; the command comes later) | Locked versions are ignored; the newest allowed are taken |

## The modules directory

Oak records what it installed in `dryad_modules/.oak-state.toml` and only ever
touches those packages:

- a directory in `dryad_modules/` that Oak did not install is never replaced or
  removed, and installing a package over one is an error;
- a package is built in a scratch directory and moved into place, so a failed
  install leaves the previous version as it was;
- copies are writable, so a project can patch an installed package; the store is
  not affected.

## Rules for packages

- A package must have an `oak.toml`, and the name in it must be the name it is
  used under.
- With a version range, the tag names the version (`v1.2.0`) and the package must
  declare the same one.
- Only the project itself may use path dependencies. They are relative to the
  project, kept in the lockfile as written, and copied again on every install
  because their files can change.
- The lockfile pins commits, not tags, so a tag that is moved afterwards changes
  nothing.

## Output

One line per event, plain text, then a summary:

```text
Resolving dependencies
Wrote oak.lock
  fetched @acme/math 1.2.0
  + @acme/math 1.2.0
  + @acme/geom 0.3.0
Installed 2 packages (2 fetched, 0 cached)
```

On a terminal the same lines appear, with the markers (`+`, `fetched`) coloured,
and a spinner line below them says what is going on: `Resolving dependencies`,
`Fetching @acme/math 1.2.0 (1/2)`, `Linking packages`. The spinner is removed
before the summary. See [commands.md](commands.md#output) for when each applies.

Errors go to standard error as `error: <message>` with exit status 1. When the
message has several lines (a conflict, for example) the first follows `error:`
and the others are indented two spaces.
