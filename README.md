# Hullkit

Hullkit is a Rust framework for building command-line tools that users extend
with sandboxed WebAssembly plugins. Plugins can be written in Rust, TypeScript,
Go or Python, ship as one `.wasm` file for every OS and CPU, and run with only
the permissions the user approved.

**Status: design and prototype.** There is no usable release yet. The packages
published as 0.0.1 on crates.io, npm and PyPI only reserve the names.

## What's here

| Path | What |
| --- | --- |
| [`docs/spec.md`](docs/spec.md) | The framework spec: packages, plugin contract, manifest, host runtime, permissions, hooks, distribution, versioning, testing, budgets and delivery plan |
| [`prototype/`](prototype/) | A working prototype of a host with permission-gated WASM plugins, with 31 end-to-end checks |

## Try the prototype

```bash
rustup target add wasm32-wasip1
```

```bash
cd prototype && ./e2e.sh
```

## License

MIT. See [LICENSE](LICENSE).
