//! Where the CLI keeps data, config and cache, following each OS's conventions.

use std::path::{Path, PathBuf};

use crate::CoreError;

/// The CLI's directories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    /// `registry.json`, plugin files and each plugin's private data.
    pub data: PathBuf,
    /// User settings and each plugin's config store.
    pub config: PathBuf,
    /// Precompiled plugins and each plugin's private cache.
    pub cache: PathBuf,
    /// The user's home directory, if known.
    pub home: Option<PathBuf>,
}

impl Dirs {
    /// Resolves the directories for `dirname`. `<PREFIX>_DATA_DIR`, `<PREFIX>_CONFIG_DIR` and
    /// `<PREFIX>_CACHE_DIR` override them; otherwise XDG on Linux and other Unix systems,
    /// `~/Library` on macOS, and `%LOCALAPPDATA%` on Windows.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Config`] if a directory has no override and the home directory (or
    /// `%LOCALAPPDATA%` on Windows) is unknown.
    pub fn resolve(
        dirname: &str,
        prefix: &str,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, CoreError> {
        Self::resolve_for(std::env::consts::OS, dirname, prefix, env)
    }

    pub(crate) fn resolve_for(
        os: &str,
        dirname: &str,
        prefix: &str,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, CoreError> {
        let var = |name: &str| env(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let home = var("HOME").or_else(|| var("USERPROFILE"));
        let missing = || CoreError::Config("cannot find the home directory; set HOME".to_owned());
        let defaults = |kind: Kind| -> Result<PathBuf, CoreError> {
            match os {
                "windows" => {
                    let base = var("LOCALAPPDATA").ok_or_else(|| {
                        CoreError::Config("cannot find %LOCALAPPDATA%".to_owned())
                    })?;
                    Ok(base.join(dirname).join(kind.name()))
                }
                "macos" => {
                    let home = home.clone().ok_or_else(missing)?;
                    Ok(match kind {
                        Kind::Data => home.join("Library/Application Support").join(dirname),
                        Kind::Config => home.join("Library/Preferences").join(dirname),
                        Kind::Cache => home.join("Library/Caches").join(dirname),
                    })
                }
                _ => {
                    let (xdg, fallback) = match kind {
                        Kind::Data => ("XDG_DATA_HOME", ".local/share"),
                        Kind::Config => ("XDG_CONFIG_HOME", ".config"),
                        Kind::Cache => ("XDG_CACHE_HOME", ".cache"),
                    };
                    // XDG requires absolute paths; relative ones are ignored.
                    match var(xdg).filter(|p| p.is_absolute()) {
                        Some(base) => Ok(base.join(dirname)),
                        None => Ok(home
                            .clone()
                            .ok_or_else(missing)?
                            .join(fallback)
                            .join(dirname)),
                    }
                }
            }
        };
        let pick = |kind: Kind| match var(&format!("{prefix}_{}_DIR", kind.name().to_uppercase())) {
            Some(path) => Ok(path),
            None => defaults(kind),
        };
        Ok(Self {
            data: pick(Kind::Data)?,
            config: pick(Kind::Config)?,
            cache: pick(Kind::Cache)?,
            home,
        })
    }

    /// The file listing installed plugins.
    #[must_use]
    pub fn registry(&self) -> PathBuf {
        self.data.join("registry.json")
    }

    /// The directory holding precompiled plugins.
    #[must_use]
    pub fn precompiled(&self) -> PathBuf {
        self.cache.join("precompiled")
    }

    /// The user's settings file, read by plugins with `config:<key>` grants.
    #[must_use]
    pub fn settings(&self) -> PathBuf {
        self.config.join("config.json")
    }

    /// A plugin's private data, cache and config store paths.
    #[must_use]
    pub fn plugin_state(&self, publisher: &str, name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let rel = Path::new(publisher).join(name);
        (
            self.data.join("plugin-data").join(&rel),
            self.cache.join("plugin-cache").join(&rel),
            self.config
                .join("plugins")
                .join(publisher)
                .join(format!("{name}.json")),
        )
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Data,
    Config,
    Cache,
}

impl Kind {
    const fn name(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Config => "config",
            Self::Cache => "cache",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use super::Dirs;

    fn resolve(os: &str, vars: &[(&str, &str)]) -> Option<Dirs> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        Dirs::resolve_for(os, "acme", "ACME", &|name| vars.get(name).cloned()).ok()
    }

    // XDG paths must be absolute, and whether `/tmp/c` is absolute depends on the host's path
    // rules (on Windows it has no drive letter), so this can only be checked on a Unix host.
    #[cfg(unix)]
    #[test]
    fn linux_follows_xdg() {
        let dirs = resolve(
            "linux",
            &[
                ("HOME", "/home/u"),
                ("XDG_CACHE_HOME", "/tmp/c"),
                ("XDG_CONFIG_HOME", "rel"),
            ],
        );
        let dirs = dirs.unwrap_or_else(|| Dirs {
            data: PathBuf::new(),
            config: PathBuf::new(),
            cache: PathBuf::new(),
            home: None,
        });
        assert_eq!(dirs.data, PathBuf::from("/home/u/.local/share/acme"));
        assert_eq!(dirs.config, PathBuf::from("/home/u/.config/acme"));
        assert_eq!(dirs.cache, PathBuf::from("/tmp/c/acme"));
    }

    #[test]
    fn macos_and_windows() {
        let mac = resolve("macos", &[("HOME", "/Users/u")]).map(|d| (d.data, d.config, d.cache));
        assert_eq!(
            mac,
            Some((
                PathBuf::from("/Users/u/Library/Application Support/acme"),
                PathBuf::from("/Users/u/Library/Preferences/acme"),
                PathBuf::from("/Users/u/Library/Caches/acme"),
            ))
        );
        let win =
            resolve("windows", &[("LOCALAPPDATA", "C:/Users/u/AppData/Local")]).map(|d| d.cache);
        assert_eq!(
            win,
            Some(PathBuf::from("C:/Users/u/AppData/Local/acme/cache"))
        );
        assert!(resolve("windows", &[]).is_none());
    }

    #[test]
    fn overrides_win() {
        let dirs = resolve(
            "linux",
            &[
                ("ACME_DATA_DIR", "/d"),
                ("ACME_CONFIG_DIR", "/c"),
                ("ACME_CACHE_DIR", "/k"),
            ],
        );
        assert_eq!(
            dirs.map(|d| (d.data, d.config, d.cache)),
            Some(("/d".into(), "/c".into(), "/k".into()))
        );
        assert!(resolve("linux", &[]).is_none());
    }
}
