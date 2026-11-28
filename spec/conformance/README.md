# Conformance suite

Language-independent test data for Oak clients.

`manifest/` and `lockfile/`: every file in `valid/` must be accepted. Every file
in `invalid/` begins with a `# error: <code>` line and must be rejected with that
code (see `docs/spec/manifest.md` and `docs/spec/lockfile.md`).

`tree-hash/vectors.toml`: trees and the hash each must produce
(`docs/spec/tree-hash.md`).

Any client can run these files against its own implementation.
