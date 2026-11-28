//! Everything that shapes one plugin call: grants, directories, limits and the run's context.

use std::path::PathBuf;
use std::time::Duration;

use crate::wit::log::Level;

/// Default memory limit: 256 MiB.
pub const DEFAULT_MEMORY_BYTES: u64 = 256 * 1024 * 1024;

/// Default time limit for a command: 30 seconds.
pub const DEFAULT_TIME: Duration = Duration::from_secs(30);

/// Default time limit for a hook: 5 seconds.
pub const DEFAULT_HOOK_TIME: Duration = Duration::from_secs(5);

/// Memory and time limits, already capped by policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Most linear memory the plugin may use, in bytes.
    pub memory_bytes: u64,
    /// Longest the call may run, including instantiation.
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_bytes: DEFAULT_MEMORY_BYTES,
            time: DEFAULT_TIME,
        }
    }
}

/// Where the plugin's WASI standard streams go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Stdio {
    /// The process's own standard input, output and error.
    #[default]
    Inherit,
    /// Fixed input, and output captured into the outcome up to `limit` bytes per stream.
    Capture {
        /// Bytes the plugin reads from standard input.
        stdin: Vec<u8>,
        /// Most bytes kept per output stream; further writes fail.
        limit: usize,
    },
}

/// One plugin call's sandbox and context.
#[derive(Clone, Debug)]
pub struct Sandbox {
    /// The plugin's full name, `<publisher>/<name>`, used in logs.
    pub plugin: String,
    /// The granted permissions, as written in the consent record.
    pub grants: Vec<String>,
    /// The directory the command runs in; `$CWD` in grants.
    pub cwd: PathBuf,
    /// The user's home directory; `$HOME` in grants. Home grants are skipped without one.
    pub home: Option<PathBuf>,
    /// The plugin's private data directory, created if missing. The plugin sees it at
    /// [`GUEST_DATA_DIR`](crate::GUEST_DATA_DIR).
    pub data_dir: PathBuf,
    /// The plugin's private cache directory, created if missing. The plugin sees it at
    /// [`GUEST_CACHE_DIR`](crate::GUEST_CACHE_DIR).
    pub cache_dir: PathBuf,
    /// The file backing the plugin's `config` store.
    pub config_file: PathBuf,
    /// Memory and time limits.
    pub limits: Limits,
    /// The CLI's name.
    pub cli_name: String,
    /// The CLI's version.
    pub cli_version: String,
    /// Styled output keeps its styles.
    pub color: bool,
    /// A person can answer prompts.
    pub interactive: bool,
    /// The user passed `--json`: plugin text on standard output is dropped.
    pub json: bool,
    /// The least important log level shown.
    pub log_level: Level,
    /// Where the WASI standard streams go.
    pub stdio: Stdio,
}

impl Sandbox {
    /// A sandbox with no grants, default limits, and output captured, for `plugin` running in
    /// `cwd` with private directories under `state_dir`.
    #[must_use]
    pub fn new(
        plugin: impl Into<String>,
        cwd: impl Into<PathBuf>,
        state_dir: impl Into<PathBuf>,
    ) -> Self {
        let state_dir = state_dir.into();
        Self {
            plugin: plugin.into(),
            grants: Vec::new(),
            cwd: cwd.into(),
            home: None,
            data_dir: state_dir.join("data"),
            cache_dir: state_dir.join("cache"),
            config_file: state_dir.join("config.json"),
            limits: Limits::default(),
            cli_name: "hullkit".to_owned(),
            cli_version: "0.0.0".to_owned(),
            color: false,
            interactive: false,
            json: false,
            log_level: Level::Info,
            stdio: Stdio::Capture {
                stdin: Vec::new(),
                limit: 1024 * 1024,
            },
        }
    }
}
