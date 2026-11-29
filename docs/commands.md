# Commands

All commands accept `-C DIR` to act on another directory than the current one,
and `--color auto|always|never`. Errors go to standard error as
`error: <message>` and the exit status is 1 (2 for a command line that does not
parse).

## Output

| Situation | Colour | Spinner |
|-----------|--------|---------|
| Output is piped or redirected (CI logs) | no | no |
| Terminal | yes | yes |
| Terminal with `NO_COLOR` set to anything non-empty | no | yes |
| `TERM=dumb` | no | no |
| `--color always` | yes | only on a terminal |
| `--color never` | no | as for a terminal |

Colour is decided separately for standard output and standard error. The
width used to cut the spinner line is `COLUMNS`, or 80. What is printed without
colour is exactly what a pipe receives.

## `oak init [NAME]`

Creates `oak.toml` (a `library` at version 0.1.0). Without `NAME` the package is
named after the directory: lowercased, anything but letters, digits and `_`
turned into `-`. Fails if `oak.toml` exists.

## `oak install [--locked]`

See [install.md](install.md).

## `oak add SPEC [--version RANGE | --tag TAG | --branch BRANCH | --rev COMMIT]`

Adds a dependency to `oak.toml` and installs it.

| SPEC | Meaning |
|------|---------|
| `github:owner/repo`, `gitlab:…`, `codeberg:…` | A repository on a known host |
| `github:owner/repo@^1.2` | The same, with a version range |
| `https://…`, `ssh://…`, `user@host:path` | Any git repository |
| `@acme/math`, `geom`, `@acme/math@^1` | A package name, looked up in the [registry](registry.md) |
| `./dir`, `../dir`, `/dir` | A local directory (relative to the project) |

- The name it is added under is the one in the package's own `oak.toml`.
- With no revision, the newest version tag is used and written as `^X.Y.Z`.
  A repository with no version tags needs `--tag`, `--branch` or `--rev`.
- At most one revision: a range after `@`, or one flag. A local directory has
  none.
- Dependencies on a known host with a version range are written in the shorthand
  (`"@acme/math" = "github:acme/math@^1.2.0"`), anything else as a table.
- Adding a name that is already there replaces the entry. Its comments and the
  spacing of the line stay.
- If the installation fails (a conflict, an unreachable repository) `oak.toml`
  is put back as it was.

- A package added by name is looked up once, in the registry chosen by
  `--registry URL`, else the `OAK_REGISTRY` environment variable, else
  `registry = "URL"` in `config.toml` in the Oak home. What is written to
  `oak.toml` is the package's repository, never the registry, so `oak install`
  does not need it. The repository must call the package by the name it is
  listed under. See [registry.md](registry.md).

Only the entry is edited: the rest of `oak.toml`, comments included, is left as
written.

## `oak remove NAME`

Removes the entry from `oak.toml`, the package from `dryad_modules/` and, if
nothing else needs them, its dependencies from `oak.lock`.

## `oak update`

Resolves again ignoring `oak.lock`, taking the newest versions `oak.toml`
allows, and installs them. (Updating a single package comes later.)

## `oak tree [--json]`

The packages in `oak.lock` as a tree below the project's own dependencies. A
package that appears in several places is expanded the first time; later
occurrences are marked `(*)`. Reads `oak.lock` only: nothing is fetched.

```text
@acme/geom 0.3.0
└── @acme/math 1.2.0
@acme/math 1.2.0 (*)
```

JSON is an array of `{name, version, repeated, dependencies}`.

## `oak why NAME [--json]`

Every chain of dependencies from the project to `NAME` (at most 100):

```text
@acme/geom > @acme/math
@acme/math
```

JSON is `{package, paths}`, with `paths` a list of lists of names. A package that
is not in `oak.lock` is an error.
