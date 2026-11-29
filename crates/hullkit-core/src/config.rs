//! The CLI author's configuration.

use std::borrow::Cow;
use std::sync::Arc;

use crate::Extension;

/// How topics are joined when typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TopicSeparator {
    /// `acme deploy status`.
    #[default]
    Space,
    /// `acme deploy:status`.
    Colon,
}

impl TopicSeparator {
    /// The separator as typed.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Space => " ",
            Self::Colon => ":",
        }
    }
}

/// A plugin embedded in the CLI's binary.
#[derive(Clone, Debug)]
pub struct CorePlugin {
    /// The plugin component, with its manifest.
    pub wasm: Cow<'static, [u8]>,
    /// The permissions the CLI author grants it. Core plugins are trusted: users are not asked.
    pub grants: Vec<String>,
}

/// Memory and time limits: defaults, and the maximums a manifest or override may raise them to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitPolicy {
    /// Memory for a plugin that requests none, in MiB.
    pub default_memory_mb: u32,
    /// Most memory any plugin may get, in MiB.
    pub max_memory_mb: u32,
    /// Time for a command whose plugin requests none, in milliseconds.
    pub default_time_ms: u32,
    /// Most time any command may get, in milliseconds.
    pub max_time_ms: u32,
    /// Time for each hook call, in milliseconds.
    pub hook_time_ms: u32,
}

impl Default for LimitPolicy {
    fn default() -> Self {
        Self {
            default_memory_mb: 256,
            max_memory_mb: 1024,
            default_time_ms: 30_000,
            max_time_ms: 600_000,
            hook_time_ms: 5_000,
        }
    }
}

/// What the CLI author configures, the content of `hullkit.toml`.
#[derive(Clone, Debug)]
pub struct CliConfig {
    /// The command users type, such as `acme`.
    pub bin: String,
    /// The directory name for data, config and cache. Defaults to `bin`.
    pub dirname: String,
    /// The CLI's version.
    pub version: String,
    /// One or two sentences for root help.
    pub description: Option<String>,
    /// How topics are joined.
    pub topic_separator: TopicSeparator,
    /// Native extensions, such as `hullkit-plugins`. Their commands come before every plugin's.
    pub extensions: Vec<Arc<dyn Extension>>,
    /// Plugins embedded in the binary, in hook order.
    pub core_plugins: Vec<CorePlugin>,
    /// Memory and time limits.
    pub limits: LimitPolicy,
}

impl CliConfig {
    /// A configuration with no core plugins and default limits.
    #[must_use]
    pub fn new(bin: impl Into<String>, version: impl Into<String>) -> Self {
        let bin = bin.into();
        Self {
            dirname: bin.clone(),
            bin,
            version: version.into(),
            description: None,
            topic_separator: TopicSeparator::Space,
            extensions: Vec::new(),
            core_plugins: Vec::new(),
            limits: LimitPolicy::default(),
        }
    }

    /// The prefix of the CLI's environment variables: `bin` in upper case with `-` as `_`, such
    /// as `ACME` for `ACME_DATA_DIR`.
    #[must_use]
    pub fn env_prefix(&self) -> String {
        self.bin
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect()
    }
}
