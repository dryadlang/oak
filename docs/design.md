# Oak design

Oak is the package manager for the Dryad language. It reads git repositories and
installs library packages into the current project. This is a fresh design for
the current language and codebase; nothing is carried over from the old
prototypes.

## Principles

1. **The spec is the product, Oak is the reference client.** npm, pnpm and Yarn
   coexist because they agree on `package.json`, the registry protocol and the
   `node_modules` resolution rules. Oak does the same: the manifest, the
   lockfile and the install layout are specified in `docs/spec/`, independent of
   this implementation. Anyone can write another client.
2. **Small crates with narrow traits.** Fetching, resolving, storing and linking
   are separate pieces behind traits, so a different strategy (a registry
   source, a content-addressed linker) is a new implementation, not a rewrite.
3. **No code runs at install time.** No install scripts. Installing a package
   only copies files.
4. **Reproducible.** `oak.lock` pins every dependency to a commit and a tree
   hash. Installing from the lockfile gives byte-identical trees.
5. **Sober interface.** Plain, scriptable output by default (`--json` for
   machines); a restrained TUI only when attached to a terminal.

## Files

| File | Purpose |
|------|---------|
| `oak.toml` | Manifest: the package and its dependencies |
| `oak.lock` | Resolved, pinned dependency graph (committed) |
| `dryad_modules/` | Install directory. The Dryad runtime already searches it, so nothing changes in the language |
| `~/.oak/store/` | Shared, content-addressed cache of fetched trees |

### oak.toml

```toml
[package]
name = "@acme/geom"          # @vendor/name, as the module loader expects
version = "1.2.0"
type = "library"             # only libraries are installable
entry = "src/geom.dyd"       # main module
dryad = ">=2.0"              # language versions it supports
description = "2D geometry"
license = "MIT"

[dependencies]
"@acme/math" = { git = "https://github.com/acme/math", version = "^1.0" }
"@acme/color" = { git = "https://github.com/acme/color", tag = "v0.3.1" }
"@acme/draft" = { git = "https://github.com/acme/draft", branch = "main" }
"@acme/local" = { path = "../local" }
"@acme/short" = "github:acme/short@^2"   # shorthand for the git form
```

A git dependency selects a revision by exactly one of `version` (a semver range
matched against `v*` tags), `tag`, `rev` or `branch`.

### oak.lock

TOML, generated, never edited by hand. One entry per package: name, version,
source URL, the resolved commit, and a `sha256` of the canonical file tree
(sorted paths, contents, executable bit). A mismatch on install is an error.

## Resolution rules

The Dryad runtime resolves imports by name, so a project can load **one version
of each package**. Oak therefore resolves to a single version per name and
reports a conflict (who asked for what) instead of nesting copies. This is a
property of the language, and it is stated in the spec.

Resolution is deterministic: highest version satisfying all ranges, ties broken
by name.

## Architecture

A Cargo workspace:

| Crate | Responsibility | Depends on IO |
|-------|----------------|---------------|
| `oak-spec` | Types and parsing for manifest, lockfile, names, versions; validation | no |
| `oak-resolve` | Dependency graph, semver solving, conflict reports | no (reads through a `Source` trait) |
| `oak-source` | `Source` implementations: git, path | yes |
| `oak-registry` | Finding a repository by package name: the `Registry` trait and the git index | yes |
| `oak-store` | Content-addressed cache, tree hashing | yes |
| `oak-link` | `Linker` implementations: copy (default), hard link from the store | yes |
| `oak-core` | Orchestrates fetch, resolve, lock, link into operations that emit events | yes |
| `oak` | CLI (clap) and the TUI renderer | yes |

`oak-core` reports progress as a stream of events. The plain printer and the TUI
are two consumers of the same stream, so behaviour never differs between them.

### Extension points

- **Sources** (`Source` trait): where packages come from. v1: git, path.
- **Linkers** (`Linker` trait): how the install directory is built.
- **External subcommands**: `oak foo` runs `oak-foo` from `PATH`, as git and
  cargo do. Tools like an audit or a publisher need no change to Oak.
- **Spec conformance tests**: a fixture suite any client can run against its own
  implementation.

## Commands (v1)

| Command | Does |
|---------|------|
| `oak init` | Create `oak.toml` |
| `oak add <spec>` | Add a dependency (`github:user/repo@^1`, a git URL, a path) and install |
| `oak remove <name>` | Remove it |
| `oak install` | Install from `oak.lock` (resolve first if missing or stale); `--locked` fails instead of updating |
| `oak update [name]` | Re-resolve to newer allowed versions |
| `oak tree` | Print the dependency tree |
| `oak why <name>` | Show what requires a package |
| `oak build` | Optional: compile installed packages to `.dyl` through `dryad compile --lib` |

## Interface

Plain output by default: one line per event, no colour unless attached to a
terminal, `NO_COLOR` respected, `--json` for machine output (`tree`, `why`).
When stdout is a terminal, `install`, `add`, `remove` and `update` also show
one spinner with what is happening now (resolving, fetching 2/5, linking),
above which the usual lines scroll. There is one accent colour, dim text for
what is secondary, and red for errors. A dependency conflict is printed as a
short explanation, indented under the error line.

This is an inline view, not a full-screen application: nothing takes over the
terminal, nothing needs raw mode, and what is printed stays in the scrollback.
It is a thin renderer over the event stream (`crates/oak/src/ui`) and has no
dependencies beyond the standard library; ratatui was considered and left out
because there is nothing to navigate. If an interactive view is ever wanted
(for example browsing `oak tree`), it can be added as another renderer.

## Security

- Lockfile hashes are verified on every install.
- Only `https`/`ssh` git URLs and local paths; no other transports.
- Trees are checked for path traversal and links escaping the package before
  they are linked.
- No scripts, no network access outside fetching declared sources.
- Package contents are never executed by Oak.

## Integration with Dryad

- The install directory is `dryad_modules/`, which the module loader already
  searches. Packages install as `dryad_modules/@vendor/name/`.
- Existing `dryad install` reads `dryad.toml` with local path dependencies. It
  is left alone; once Oak is stable it can point users to Oak, and the Dryad
  docs get a page for it.
- Language docs gain the module-resolution rules in the spec, so the two stay in
  one place.

## Roadmap (one pull request per step)

1. **Foundations**: workspace, CI, `oak-spec` (manifest and name parsing, with
   tests), spec documents.
2. **Lockfile and tree hashing**: `oak.lock` read/write, canonical tree hash.
3. **Sources**: git (shallow fetch by tag, rev or branch, tag listing) and path,
   behind the `Source` trait.
4. **Store**: content-addressed cache.
5. **Resolver**: semver solving over a `Source`, conflict reports.
6. **Linker and `oak install`**: build `dryad_modules/`, `--locked`.
7. **Commands**: `init`, `add`, `remove`, `update`, `tree`, `why`, JSON output.
8. **Terminal interface**: colour, a live status line, error layout.
9. **Dryad integration**: end-to-end tests that run `dryad` against an installed
   project; docs in the Dryad repository; `oak build`.
10. **Website** (`oak-website`): start clean. Documentation and a static package
    index generated from git repositories. The accounts-and-publishing registry
    is a later phase, once the protocol is settled.

## Open questions

- Package name rules for non-scoped names (the loader accepts both).
- Whether a registry index (a git repository of package metadata) is worth
  having before a hosted registry.
