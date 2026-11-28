# Oak specification

The formats Oak reads and writes, written so that other clients can implement
them. The reference implementation is the `oak-spec` crate. The
language-independent conformance suite is in
[`spec/conformance/`](../../spec/conformance/).

| Document | Covers |
|----------|--------|
| [manifest.md](manifest.md) | `oak.toml` and package names |

Planned: the lockfile, the tree hash and the install layout.
