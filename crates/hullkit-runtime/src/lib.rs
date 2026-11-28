//! WASM runtime.
//!
//! Embeds wasmtime: engine configuration, precompile cache, WASI context from grants, host interfaces and limits.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Allocation is allowed at explicit, documented boundaries and must be
//! bounded where possible. See `docs/rust-guidelines.md`.
//!
//! # Status
//!
//! Not implemented yet. Planned for milestone 1; see `docs/spec.md`.
