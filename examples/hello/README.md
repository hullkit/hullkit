# Example plugin: hello

A small Hullkit plugin written with the Rust SDK alpha. It greets people and keeps a count in its private config store, and shows typed flags and arguments, defaults, short flags, a topic, `--json` results and structured errors.

## Build and run

You need Rust with the `wasm32-wasip2` target, which the repository's `rust-toolchain.toml` installs. From the repository root:

```bash
cargo run -p hullkit -- build --path examples/hello
```

`hullkit build` compiles the crate for `wasm32-wasip2`, moves the manifest the SDK generated into the component's `hullkit:manifest` section, validates it, and checks that the plugin would install on a host. The result is `examples/hello/target/hullkit/examples-hello-0.1.0.wasm`, about 80 KB.

Run it in a development host without installing it:

```bash
cargo run -p hullkit -- run examples/hello/target/hullkit/examples-hello-0.1.0.wasm hello Ada --loud -n 2
```

```bash
cargo run -p hullkit -- run examples/hello/target/hullkit/examples-hello-0.1.0.wasm hello count --json
```

```bash
cargo run -p hullkit -- inspect examples/hello/target/hullkit/examples-hello-0.1.0.wasm
```

## How it is written

The manifest is declared as typed constants (`Manifest`, `Command`, `Flag`, `Arg`) in `src/lib.rs`. The SDK turns them into JSON at compile time, so nothing is written by hand and nothing runs at startup. The plugin implements `Plugin::run`, reads its parsed flags and arguments with `InvocationExt`, and calls the host's interfaces through `hullkit_sdk::bindings`. `export_plugin!` ties it together. Attribute macros such as `#[command]` are planned for a later SDK release.
