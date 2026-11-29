# oak

Package manager for the [Dryad](https://github.com/dryadlang/source) language.
Oak reads git repositories and installs library packages into your project.

Status: `oak install` works. See [docs/design.md](docs/design.md) for the plan and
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
oak install            # resolve, fetch, lock and link into dryad_modules/
oak install --locked   # CI: never change oak.lock
```

Planned: `oak init`, `oak add`, `oak remove`, `oak update`, `oak tree`, `oak why`.
