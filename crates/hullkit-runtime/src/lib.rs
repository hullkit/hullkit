//! WASM runtime.
//!
//! Embeds wasmtime to install, load and run Hullkit plugins:
//!
//! - [`Runtime::check`] and [`Runtime::install`] decide whether a plugin can run on this host
//!   without running any of its code: every import must be a `hullkit:plugin` interface or one
//!   of the WASI interfaces in [`hullkit_wit::ALLOWED_WASI_INTERFACES`], and must type-check
//!   against this host's versions. `install` also writes the precompiled cache.
//! - [`Runtime::load`] loads from the cache, keyed by the plugin's [`digest`] and the engine's
//!   [`fingerprint`](Runtime::fingerprint), and otherwise re-checks the file's digest before
//!   compiling.
//! - [`Runtime::run_command`] and [`Runtime::run_hook`] call the plugin in a [`Sandbox`] built
//!   from its grants: only granted environment variables and directories are visible, plus its
//!   private directories at [`GUEST_DATA_DIR`] and [`GUEST_CACHE_DIR`]. Every host call is
//!   checked against the grants, and memory and time limits stop the plugin.
//!
//! The embedding CLI supplies the terminal, prompts, settings and keychain through
//! [`Services`].
//!
//! Outgoing HTTP goes through `wasi:http`. Each request is checked against the plugin's `net:`
//! grants, and names that resolve to private, loopback or link-local addresses are refused
//! unless a grant names that exact address.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** wasmtime allocates the plugin's memory, bounded by
//! [`Limits::memory_bytes`]; captured output, process output, JSON results and the config store
//! are each capped (see the `MAX_` constants). See `docs/rust-guidelines.md`.

mod bindings;
mod config_store;
mod engine;
mod error;
mod fsutil;
mod grants;
mod host;
mod http;
mod process;
mod sandbox;
mod services;

pub use config_store::MAX_CONFIG_BYTES;
pub use engine::{
    CommandOutcome, GUEST_CACHE_DIR, GUEST_DATA_DIR, HookCallOutcome, Outcome, Plugin, Runtime,
    Session, digest,
};
pub use error::{MEMORY_LIMIT_EXIT_CODE, RuntimeError, TIME_LIMIT_EXIT_CODE, TRAP_EXIT_CODE};
pub use host::{MAX_JSON_RESULT, Spinner};
pub use process::MAX_PROCESS_OUTPUT;
pub use sandbox::{DEFAULT_HOOK_TIME, DEFAULT_MEMORY_BYTES, DEFAULT_TIME, Limits, Sandbox, Stdio};
pub use services::{Answer, Prompt, SecretOp, Services, StdServices};

/// The `hullkit:plugin` types, generated from the WIT contract.
pub mod wit {
    pub use crate::bindings::exports::hullkit::plugin::hooks;
    pub use crate::bindings::hullkit::plugin::{
        config, host, log, output, process, prompt, secrets, types,
    };
}
