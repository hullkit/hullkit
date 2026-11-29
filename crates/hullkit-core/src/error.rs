//! Errors from setting up a host or managing plugins.

use std::path::PathBuf;

/// Why the host could not start, install or remove a plugin.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    /// The configuration or environment is unusable.
    #[error("{0}")]
    Config(String),
    /// A file could not be read or written.
    #[error("{}: {source}", .path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
    /// `registry.json` is corrupt or from an unsupported version.
    #[error("the plugin registry is unreadable: {0}")]
    Registry(String),
    /// The plugin's manifest is missing or invalid.
    #[error(transparent)]
    Manifest(#[from] hullkit_manifest::ManifestError),
    /// The runtime refused or failed the plugin.
    #[error(transparent)]
    Runtime(#[from] hullkit_runtime::RuntimeError),
    /// A command id or alias is already taken.
    #[error("the command `{command}` is already provided by {owner}")]
    CommandTaken {
        /// The command id or alias.
        command: String,
        /// Who provides it: `the CLI` or a plugin's full name.
        owner: String,
    },
    /// A grant names a permission the plugin did not request.
    #[error("cannot grant `{0}`: the plugin does not request it")]
    NotRequested(String),
    /// No plugin of that name is installed.
    #[error("no plugin named `{0}` is installed")]
    NotInstalled(String),
}
