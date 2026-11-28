//! The `hullkit:plugin` WIT contract.
//!
//! The WIT contract every Hullkit host provides and every plugin targets.
//!
//! # Memory profile
//!
//! **Strict heapless.** This crate is `no_std`, does not link `alloc`, and denies the heap types and
//! macros listed in `clippy.toml`. See `docs/rust-guidelines.md`.
//!
//! # Status
//!
//! Not implemented yet. Planned for milestone 0; see `docs/spec.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::disallowed_macros, clippy::disallowed_types)]
