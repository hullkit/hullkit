//! Host core.
//!
//! The library CLI authors build a Hullkit host with: config, plugin registry, command routing, hooks and the `run` entry point.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Allocation is allowed at explicit, documented boundaries and must be
//! bounded where possible. See `docs/rust-guidelines.md`.
//!
//! # Status
//!
//! Not implemented yet. Planned for milestone 1; see `docs/spec.md`.
