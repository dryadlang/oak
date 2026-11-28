# oak

Package manager for the [Dryad](https://github.com/dryadlang/source) language.
Oak reads git repositories and installs library packages into your project.

Status: design phase. See [docs/design.md](docs/design.md) for the plan.

```toml
# oak.toml
[package]
name = "@acme/app"
version = "0.1.0"
type = "library"

[dependencies]
"@acme/math" = { git = "https://github.com/acme/math", version = "^1.0" }
```

Planned: `oak init`, `oak add`, `oak install`, `oak update`, `oak tree`.
