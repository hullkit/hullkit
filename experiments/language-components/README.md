# Experiment: TypeScript and Python plugins

**Question (milestone 0):** how large are TypeScript and Python plugin components, how long do they take to install, and how fast do they start, compared with Rust? And do their toolchains import only the contract functions a plugin calls?

**Answer:** they start fast enough (3 to 5 ms from the precompiled cache, within the 10 ms budget) but are 200 to 300 times larger than Rust, take 3.5 to 5.3 seconds to precompile at install, and use about three times the memory. Unlike Rust, both import every function of an interface they use, so a TypeScript or Python plugin built against a newer contract minor will not install on an older host even if it never calls the new functions.

## Setup

- The same toy plugin as the [version-linking experiment](../version-linking/README.md): it imports `exp:plugin/host` (`hello`) and exports `commands.run`, which returns a greeting.
- **Rust** (`rust/`): `wit-bindgen` 0.63, built for `wasm32-wasip2`. The baseline.
- **TypeScript** (`ts/`): written in TypeScript, type-checked against declarations from `jco types` and compiled with `tsc` 5.9.3, then turned into a component with `jco` 1.42.0 and `componentize-js` 0.23.0 (the StarlingMonkey JavaScript engine). `ts-min` disables every optional WASI feature (`--disable all`).
- **Python** (`python/`): `componentize-py` 0.25.1 (CPython).
- **Host** (`host/`): wasmtime 51 with WASI and WASI HTTP. It precompiles each component to native code, as a Hullkit host does at install, then runs each one cold in a new process from that cache, 20 times in shuffled order, timing each phase and reading its own peak memory (`VmHWM`).
- One Linux x86_64 machine with 4 cores, Rust 1.100.1, Node.js 22, Python 3.13. Reproduce with `./run.sh`.

## Size and build

| Plugin | Build time (s) | Component (MB) | Precompile at install, median of 3 (ms) | Precompiled cache (MB) |
| --- | --- | --- | --- | --- |
| rust-1.0.0 | 0.3 | 0.06 | 36 | 0.20 |
| ts-1.0.0 | 5.6 | 12.00 | 5291 | 33.79 |
| ts-min-1.0.0 | 5.4 | 11.96 | 5079 | 33.67 |
| python-1.0.0 | 5.5 | 18.34 | 3526 | 32.89 |

## Cold start from the precompiled cache (median of 20 runs, one process each)

| Plugin | Load cache (ms) | Instantiate (ms) | First call (ms) | Total, median (ms) | Total, p90 (ms) | Peak RSS (MB) |
| --- | --- | --- | --- | --- | --- | --- |
| rust-1.0.0 | 0.26 | 0.40 | 0.02 | 0.68 | 0.90 | 10.9 |
| ts-1.0.0 | 1.63 | 0.48 | 0.94 | 3.13 | 4.19 | 32.1 |
| ts-min-1.0.0 | 1.49 | 0.41 | 0.93 | 2.84 | 3.57 | 31.8 |
| python-1.0.0 | 3.54 | 0.98 | 0.35 | 4.89 | 8.44 | 29.0 |

## Per-function imports: built against 1.1.0 without calling `shout`, installed on a 1.0.0 host

| Plugin | Result |
| --- | --- |
| rust-1.1.0 | OK |
| ts-1.1.0 | INSTALL-CHECK FAILED: component imports instance `exp:plugin/host@1.1.0`, but a matching implementation was not found in the linker: instance export `shout` has the wrong type: function implementation is missing |
| python-1.1.0 | INSTALL-CHECK FAILED: component imports instance `exp:plugin/host@1.1.0`, but a matching implementation was not found in the linker: instance export `shout` has the wrong type: function implementation is missing |

Build times are incremental rebuilds. A first Rust build, including compiling its dependencies, took 14.4 s; the TypeScript and Python toolchains have no such step.

## Findings

1. **Size is dominated by the embedded runtime.** The TypeScript component is 12.0 MB and the Python one 18.3 MB, against 0.06 MB for Rust. Disabling every optional WASI feature saves 0.3%, so nearly all of it is the JavaScript engine or the Python interpreter.
2. **Install is the slow step.** Precompiling to native code takes 5.1 to 5.3 s for TypeScript and 3.5 s for Python, against 36 ms for Rust, and leaves a 33 to 34 MB cache per plugin. This breaks the spec's 500 ms install budget, which was based on a Rust plugin.
3. **Start-up is fast.** From the precompiled cache, a cold start takes 3.1 ms (p90 4.2 ms) for TypeScript and 4.9 ms (p90 8.4 ms) for Python, against 0.7 ms for Rust. Both toolchains snapshot an initialized runtime into the component, so no engine boot happens at start. Python's p90 is close to the 10 ms budget.
4. **Memory is about three times Rust's.** Peak memory of the whole host process is 32 MB with TypeScript and 29 MB with Python, against 11 MB with Rust. TypeScript sits right at the spec's 32 MB budget.
5. **TypeScript and Python import whole interfaces.** Built against 1.1.0 without calling `shout`, both were refused by a 1.0.0 host, which lacks `shout`, while the Rust build installed (the last table). So the per-function compatibility seen in the version-linking experiment holds for Rust only. The import check is still the right install gate; the remedy is to build against the oldest contract version a plugin needs.
6. **TypeScript needs glue the SDK should hide.** `jco types` generates declarations per interface but no module declaration for the import name `exp:plugin/host@1.0.0`, so `tsconfig.json` needs a `paths` entry mapping it. The Python bindings work as generated.

## Consequences for the spec

- **TypeScript and Python are viable for plugins on start-up time.** Their costs are download size, install time, disk and memory, not command latency.
- **Budgets per language**, proposed in the spec from these measurements with headroom: component at most 25 MB, install at most 8 s, precompiled cache at most 48 MB, peak memory at most 48 MB, cold start at most 10 ms p90.
- **Show progress while installing** TypeScript and Python plugins, since precompiling takes seconds.
- **SDKs build against the oldest contract minor a plugin needs**, because TypeScript and Python components import whole interfaces.
- **Open question:** every TypeScript plugin carries its own copy of the same JavaScript engine, and every Python plugin its own interpreter. Sharing one runtime across plugins could cut download and disk use, but the component model does not support it today.

## Not measured

- Plugins that do real work: imports beyond `hello`, HTTP requests, large dependency trees. This measures the fixed cost of each runtime.
- Go. Its toolchain (TinyGo with `wit-bindgen-go`) is not covered here.
- `componentize-js` AOT compilation (`--aot`, which uses Weval), which may change size and start time.
- macOS and Windows.
