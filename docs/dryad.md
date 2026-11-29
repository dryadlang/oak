# Using packages from Dryad

`oak install` puts every package in `dryad_modules/` at the project root, and the
Dryad runtime looks there when it resolves an import. Nothing else is needed:
run your program from the project directory.

```sh
oak add github:acme/math
```

```dryad
// main.dyd
import { Math_Double } from "@acme/math";
print(Math_Double(21));
```

```sh
dryad main.dyd        # 42
dryad --vm main.dyd   # the same, on the bytecode VM
```

## Layout

A package named `@acme/math` is installed at `dryad_modules/@acme/math/` and one
named `geom` at `dryad_modules/geom/`. The directory is the package's own files
and nothing else is added, except `oak.toml`. `dryad_modules/.oak-state.toml` is
Oak's record of what it installed; leave it alone.

## What `import "name"` means

| Import | Resolves to |
|--------|-------------|
| `"@std/…"` | The standard library |
| `"./x"`, `"../x"` | A file relative to the importing file |
| `"@vendor/pkg"` | An installed package. Searched in `DRYAD_LIBRARY_PATH`, then `dryad_modules/` |
| `"name"` (no scope) | A file or directory in the project first; if there is none, an installed package |

The project comes first for unscoped names so that installing a package never
changes what an existing import means. Give a local file the same name as a
dependency and the file wins; scoped names have no such ambiguity.

A package directory resolves to the file named after it: `@acme/math` is
`dryad_modules/@acme/math/math.dyd` (`.dryad` also works). That file is the
package's entry point and re-exports whatever the package offers. Other files
can be imported by their path, `"@acme/math/extra"` (unscoped: `"math/extra"`).

## Writing a package

```text
math/
├── oak.toml          # name = "@acme/math", version = "1.2.0"
└── math.dyd          # the entry point: the last segment of the name
```

- Name the entry file after the last segment of the package name. The manifest
  has an `entry` field, but the Dryad runtime does not read it yet: only this
  naming is found.
- Tag releases `v1.2.0`; the version in `oak.toml` must agree.
- Import your own dependencies by name, as an application does:
  `import { Math_Double } from "@acme/math";`. They are installed next to you
  in the project's `dryad_modules/`, so there is one copy of each, which is why a
  project can have only one version of a package.
- No install scripts run: a package is its files.

## Which `dryad` commands know about packages

Running a script, with or without `--vm`, finds installed packages. (`dryad
check` only validates syntax and resolves no imports.) The older `dryad install` command reads `dryad.toml` and copies local directories;
it is separate from Oak and does not produce a lockfile.

## Checked in CI

`crates/oak-core/tests/dryad.rs` installs real git packages (one scoped, one
unscoped depending on it) and runs a program that imports both on the
interpreter and on the VM. CI builds `dryad` from `dryadlang/source` for it.
To run it locally:

```sh
DRYAD_BIN=/path/to/dryad cargo test -p oak-core --test dryad
```

Without `DRYAD_BIN` the tests are skipped with a message.
