# oak
Dryad programing language package manager.

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
cargo llvm-cov --workspace --fail-under-lines 80
```

The file formats are specified in [docs/spec](docs/spec/README.md), with a
language-independent conformance suite in [spec/conformance](spec/conformance/).
