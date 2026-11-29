# Hullkit Rust Guidelines

These are the engineering rules for every Rust crate in this repository. The workspace configuration (lints, profiles, `clippy.toml`, `deny.toml`, CI) enforces the rules that tools can check; reviewers enforce the rest.

**MUST** rules can only be broken with a recorded design decision. **SHOULD** rules can be broken with a concrete reason given in review. **MAY** marks options.

## Sources

| Source | Status |
| --- | --- |
| [Rust Engineering Best Practices](https://gist.github.com/auser/c3161f55a8393faa8af5ddda68c6befa) (auser) | Merged: every section is reflected below, adapted to Hullkit |
| [Microsoft Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/guidelines/index.html) | **Pending.** Not merged yet: the site could not be reached from the environment this document was written in. Where it conflicts with these rules, the conflict will be resolved and recorded here. |

## Workspace layout

All crates live in `crates/`, share one `Cargo.lock`, and inherit version, edition (2024), MSRV, license and lints from the root `Cargo.toml`. `prototype/` is a separate workspace and is not covered by these rules.

| Crate | Layer | Memory profile |
| --- | --- | --- |
| `hullkit-wit` | Contract | Strict heapless (`no_std`) |
| `hullkit-manifest` | Contract | Allocation-conscious |
| `hullkit-permissions` | Host library | Strict heapless (`no_std`) |
| `hullkit-runtime`, `hullkit-parser`, `hullkit-help`, `hullkit-core`, `hullkit-registry-client` | Host library | Allocation-conscious |
| `hullkit-plugins`, `hullkit-autocomplete`, `hullkit-update`, `hullkit-not-found` | Host extension | Allocation-conscious |
| `hullkit-sdk` | Guest SDK | Allocation-conscious |
| `hullkit`, `hullkit-test`, `hullkit-conformance` | Tooling | Allocation-conscious |
| `hullkit-alloc-counter` | Test support | Not applicable (never shipped) |

Strict-heapless crates hold the logic that must be provably bounded: the contract and the permission grammar. Anything that needs the file system, network, CLI parsing, async runtimes, telemetry or rich error reporting lives in an allocation-conscious crate around them.

## Memory profiles

Every crate MUST declare its profile in a `# Memory profile` section of its crate docs, and performance-sensitive public operations SHOULD restate it in their own docs.

| Profile | Meaning | Use for |
| --- | --- | --- |
| Strict heapless | No heap storage at all. `#![no_std]`, no `alloc`. | Contract types, permission grammar, parsers and kernels that must be proven bounded |
| Allocation-free steady state | May allocate during setup; the named operation and everything it calls never allocates or reallocates afterwards. | Per-command and per-request hot paths in long-running hosts |
| Allocation-conscious | Allocates only at explicit, justified boundaries, bounded where possible, measured where performance matters. | CLIs, the host, tooling, the plugin manager |

Rules for strict-heapless crates:

- The crate root MUST start with `#![no_std]`, `#![forbid(unsafe_code)]` and `#![deny(clippy::disallowed_macros, clippy::disallowed_types)]`, which turn on the heap guardrails in `clippy.toml`. The guardrails catch direct use of `Box`, `String`, `Vec`, `format!` and `vec!`, not allocation hidden in dependencies, so they support review rather than replace it.
- MUST NOT use `extern crate alloc`, heap collections (`Vec`, `String`, `Box`, `Rc`, `Arc`, maps, sets, `VecDeque`, `BinaryHeap`, `PathBuf`, `OsString`), allocating conversions (`to_vec`, `to_string`, `to_owned`, `collect` into owned containers, `Cow::into_owned`), small-vector types that can spill to the heap, lazy initialization that allocates, or logging, tracing and error-context code that has not been audited.
- A preallocated `Vec` that never grows is still heap memory: it is not strict heapless.
- Large buffers MUST NOT go on the stack. Use caller-supplied memory, statics or bounded arenas, and keep recursion bounded and documented.
- Formatting writes into a caller-supplied `fmt::Write` sink; a fixed-capacity sink returns `fmt::Error` when full.
- `sort_unstable*` and `select_nth_unstable*` sort in place; still keep a stable order when output must be deterministic.

Claims of allocation freedom MUST say which of these they mean: "does not call `Vec::new`", "no allocation on the tested path", "no allocation for any valid input, including everything it calls", or "never uses the heap". Only the last is a strict-heapless guarantee, and none of them can be shown by reading the source or running one benchmark.

## Types and API design

- Make invalid states unrepresentable: newtypes for IDs and units, enums instead of booleans and sentinel values, `Option` for absence, `Result` for recoverable failure, type-state when lifecycle rules matter, fixed-width integers at serialization and FFI boundaries, private fields by default.
- Make costs visible in signatures: allocation, capacity, ownership transfer, mutation, blocking versus async, panics and thread safety. Avoid hidden global state, implicit initialization, hidden retries and environment-dependent defaults.
- Borrow by default: take `&str`, `&[T]` and `&Path`, not `&String`, `&Vec<T>` or `&PathBuf`. Take ownership only when the function keeps the value. Never clone just to satisfy the borrow checker; fix the ownership model instead.
- Pass small `Copy` values by value when that reads more clearly; borrow large or non-`Copy` values unless the function consumes them.
- Follow the conversion naming convention: `into_*` consumes `self`, `to_*` creates an owned value and may allocate, `as_*` returns a cheap borrowed view. Document any conversion that allocates.
- Prefer contiguous data with indexes and offsets over pointer-linked graphs.
- Replace boolean parameters with enums or policy structs: `execute(ValidationMode::Strict)`, not `execute(true)`.
- Start every item private. Widen to `pub(crate)` or `pub` only for a real consumer, since public items are compatibility promises. Don't expose internal collections, synchronization primitives or third-party types unless callers need them.
- Don't use wildcard imports outside controlled preludes and tests.
- Use type-state when the extra types make legal operations clearer; keep the number of states small, and use a runtime enum when state is persisted or highly dynamic.

## Errors, panics and arithmetic

- Production code MUST NOT call `unwrap()` or `expect()` on recoverable conditions. The `unwrap_used`, `expect_used` and `panic` lints are denied workspace-wide; tests use `assert_eq!` against `Ok` and `Err` values instead.
- Panic only for programmer defects. Bad input, malformed artifacts, full buffers, I/O failures and unavailable resources are not defects and MUST return typed errors. Document any possible panic under `# Panics`.
- Library errors are focused, stable, domain-specific enums. Don't expose a dependency's error type as part of a public contract unless that is intended.
- Strict-heapless errors are small `Copy` enums with numeric fields; `Display` writes to the formatter instead of storing a `String`. Translate them into richer errors only outside the strict boundary.
- `thiserror` MAY be used in allocation-conscious library crates. `anyhow` (or a similar crate) is allowed only in binaries, never in library APIs or strict crates.
- Use `?` for plain propagation and `map_err` where the error needs translating. Don't let `?` hide meaningful retry, rollback or cleanup.
- Offsets, lengths, capacities and values read from serialized input MUST use checked arithmetic before they index or allocate. Choose the overflow behavior (checked, saturating, wrapping, or proven impossible) and document it. Never rely on debug-build overflow panics: `overflow-checks = true` is set for release builds too.

## Assertions and invariants

`debug_assert!`, `debug_assert_eq!` and `debug_assert_ne!` are for internal invariants only. Use one only when all of these hold:

1. The condition is already established by types or by release-active code.
2. It is a programming invariant, not validation of caller input.
3. Release builds stay correct without it.
4. Removing it cannot cause undefined behavior.
5. It has no side effects the program depends on.
6. Neither the condition nor the message allocates.

External input MUST be validated in all builds with a check that returns `Result`. A debug assertion MUST NOT be the precondition for `unsafe` code. Panic hooks and backtraces may allocate, so allocation-free guarantees cover success and documented error paths, not invariant-violation panics.

The `release-assertions` profile (optimized, with debug assertions and overflow checks) runs the whole test suite in CI.

## Bounds, concurrency and determinism

- Runtime work MUST have explicit limits: iterations, recursion depth, queue length, output size, temporary storage, retries, concurrency, bytes read and written. Hitting a limit returns a typed error or explicit status, never silent growth.
- Fixed-capacity structures MUST report exhaustion deterministically. They MUST NOT spill to the heap, drop or overwrite entries, or retry forever.
- Concurrency MUST NOT multiply memory without a bound: set maximum workers, queue capacities, per-worker scratch, backpressure and cancellation. Prefer worker-local reusable scratch to a shared `Mutex<Vec<_>>`.
- Where output is hashed, signed, cached or compared byte for byte (manifests, lockfiles, registry indexes), determinism is a correctness requirement. Define input order, stable IDs, total ordering and tie-breaking, seed policy, merge order, integer widths and endianness, and field order, and test them. Never rely on hash-map iteration order. Parallelism may change timing but MUST NOT change canonical output, and IDs MUST NOT come from scheduling order.
- Split rich construction from lean execution: allocating code validates and packs an artifact once; the runtime borrows the validated artifact.
- Optimized code MUST stay equivalent to a clear reference implementation, which doubles as the test oracle.

## Iterators, functions and dispatch

- Iterators are lazy; return them instead of collecting into a `Vec` when callers can consume incrementally, and avoid intermediate collections. Use a plain `for` loop when it is clearer, for example with several accumulators, early exits or explicit capacity checks.
- Review what closures capture in hot paths; prefer borrowed captures.
- Extract a function for a real boundary, an invariant or removed duplication, not to split a readable loop into fragments.
- Prefer static dispatch (generics, `impl Trait`) on hot paths and enums for small closed sets. Use `dyn Trait` for genuine runtime polymorphism at an outer boundary; `&dyn Trait` needs no heap, `Box<dyn Trait>` does. Don't box inner APIs because one outer layer needs runtime selection.
- An `async fn` is not proof of allocation freedom: executors, spawning, channels and boxed futures allocate.

## Unsafe code and FFI

- `unsafe_code = "forbid"` is set workspace-wide. There are two exceptions, each with its own lint table that sets `deny`. `hullkit-alloc-counter` allows `unsafe` in exactly one `#[expect(unsafe_code, reason = "...")]` impl. `hullkit-runtime` allows it in exactly one `#[expect]` block, which loads the host's own precompiled plugin cache with `Component::deserialize_file`; the code wasmtime's `bindgen!` generates also contains `unsafe`, so that crate cannot use `forbid`.
- Before adding `unsafe` anywhere else: show that safe code is insufficient, isolate it in the smallest module behind a safe API, add a `SAFETY:` comment to every block stating the pointer, alignment, initialization, aliasing, lifetime and concurrency invariants, enforce preconditions in release-active code or types, and add tests plus Miri coverage. That crate then gets its own lint table, like `hullkit-alloc-counter`.
- Never write an `unsafe impl Send` or `Sync` without a written proof covering all interior state, callbacks and FFI.
- Prefer a single owner, bounded message passing, immutable shared data or handles into a store over `Arc<Mutex<T>>` as a default.
- FFI boundaries MUST document ownership transfer, which side allocates and frees, pointer validity and alignment, buffer lengths, lifetimes, thread affinity, panic behavior, error representation and callback reentrancy. Panics MUST NOT unwind across FFI.

## Performance

- Don't optimize on intuition. Measure release builds on a representative workload, recording latency distributions, throughput, peak memory, allocation counts and the hardware and compiler used. The budgets in `docs/spec.md` are the targets.
- Optimize in this order: algorithmic complexity, bounded candidate sets, skipped work, contiguous layout, fewer bytes moved, fewer allocations and copies, cache locality, branch predictability, and only then SIMD or architecture-specific code.
- For long-running hosts, validate and prepare once, precompute immutable tables, allocate permitted capacity at startup, reuse worker-local scratch, and reset lengths instead of rebuilding containers.
- Inspect generated assembly selectively for critical kernels; it supplements behavioral tests and never replaces them.
- Choose LTO, codegen units, panic strategy and stripping from measurements, per binary, rather than copying a profile.

## Lints and formatting

- Lints are configured once in `[workspace.lints]` and every crate opts in with `[lints] workspace = true`. The set: `unsafe_code` forbid, `missing_docs` warn, `unused_must_use` deny, `clippy::all` deny, `clippy::pedantic` warn, and deny for `dbg_macro`, `expect_used`, `panic`, `todo`, `unimplemented` and `unwrap_used`.
- CI runs clippy with `-D warnings`, so every warning fails the build.
- `clippy::disallowed_macros` and `clippy::disallowed_types` are allowed at workspace level and denied only inside strict-heapless crates, because `clippy::all = deny` would otherwise forbid `Vec` and `String` in crates that may allocate.
- Fix warnings instead of hiding them. When a suppression is unavoidable, use `#[expect(lint, reason = "...")]` on the narrowest item. Never disable a lint workspace-wide for one call site.
- `rustfmt` owns formatting with its default settings. Spend review time on naming, structure, visibility and control flow, not layout.

## Testing

- Name tests after the condition and the expected result, for example `parse_refuses_input_longer_than_max_len`, with one behavioral reason to fail per test.
- Use the layer that fits: unit tests for algorithms and edge cases; integration tests for public APIs, crate boundaries and allocation contracts; doc tests for public examples; property tests for broad invariants; fuzzing for parsers, decoders and unsafe boundaries; differential tests between optimized and reference code.
- Bounded and allocation-free APIs MUST be tested with empty input, one element, exact capacity, capacity minus one, the maximum declared capacity, malformed offsets and lengths, overflow boundaries, duplicate and equal keys, deterministic tie-breaking, repeated warm runs, and every recoverable error variant.
- Allocation-free contracts get a dedicated integration test named `no_alloc.rs` that installs `hullkit_alloc_counter::CountingAllocator`, takes a snapshot after setup, runs the operation, and asserts the counts did not change. Run it alone with `--test-threads=1`. `crates/hullkit-permissions/tests/no_alloc.rs` is the template.
- Keep snapshot tests small, deterministic and reviewable, and never a substitute for precise assertions.

## Documentation and comments

- Comments explain why: invariants, algorithm choices, compatibility constraints, safety proofs, measured tradeoffs, spec references. Don't narrate what the code obviously does.
- Public items document, where they apply: purpose, inputs and outputs, ownership, an `# Allocation` section, limits and capacity behavior, `# Errors`, `# Panics`, `# Safety`, determinism, complexity, and an example that compiles as a doc test.
- Every committed `TODO` references an issue: `// TODO(#42): ...`. The `todo!()` macro is denied.
- If a comment states something a type, constructor, validation or test could enforce, enforce it instead.

## Dependencies, features and toolchain

- Keep dependencies minimal, especially in strict and core crates; don't add a crate for a trivial helper. Treat build scripts and proc macros as supply-chain code.
- Disable default features deliberately and test the intended feature combinations, including `--no-default-features` for strict crates.
- `Cargo.lock` is committed. `cargo deny check` enforces the license allowlist, advisories, duplicate versions and allowed sources in `deny.toml`.
- Toolchain: `rust-toolchain.toml` pins Rust 1.100.1 so fmt and clippy behave the same everywhere. MSRV is 1.98, the latest stable minus two releases, set as `rust-version` in `Cargo.toml` and checked in CI. Raise both together, deliberately, and don't use newer syntax or APIs without raising the MSRV.

## CI baseline

| Job | Commands |
| --- | --- |
| fmt and clippy | `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` |
| conformance fixture | `cargo run -p hullkit -- build --path crates/hullkit-conformance/fixtures/plugin`, uploaded once for every platform |
| test (Linux x64 and arm64, macOS arm64 and x64, Windows x64) | `cargo run -p hullkit-conformance --locked -- <shared fixture>`; `cargo test --workspace --locked`; `cargo test --workspace --doc --locked`; `cargo test --workspace --profile release-assertions --locked`; `cargo test -p hullkit-permissions --test no_alloc --locked -- --test-threads=1` |
| strict crates without std | `cargo check -p hullkit-wit -p hullkit-permissions --no-default-features --locked`; `cargo build -p hullkit-wit -p hullkit-permissions --target thumbv7em-none-eabihf --locked` |
| MSRV | `cargo +1.98.0 check --workspace --all-targets --locked` |
| dependency policy | `cargo deny check` |
| docs | `cargo doc --workspace --no-deps --locked` with `RUSTDOCFLAGS=-D warnings` |

Miri cannot run `hullkit-runtime`, because wasmtime executes generated machine code; its one `unsafe` block is covered instead by tests that load, corrupt and rebuild the cache. When other unsafe code lands, add `cargo miri test` for that crate. Benchmarks used as merge gates need stable fixtures, warmup, hardware metadata and noise-aware thresholds; noisy microbenchmarks are never a hard correctness gate.

## Review checklist

- **Correctness and API:** invalid states are unrepresentable; caller failures are typed errors; integer and range math is checked before indexing; panics are rare and documented; ownership transfer is intentional; nothing is public without a consumer.
- **Allocation and bounds:** the memory profile is declared; hot paths don't allocate; inputs are borrowed and outputs caller-owned where it matters; capacities are finite and exhaustion is an explicit error; hidden allocation through formatting, telemetry, async, traits, callbacks, FFI and dependencies has been checked.
- **Assertions:** each `debug_assert!` meets all six conditions above.
- **Performance and determinism:** optimizations are measured; layout is contiguous; there are no needless clones or intermediate collections; canonical output does not depend on scheduling or hash order; optimized paths have a reference and equivalence tests.
- **Safety and concurrency:** `unsafe` is absent or isolated with full `SAFETY:` comments; FFI ownership rules are written down; queues, workers, retries and temporary storage are bounded.
- **Tests and docs:** success, capacity, malformed-input and error paths are tested; allocation-free claims have a `no_alloc` test; public APIs document allocation, errors, panics, limits and determinism; TODOs reference issues.

## Anti-patterns

Unless a recorded decision justifies them, these are rejected in review:

- Cloning to silence the borrow checker, or taking `String` or `Vec<T>` where a borrow would do.
- Returning a `Vec<T>` from every query or parser.
- `unwrap()` on external input, or turning recoverable errors into panics.
- `debug_assert!` as validation or as an `unsafe` precondition, or with side effects inside it.
- `format!` in a strict runtime error path, or allocation hidden behind logging or error context.
- Calling a preallocated `Vec` "heapless", or relying on a small-vector type that can spill.
- Boxing futures or traits on a hot path without measuring and documenting it.
- Unbounded channels, retries, recursion or task creation.
- Canonical IDs assigned from thread completion order.
- Abstractions that hide bounds and memory access behind a cleaner-looking API.
- `unsafe` before safe code has been shown to be insufficient.
- Disabling a lint globally to accommodate one call site.
- Claiming allocation freedom from source inspection or a single benchmark input.
