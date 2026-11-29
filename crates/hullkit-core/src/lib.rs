//! Host core.
//!
//! The library CLI authors build a Hullkit host with. A [`Host`] holds the CLI author's
//! [`CliConfig`], the core plugins embedded in the binary, and the user plugins recorded in
//! `registry.json`, and [`Host::run`] runs one command line:
//!
//! 1. `--version`, `--help` and the built-in `help` command are answered from manifests alone.
//! 2. `init` hooks run, then the command is found by its id or an alias, with topics joined by
//!    the CLI's separator. A topic shows its help; nothing at all runs `command-not-found` hooks
//!    and then suggests the closest command (exit code 127).
//! 3. Flags and arguments are parsed against the manifest; usage errors exit with code 2 before
//!    any plugin loads.
//! 4. `prerun` hooks run (an aborting failure exits with code 1), then the command, then
//!    `postrun` (on success) and `finally` hooks. Each plugin gets one instance for the run,
//!    shared by its hooks and its command.
//!
//! Precedence is the built-in commands, then native [`Extension`]s, then core plugins in
//! configuration order, then user plugins by name; [`Host::install`] refuses a plugin whose command ids or aliases are taken.
//! Hooks run in the same order. `<PREFIX>_DEBUG` prints how long each phase took.
//!
//! ```no_run
//! use hullkit_core::{CliConfig, Host};
//!
//! let config = CliConfig::new("acme", "2.1.0");
//! let code = match Host::new(config) {
//!     Ok(mut host) => host.run(&std::env::args().skip(1).collect::<Vec<_>>()),
//!     Err(error) => {
//!         eprintln!("Error: {error}");
//!         1
//!     }
//! };
//! std::process::exit(i32::from(code));
//! ```
//!
//! # Memory profile
//!
//! **Allocation-conscious.** A run allocates the command table, parsed values and help text;
//! plugin memory is bounded by the runtime's limits. See `docs/rust-guidelines.md`.

mod config;
mod dirs;
mod error;
mod extension;
mod host;
mod registry;
mod routing;
mod terminal;

use std::io::Write as _;
use std::path::Path;

pub use config::{CliConfig, CorePlugin, LimitPolicy, TopicSeparator};
pub use dirs::Dirs;
pub use error::CoreError;
pub use extension::{Extension, ExtensionContext};
pub use host::{
    BUILT_IN_COMMANDS, Console, Host, NOT_FOUND_EXIT_CODE, PERMISSION_EXIT_CODE, ServicesFactory,
};
pub use registry::{InstalledPlugin, REGISTRY_SCHEMA, Registry};
pub use terminal::Terminal;

/// Writes a file through a temporary file in the same directory, so readers never see it
/// partly written.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let io = |source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    };
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(io)?;
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let temp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(io)
}
