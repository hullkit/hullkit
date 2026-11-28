# Hullkit

Hullkit is a Rust framework for building command-line tools that users extend with sandboxed WebAssembly plugins. Plugins can be written in Rust, TypeScript, Go or Python, ship as one `.wasm` file for every OS and CPU, and run with only the permissions the user approved.

**Status: design and prototype.** There is no usable release yet. The packages published as 0.0.1 on crates.io, npm and PyPI only reserve the names.

## What's here

| Path | What |
| --- | --- |
| [`docs/spec.md`](docs/spec.md) | The framework spec: packages, plugin contract, manifest, host runtime, permissions, hooks, distribution, versioning, testing, budgets and delivery plan |
| [`docs/rust-guidelines.md`](docs/rust-guidelines.md) | The Rust engineering rules every crate follows |
| [`crates/`](crates/) | The Cargo workspace: one crate per package in the spec. `hullkit-wit` (the plugin contract), `hullkit-manifest` and `hullkit-permissions` have real code so far; the rest are documented placeholders for their milestone |
| [`prototype/`](prototype/) | A working prototype of a host with permission-gated WASM plugins, with 31 end-to-end checks |

## Build and test

The toolchain is pinned in `rust-toolchain.toml`, so `rustup` installs the right version on first use.

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

The full list of checks CI runs is in [`docs/rust-guidelines.md`](docs/rust-guidelines.md#ci-baseline).

## Try the prototype

```bash
rustup target add wasm32-wasip1
```

```bash
cd prototype && ./e2e.sh
```

## License

MIT. See [LICENSE](LICENSE).
