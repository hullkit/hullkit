//! The `hullkit:plugin` WIT contract.
//!
//! Every Hullkit plugin is a WebAssembly component that targets the `plugin` world of the WIT
//! package `hullkit:plugin`, and every Hullkit host provides it. The WIT files live in this crate's
//! `wit/` directory and are embedded here as [`FILES`], so hosts, SDKs and tools read one source.
//!
//! | Interface | Direction | Purpose |
//! | --- | --- | --- |
//! | `commands` | plugin exports | `run` one command with parsed flags and arguments |
//! | `hooks` | plugin exports | `on-event` for lifecycle events the plugin subscribed to |
//! | `types` | shared | values, flags, arguments, invocation context, `plugin-error` |
//! | `output` | host provides | styled text, tables, spinners, the `--json` result |
//! | `prompt` | host provides | text, password, confirm and select prompts |
//! | `log` | host provides | leveled logging |
//! | `config` | host provides | a private key-value store; CLI settings with `config:<key>` |
//! | `secrets` | host provides | keychain secrets with `secret:<name>` |
//! | `process` | host provides | running programs with `exec:<program>` |
//! | `host` | host provides | CLI name and version, contract version, platform |
//!
//! Plugins may also import the standard WASI 0.2 interfaces in [`ALLOWED_WASI_INTERFACES`]. Hosts
//! refuse any other import at install, so a plugin's imports are its compatibility check.
//!
//! # Versioning
//!
//! The package is versioned `0.1.0` while it is a draft: under semver, a `0.x` minor release may
//! change existing interfaces. It becomes `1.0.0` when milestone 5 freezes it, after which minor
//! releases only add interfaces and functions (see "Versioning and compatibility" in
//! `docs/spec.md`).
//!
//! # Memory profile
//!
//! **Strict heapless.** This crate is `no_std`, does not link `alloc`, and denies the heap types and
//! macros listed in `clippy.toml`. Everything it exposes is a `&'static str`. See
//! `docs/rust-guidelines.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::disallowed_macros, clippy::disallowed_types)]

/// The WIT package name.
pub const PACKAGE_NAME: &str = "hullkit:plugin";

/// The WIT package version these files declare.
pub const PACKAGE_VERSION: &str = "0.1.0";

/// The world plugins target.
pub const WORLD: &str = "plugin";

/// One WIT source file of the `hullkit:plugin` package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WitFile {
    /// The file name inside the package directory, such as `types.wit`.
    pub name: &'static str,
    /// The file's WIT source.
    pub source: &'static str,
}

/// Every file of the package. Writing them all into one directory reproduces the package for WIT
/// tooling such as `wit-bindgen` and `wasm-tools`.
pub const FILES: &[WitFile] = &[
    WitFile {
        name: "commands.wit",
        source: include_str!("../wit/commands.wit"),
    },
    WitFile {
        name: "hooks.wit",
        source: include_str!("../wit/hooks.wit"),
    },
    WitFile {
        name: "host.wit",
        source: include_str!("../wit/host.wit"),
    },
    WitFile {
        name: "types.wit",
        source: include_str!("../wit/types.wit"),
    },
    WitFile {
        name: "world.wit",
        source: include_str!("../wit/world.wit"),
    },
];

/// Standard WASI 0.2 interfaces a plugin may import, as `namespace:package/interface` without a
/// version; any `0.2.x` version matches. The host applies the plugin's grants to each: only granted
/// environment variables and directories are visible, and HTTP requests are checked against `net:`
/// grants.
///
/// `wasi:sockets` is deliberately absent: plugins get no raw TCP or UDP.
pub const ALLOWED_WASI_INTERFACES: &[&str] = &[
    "wasi:cli/environment",
    "wasi:cli/exit",
    "wasi:cli/stdin",
    "wasi:cli/stdout",
    "wasi:cli/stderr",
    "wasi:cli/terminal-input",
    "wasi:cli/terminal-output",
    "wasi:cli/terminal-stdin",
    "wasi:cli/terminal-stdout",
    "wasi:cli/terminal-stderr",
    "wasi:clocks/monotonic-clock",
    "wasi:clocks/wall-clock",
    "wasi:filesystem/types",
    "wasi:filesystem/preopens",
    "wasi:http/types",
    "wasi:http/outgoing-handler",
    "wasi:io/error",
    "wasi:io/poll",
    "wasi:io/streams",
    "wasi:random/random",
    "wasi:random/insecure",
    "wasi:random/insecure-seed",
];

/// Returns the source of the package file with this name, if there is one.
#[must_use]
pub fn file(name: &str) -> Option<&'static str> {
    FILES
        .iter()
        .find(|file| file.name == name)
        .map(|file| file.source)
}
