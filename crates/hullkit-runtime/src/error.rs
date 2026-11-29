//! Runtime errors.

use std::path::PathBuf;
use std::time::Duration;

/// Exit code when a plugin hits its time limit.
pub const TIME_LIMIT_EXIT_CODE: u8 = 124;

/// Exit code when a plugin hits its memory limit.
pub const MEMORY_LIMIT_EXIT_CODE: u8 = 125;

/// Exit code when a plugin crashes (traps).
pub const TRAP_EXIT_CODE: u8 = 126;

/// Why the runtime could not install, load or run a plugin.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    /// A file could not be read or written.
    #[error("{action} {}: {source}", .path.display())]
    Io {
        /// What was being done, such as "reading".
        action: &'static str,
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
    /// The engine could not be set up.
    #[error("could not start the WebAssembly engine: {0}")]
    Engine(String),
    /// The binary is not a valid WebAssembly component.
    #[error("the plugin is not a valid WebAssembly component: {0}")]
    Invalid(String),
    /// The plugin imports an interface Hullkit hosts never provide, such as raw sockets.
    #[error("the plugin imports `{0}`, which Hullkit hosts do not provide")]
    ForbiddenImport(String),
    /// The plugin's imports or exports do not match what this host provides.
    #[error("the plugin is not compatible with this host: {0}")]
    Incompatible(String),
    /// The plugin file's digest does not match the recorded one.
    #[error("the plugin file is {actual}, but {expected} was installed; reinstall it")]
    DigestMismatch {
        /// The recorded digest.
        expected: String,
        /// The file's digest.
        actual: String,
    },
    /// The plugin's WASI context could not be built from its grants.
    #[error("could not prepare the plugin's sandbox: {0}")]
    Sandbox(String),
    /// The plugin ran past its time limit.
    #[error("the plugin ran longer than its {} ms time limit", .0.as_millis())]
    TimeLimit(Duration),
    /// The plugin tried to use more memory than its limit.
    #[error("the plugin tried to use more than its {} MiB memory limit", .0 / (1024 * 1024))]
    MemoryLimit(u64),
    /// The plugin trapped, for example by panicking.
    #[error("the plugin crashed: {0}")]
    Trap(String),
}

impl RuntimeError {
    /// The process exit code for this error.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::TimeLimit(_) => TIME_LIMIT_EXIT_CODE,
            Self::MemoryLimit(_) => MEMORY_LIMIT_EXIT_CODE,
            Self::Trap(_) => TRAP_EXIT_CODE,
            _ => 1,
        }
    }

    pub(crate) fn io(
        action: &'static str,
        path: impl Into<PathBuf>,
    ) -> impl FnOnce(std::io::Error) -> Self {
        let path = path.into();
        move |source| Self::Io {
            action,
            path,
            source,
        }
    }
}

/// Formats a wasmtime error with its causes.
pub(crate) fn describe(error: &wasmtime::Error) -> String {
    format!("{error:#}")
}
