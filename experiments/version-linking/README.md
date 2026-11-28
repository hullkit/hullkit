# Experiment: contract version linking

**Question (milestone 0):** can wasmtime link a plugin built against one version of the `hullkit:plugin` contract to a host that provides another version, and does it refuse the combinations semver says are incompatible?

**Answer: yes, with no extra work in the host.** wasmtime 51 resolves semver-compatible interface names in both directions, refuses incompatible ones at install time with an error that names the interface and function, and links two major versions side by side. One linker definition per compatible line is enough. The spec's fallback, linking every released minor separately, is not needed.

## Setup

- A toy package, `exp:plugin`, in seven versions (`wit/`). `host` has `hello`; from 1.1.0 it also has `shout`. `commands` exports `run`.
- `guest/`: a Rust plugin component, built with `wit-bindgen` 0.63 for `wasm32-wasip2` once per version. The `shout` feature makes it call `shout`.
- `host/`: a wasmtime 51 host that defines `exp:plugin/host` at the versions given and type-checks the plugin with `instantiate_pre`, which is what an install check does: no plugin code runs. Then it instantiates the plugin and calls `commands.run`.
- Run on Linux x86_64 with Rust 1.100.1. Reproduce with `./run.sh` (needs the `wasm32-wasip2` target).

## Results

| # | Guest built against | Host provides | Host looks up export | Expected (semver) | Result |
| --- | --- | --- | --- | --- | --- |
| 1 | 0.1.0 | 0.1.0 | 0.1.0 | link | OK: hello from host 0.1.0 (guest built against 0.1.0) |
| 2 | 0.1.0 | 0.1.3 | 0.1.0 | link (newer patch) | OK: hello from host 0.1.3 (guest built against 0.1.0) |
| 3 | 0.1.3 | 0.1.0 | 0.1.3 | link (older patch) | OK: hello from host 0.1.0 (guest built against 0.1.3) |
| 4 | 0.1.0 | 0.2.0 | 0.1.0 | refuse (0.x minor is breaking) | INSTALL-CHECK FAILED: component imports instance `exp:plugin/host@0.1.0`, but a matching implementation was not found in the linker: instance export `hello` has the wrong type: function implementation is missing |
| 5 | 1.0.0 | 1.4.0+shout | 1.0.0 | link (newer minor) | OK: hello from host 1.4.0 (guest built against 1.0.0) |
| 6 | 1.1.0-shout | 1.4.0+shout | 1.1.0 | link | OK: hello from host 1.4.0 / LOUD (guest built against 1.1.0) |
| 7 | 1.1.0-shout | 1.0.0 | 1.1.0 | refuse (host lacks shout) | INSTALL-CHECK FAILED: component imports instance `exp:plugin/host@1.1.0`, but a matching implementation was not found in the linker: instance export `shout` has the wrong type: function implementation is missing |
| 8 | 1.0.0 | 2.0.0 | 1.0.0 | refuse (new major) | INSTALL-CHECK FAILED: component imports instance `exp:plugin/host@1.0.0`, but a matching implementation was not found in the linker: instance export `hello` has the wrong type: function implementation is missing |
| 9 | 1.0.0 | 1.4.0+shout,2.0.0 | 1.0.0 | link (two majors side by side) | OK: hello from host 1.4.0 (guest built against 1.0.0) |
| 10 | 2.0.0 | 1.4.0+shout,2.0.0 | 2.0.0 | link (two majors side by side) | OK: hello from host 2.0.0 (guest built against 2.0.0) |
| 11 | 1.0.0 | 1.4.0+shout | 1.4.0 | export found by semver? | OK: hello from host 1.4.0 (guest built against 1.0.0) |
| 12 | 1.0.0 | 1.4.0+shout | 2.0.0 | export not found | EXPORT NOT FOUND: exp:plugin/commands@2.0.0 |
| 13 | 1.1.0-plain | 1.0.0 | 1.1.0 | ? (built against 1.1.0, never calls shout) | OK: hello from host 1.0.0 (guest built against 1.1.0) |

All 13 cases behaved as semver predicts. Case 13 had no prediction and is explained below.

## Findings

1. **Compatible versions link in both directions.** A plugin built against 0.1.0 links to a host providing 0.1.3 and the reverse (cases 2, 3). The same holds for 1.0.0 and 1.4.0 (case 5). Hosts need one definition per compatible line, such as `1.x` at its newest minor.
2. **Incompatible versions are refused at install, before any plugin code runs.** A 0.x minor bump (case 4), a new major (case 8), and a plugin needing a function its host lacks (case 7) all fail `instantiate_pre`. The full error names the interface and the function, for example: `component imports instance exp:plugin/host@1.1.0, but a matching implementation was not found in the linker: instance export shout has the wrong type: function implementation is missing`. That is clear enough to show users directly.
3. **Two majors side by side work** by defining both in the linker (cases 9, 10). The spec's plan to keep 1.x alongside 2.0 for 12 months needs nothing special.
4. **Export lookup is semver-aware too.** A host that looks up `commands@1.4.0` finds a plugin's `commands@1.0.0` export (case 11), so host code can use its own contract version when calling plugins.
5. **Compatibility is decided per function actually used** (case 13). A plugin built against 1.1.0 that never calls `shout` installs and runs on a 1.0.0 host, because `wit-bindgen` only imports the functions a plugin uses. This is more lenient than the manifest's `api` range: a plugin declaring `api = "^1.1"` would be refused by an `api` check on a 1.0 host even though it links. Whether TypeScript, Go and Python toolchains also import only what is used is not tested here.
6. **0.x minors are breaking** (case 4), as semver says. Every `hullkit:plugin` 0.x minor release will break every existing plugin, so draft minors should be few.
7. **wasmtime relies on semver discipline.** Its docs state that matching assumes an interface never changes within a compatible version. The type check still caught every mismatch here, but the contract must never change a published interface within a major (or within a 0.x minor).

## Consequences for the spec

- The risk "wasmtime may not link a 1.2 import against a 1.4 export without help" is resolved: it does.
- The install check is `instantiate_pre` against the host's linker; its error is the user-facing message.
- Open decision: should the manifest's `api` range stay a hard install gate, or become advisory (registry filtering and a clearer message), leaving the import check as the only gate? Finding 5 is the trade-off.
