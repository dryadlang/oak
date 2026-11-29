# Registries

A registry answers one question: where is the repository of the package called
`@acme/math`? It stores nothing else. The version, description and licence of a
package are read from the `oak.toml` in the package's own repository, so the
registry has nothing that can go stale.

A registry is consulted only when a dependency is *added* by name
(`oak add @acme/math`). The client resolves the name once and writes the
**repository** into `oak.toml`. `oak install`, `oak install --locked` and
everything after the add work without the registry, and a package that later
leaves the registry does not break projects that use it.

## Locations

A registry is chosen by `--registry URL`, then the `OAK_REGISTRY` environment
variable, then `registry = "URL"` in `config.toml` in the Oak home. There is no
built-in default: a client that has none refuses a name and says how to
configure one.

The form of the location says what kind of registry it is.

| Location | Kind |
|----------|------|
| `https://…`, `ssh://…`, `user@host:path`, `git+<url>` | A git index (below) |
| `sparse+https://…` | Reserved for a registry served over HTTP. Clients that do not implement it refuse the location |

Because the kind is part of the location, a registry with its own
infrastructure is adopted by changing a URL, not the client's behaviour: the
git index is one implementation of the `Registry` interface, and the rest of
Oak depends only on that interface.

## The git index

A git repository with this layout:

```text
registry.toml
packages/
  g/geom.toml
  a/@acme/math.toml
```

### `registry.toml`

```toml
version = 1
```

`version` is the format version. A client refuses a registry whose version it
does not know, rather than guess. Unknown fields are errors.

### Entry files

The entry for a package is `packages/<first>/<name>.toml`, where `<name>` is the
package name as written (including `@scope/`) and `<first>` is the first
character of the scope if there is one, otherwise of the name. All of a
vendor's packages are therefore in one directory.

```toml
repository = "https://github.com/acme/math"
```

| Field | Meaning |
|-------|---------|
| `repository` | The git URL of the package: `https://…`, `ssh://…` or `user@host:path`. Required. No other field is allowed |

The URL must not start with `-` and must not contain spaces or control
characters (the same rule as git dependencies in `oak.toml`).

### What a client does

1. Fetches the registry's default branch, one commit deep, into a bare local
   copy below the Oak home. Nothing from the registry is checked out.
2. Reads `registry.toml`, then the entry file, from the fetched commit. A path
   that is not a regular file (a symbolic link, a directory, a submodule) or is
   larger than 16 KiB is an error.
3. If the fetch fails but an earlier copy exists, uses it and warns. With no
   copy it is an error.
4. Looks the package up in the repository the entry names, with the usual
   rules for git dependencies, and checks that its `oak.toml` has the same
   name as the entry. Anything else is an error, and `oak.toml` is untouched.

A name with no entry is not an error of the registry: the client says that the
package is not listed and suggests adding it from its repository.

### Errors

| Code | Meaning |
|------|---------|
| `registry-syntax` | An entry or `registry.toml` is not valid TOML, has a field of the wrong type, or has an unknown field |
| `registry-no-repository` | An entry has no `repository` |
| `registry-bad-url` | `repository` is not an https, ssh or `user@host:path` git URL, or is unsafe |
| `registry-no-version` | `registry.toml` has no `version` |
| `registry-unsupported-version` | `registry.toml` names a format version the client does not know |

Conformance examples are in `spec/conformance/registry/` (entries) and
`spec/conformance/registry-root/` (`registry.toml`). A file in an `invalid/`
directory starts with `# error: <code>`.

## Publishing a package

Add one file to the registry through a pull request. The registry's own checks
confirm that the repository is reachable, that it has an `oak.toml` naming the
package as listed, and that it has at least one version tag. The first request
accepted for a name owns it.
