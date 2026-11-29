# Milestone 1 budgets, measured with components

Milestone 1 re-measures the performance and size budgets in `docs/spec.md` with the real stack: a plugin written with the Rust SDK and built by `hullkit build`, installed into a release host built on `hullkit-core`, with WASI 0.2 components on wasmtime 51. The prototype measured WASI preview 1 modules.

Run it with `./run.sh` (Linux; it needs the `wasm32-wasip2` target and Python 3). `bench-host` is a minimal host: `bench-host install <plugin> [count]` installs the plugin and `count - 1` renamed copies, and any other arguments run like a CLI named `acme`. Times are wall-clock from Python, including process start, which costs about 1.0 ms for `true` on this machine. Peak memory is the host's own `VmHWM`.

## Results

Linux x86\_64, 4-core Xeon at 2.10 GHz, the same class of machine as the prototype numbers. 50 runs per row unless stated.

| Metric | Median | p90 | Peak RSS | Budget |
| --- | --- | --- | --- | --- |
| Install, including precompile (10 runs) | 42.8 ms | 46.9 ms | | ≤ 500 ms |
| `--help`, 1 plugin installed | 2.38 ms | 2.94 ms | 7.8 MB | ≤ 5 ms median |
| `--help`, 50 plugins installed | 3.11 ms | 3.88 ms | 8.2 MB | ≤ 5 ms median |
| Run `hello Ada`, cache warm | 4.38 ms | 5.22 ms | 9.4 MB | ≤ 10 ms p90, ≤ 32 MB |
| Run `hello Ada`, cache warm, 50 plugins installed | 4.78 ms | 7.17 ms | 9.7 MB | ≤ 10 ms p90, ≤ 32 MB |

| Artifact | Size | Budget |
| --- | --- | --- |
| Host binary (release, LTO, stripped) | 18.4 MB | ≤ 25 MB |
| Rust hello plugin component | 79 KB | ≤ 1 MB |

Every budget holds. With 50 plugins installed, help reads 50 manifests from `registry.json` and costs about 0.7 ms more; a command run loads only its own plugin, so it barely changes.

## A bug the first run found

The first measurement showed `--help` at 12.7 ms and command runs at 13 ms, over budget, while `--version` took 2.3 ms. The cause was the runtime's epoch thread, which enforces time limits: it slept in 10 ms ticks, and dropping the runtime joined it, so every process waited out the rest of a tick before exiting. `--version` escaped only because it exited before the thread's first sleep. The thread now parks with a timeout and is unparked on drop, and a runtime test checks that dropping takes under 5 ms. The numbers above are after the fix.
