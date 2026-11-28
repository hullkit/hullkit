# mycli: WASM plugin prototype with permission-gated host functions

A Rust CLI host (`mycli`) that installs and runs third-party plugins compiled to
WebAssembly. A plugin runs in a sandbox with **no** ambient access to files, env
vars, network, or processes. It gets only what it declared in its manifest and
the user approved at install.

This is a prototype to evaluate the design. It is not production code.

It predates the Hullkit name and the [spec](../docs/spec.md), and it differs from
the spec on purpose: it uses WASI preview 1 modules with a hand-written pointer
ABI, where the spec uses components and WIT. Its measurements are the baseline
the spec's performance budgets start from. Milestone 1 replaces it with the real
packages.

## Layout

| Path | What |
|---|---|
| `host/` | The `mycli` binary: plugin manager, sandbox, host functions |
| `sdk/` | `mycli-plugin-sdk`: what plugin authors depend on |
| `plugins/demo/` | Uses every permission type |
| `plugins/sneaky/` | Declares one narrow permission, then tries to escape the sandbox |
| `e2e.sh` | End-to-end tests (builds everything, uses a temp data dir) |

## Try it

```bash
rustup target add wasm32-wasip1
```

```bash
./e2e.sh
```

Or by hand:

```bash
cargo build --release -p mycli
cargo build --release --target wasm32-wasip1 -p demo-plugin
./target/release/mycli plugins install target/wasm32-wasip1/release/demo.wasm
./target/release/mycli --help
./target/release/mycli hello Ada
```

## How it works

### Publishing a plugin
A plugin is **one `.wasm` file** that runs on every OS and CPU. Its manifest is
embedded in a `mycli:manifest` custom section by the SDK's `manifest!` macro:

```rust
mycli_plugin_sdk::manifest!(r#"{
  "api": 1, "name": "demo", "version": "0.1.0",
  "commands": [{"id": "fetch", "summary": "HTTP GET a URL"}],
  "permissions": ["net:api.example.com"]
}"#);
```

Build with `cargo build --release --target wasm32-wasip1`, then host the file anywhere
(GitHub release, S3, any URL) and publish its SHA-256.

### Installing a plugin
`mycli plugins install <path|url> [--sha256 <hex>] [--yes]`

1. Download, then verify the SHA-256 if given.
2. Read the manifest from the custom section **without running any plugin code**.
   Reject unknown host-API versions, invalid names, and imports the host does not provide.
3. Reject command collisions. Built-in commands always win, and two plugins can never
   provide the same command, so there is no silent precedence rule.
4. Show the requested permissions with risk hints and ask for consent. On an upgrade,
   newly requested permissions are marked `NEW`. Closed or empty stdin counts as "no".
5. Precompile to native code **locally** (`plugin.cwasm`). The cache is never downloaded,
   because loading a cache is `unsafe` in wasmtime.
6. Record it in `registry.json`.

`--help` and command routing read only `registry.json`. No plugin code is loaded
until you run one of its commands.

### Permissions

| Permission | Enforced by | Grants |
|---|---|---|
| `env:<VAR>` | WASI env | one environment variable |
| `fs:read:<dir>` | WASI preopen | read-only access to `<dir>`; `$CWD` means the current directory |
| `fs:write:<dir>` | WASI preopen | read-write access to `<dir>` |
| `net:<host>[:<port>]` | host function | HTTP GET to that exact host; ports 80/443 if no port given. Redirects are **not** followed. |
| `exec:<program>` | host function | run `<program>` from PATH with any arguments. **High risk:** the program itself is not sandboxed. |

No wildcards. Grants are all-or-nothing per install in this prototype.

### Host ABI (`mycli` import module, API v1)

| Function | Permission |
|---|---|
| `log(level, ptr, len)` | none |
| `http_get(url_ptr, url_len) -> i64` | `net:` |
| `exec(cmd_ptr, cmd_len, args_json_ptr, args_json_len) -> i64` | `exec:` |
| `result_read(ptr, cap) -> i32`, `error_read(ptr, cap) -> i32` | none |

A call returns the byte length of a result the host holds (`>= 0`), `-1` if the
permission is denied, or `-2` for other failures. The SDK wraps this as
`sdk::http_get(url) -> Result<String, Error>` and so on.

### Limits

| Env var | Default | Effect |
|---|---|---|
| `MYCLI_PLUGIN_TIMEOUT_MS` | 30000 | epoch-interruption watchdog stops runaway plugins |
| `MYCLI_PLUGIN_MAX_MEMORY_MB` | 256 | linear-memory cap; exceeding it traps |
| `MYCLI_DATA_DIR` | `~/.local/share/mycli` | where plugins and the registry live |
| `MYCLI_DEBUG` | unset | print cache hit/miss timings |

## Measured results

Linux x86_64, 4-core Xeon, release build. Timings are the median of 30 interleaved
runs; peak RSS is the process's own `VmHWM`, read via `MYCLI_DEBUG=1`.

| Command | Median | p90 | Peak RSS |
|---|---|---|---|
| `mycli --help` (registry only, no plugin loaded) | 1.8 ms | 1.9 ms | 5.4 MB |
| `mycli hello` (precompiled cache) | 3.0 ms | 3.3 ms | 11.1 MB |
| `mycli cat Cargo.toml` (`fs:read` grant) | 3.3 ms | 3.7 ms | 11.9 MB |
| `mycli fetch http://127.0.0.1:8765/…` (`net` grant) | 3.9 ms | 4.3 ms | 11.3 MB |
| `mycli git-log` (`exec` grant; RSS is the host only, not `git`) | 4.7 ms | 5.2 ms | 11.1 MB |
| `mycli plugins install demo.wasm --yes` (hash + validate + precompile) | 70 ms | n/a | n/a |

| Artifact | Size |
|---|---|
| `mycli` host binary (wasmtime + WASI + rustls HTTP; no LTO) | 19.0 MB |
| `demo.wasm` (published, works on every platform) | 158 KB |
| `plugin.cwasm` (local cache) | 498 KB |

`e2e.sh` covers 31 cases and all pass, including these sandbox checks:

- `../` and absolute-path escapes from the `$CWD` grant are blocked.
- Undeclared env vars, files, `exec` and other hosts/ports are blocked.
- An allowed URL that redirects to an unapproved port is not followed.
- An infinite loop stops 7 ms after a 1 s limit, and a 1 GiB allocation hits the 256 MiB cap.
- Collisions are rejected, a missing or corrupt cache is rebuilt, and a tampered `plugin.wasm` is refused.

Two findings from building it:

- **The optimizer can remove a plugin's work.** An unused `vec![1u8; 1 << 30]` was optimized away, so the first
  memory-limit test passed for the wrong reason. Test plugins must `black_box` their work.
- **The manifest is stored twice.** `manifest!` also leaves a copy of the JSON in the data section (about 600 bytes).
  It's harmless, but the custom section is the one the host trusts.

## Known gaps (prototype)

- Only WASI preview 1 modules (`wasm32-wasip1`), not the component model.
  Typed interfaces (WIT) would replace the hand-rolled pointer ABI.
- HTTP: GET only, no request headers, no env proxy support, 10 MiB response cap.
- `exec:` is coarse. Many programs (`git`, `sh`, `curl`) can do almost anything given
  arbitrary arguments; an argument allowlist would be needed for real use.
- No hooks (init/prerun), no flag parsing by the host, no per-permission partial grants,
  and no signature verification beyond `--sha256`.
- Only tested on Linux x86_64.
