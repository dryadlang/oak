# Oak specification

The formats Oak reads and writes, written so that other clients can implement
them. The reference implementation is the `oak-spec` crate. The
language-independent conformance suite is in
[`spec/conformance/`](../../spec/conformance/).

| Document | Covers |
|----------|--------|
| [manifest.md](manifest.md) | `oak.toml` and package names |
| [lockfile.md](lockfile.md) | `oak.lock` |
| [tree-hash.md](tree-hash.md) | The canonical hash of a package's files |
| [registry.md](registry.md) | A registry: the index that maps package names to repositories |

Planned: the install layout.
