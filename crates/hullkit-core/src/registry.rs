//! `registry.json`: every installed plugin's manifest, grants and digest, so routing, parsing and
//! help never load plugin code.

use std::path::{Path, PathBuf};

use hullkit_manifest::Manifest;
use serde::{Deserialize, Serialize};

use crate::CoreError;

/// The registry file's format version.
pub const REGISTRY_SCHEMA: u32 = 1;

/// An installed user plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct InstalledPlugin {
    /// The plugin's manifest, as read from its component at install.
    pub manifest: Manifest,
    /// The plugin file's digest, `sha256:<hex>`.
    pub digest: String,
    /// The plugin file, relative to the data directory.
    pub wasm: PathBuf,
    /// The permissions the user granted.
    #[serde(default)]
    pub grants: Vec<String>,
    /// Linked for development.
    #[serde(default)]
    pub linked: bool,
}

/// The installed user plugins.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Registry {
    /// The format version.
    pub schema: u32,
    /// Plugins, sorted by full name.
    pub plugins: Vec<InstalledPlugin>,
}

impl Registry {
    /// Reads the registry, or an empty one if the file does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] or [`CoreError::Registry`] if the file cannot be read or parsed,
    /// or has an unsupported schema.
    pub fn load(path: &Path) -> Result<Self, CoreError> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self {
                    schema: REGISTRY_SCHEMA,
                    plugins: Vec::new(),
                });
            }
            Err(source) => {
                return Err(CoreError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        let registry: Self =
            serde_json::from_slice(&bytes).map_err(|e| CoreError::Registry(e.to_string()))?;
        if registry.schema != REGISTRY_SCHEMA {
            return Err(CoreError::Registry(format!(
                "schema {} is not supported; this CLI reads schema {REGISTRY_SCHEMA}",
                registry.schema
            )));
        }
        Ok(registry)
    }

    /// Writes the registry so readers never see a partial file.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Io`] if the file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), CoreError> {
        let mut bytes =
            serde_json::to_vec_pretty(self).map_err(|e| CoreError::Registry(e.to_string()))?;
        bytes.push(b'\n');
        crate::write_atomic(path, &bytes)
    }

    /// The plugin named `<publisher>/<name>`.
    #[must_use]
    pub fn get(&self, full_name: &str) -> Option<&InstalledPlugin> {
        self.plugins
            .iter()
            .find(|p| p.manifest.full_name() == full_name)
    }

    /// Adds a plugin, replacing an installed one of the same full name.
    pub fn put(&mut self, plugin: InstalledPlugin) {
        let name = plugin.manifest.full_name();
        self.plugins.retain(|p| p.manifest.full_name() != name);
        let at = self
            .plugins
            .partition_point(|p| p.manifest.full_name() < name);
        self.plugins.insert(at, plugin);
    }

    /// Removes a plugin, returning it.
    pub fn remove(&mut self, full_name: &str) -> Option<InstalledPlugin> {
        let index = self
            .plugins
            .iter()
            .position(|p| p.manifest.full_name() == full_name)?;
        Some(self.plugins.remove(index))
    }
}
