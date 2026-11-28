# Conformance suite

Language-independent test data for Oak clients.

`manifest/valid/*.toml` must be accepted. Every `manifest/invalid/*.toml` begins
with a `# error: <code>` line and must be rejected with that code (see
`docs/spec/manifest.md`). Any client can run these files against its own parser.
