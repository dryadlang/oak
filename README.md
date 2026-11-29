# oak

Package manager for the [Dryad](https://github.com/dryadlang/source) language.
Oak reads git repositories and installs library packages into your project.

Status: the core commands work. See [docs/design.md](docs/design.md) for the plan and
[docs/install.md](docs/install.md) for how installation behaves.

```toml
# oak.toml
[package]
name = "@acme/app"
version = "0.1.0"
type = "library"

[dependencies]
"@acme/math" = { git = "https://github.com/acme/math", version = "^1.0" }
```

```sh
oak init                         # create oak.toml
oak add github:acme/math         # add the newest version and install it
oak add github:acme/geom@^0.3
oak install --locked             # CI: never change oak.lock
oak remove @acme/math
oak update                       # newest versions oak.toml allows
oak tree                         # what is installed, and why (oak why NAME)
```

See [docs/commands.md](docs/commands.md), and [docs/dryad.md](docs/dryad.md) for
importing installed packages from Dryad.
