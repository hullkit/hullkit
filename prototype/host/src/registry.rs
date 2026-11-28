//! On-disk plugin registry.
//!
//! ```text
//! $MYCLI_DATA_DIR (default ~/.local/share/mycli)
//! ├── registry.json            name -> {version, sha256, source, commands, granted}
//! └── plugins/<name>/
//!     ├── plugin.wasm          the artifact as downloaded (hash recorded in registry)
//!     └── plugin.cwasm         machine code precompiled locally at install; never downloaded
//! ```
//!
//! Help and command routing read only `registry.json`; no plugin code is loaded for them.

use crate::manifest::CommandMeta;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installed {
    pub version: String,
    pub description: String,
    pub sha256: String,
    pub source: String,
    pub commands: Vec<CommandMeta>,
    /// Permissions the user approved. Only these are enforced at runtime.
    pub granted: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Registry {
    pub plugins: BTreeMap<String, Installed>,
}

pub fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("MYCLI_DATA_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/mycli")
}

pub fn plugin_dir(name: &str) -> PathBuf {
    data_dir().join("plugins").join(name)
}

impl Registry {
    fn path() -> PathBuf {
        data_dir().join("registry.json")
    }

    pub fn load() -> Result<Self> {
        match std::fs::read(Self::path()) {
            Ok(b) => serde_json::from_slice(&b).context("corrupt registry.json"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Atomic write: temp file + rename, so a crash never leaves a half-written registry.
    pub fn save(&self) -> Result<()> {
        std::fs::create_dir_all(data_dir())?;
        let tmp = Self::path().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, Self::path())?;
        Ok(())
    }

    /// Which plugin provides `command`?
    pub fn find_command(&self, command: &str) -> Option<(&String, &Installed)> {
        self.plugins.iter().find(|(_, p)| p.commands.iter().any(|c| c.id == command))
    }
}
