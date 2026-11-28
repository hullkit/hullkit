//! The plugin's private key-value store: one JSON object in a file the host owns.

use std::path::Path;

use serde_json::{Map, Value};

use crate::wit::config::ConfigError;

/// Largest store, in bytes of JSON.
pub const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// Longest key.
const MAX_KEY_LEN: usize = 128;

fn check_key(key: &str) -> Result<(), ConfigError> {
    let valid = !key.is_empty()
        && key.len() <= MAX_KEY_LEN
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(ConfigError::InvalidKey(key.to_owned()))
    }
}

fn load(file: &Path) -> Result<Map<String, Value>, ConfigError> {
    match std::fs::read(file) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| ConfigError::Storage(e.to_string()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(ConfigError::Storage(e.to_string())),
    }
}

fn save(file: &Path, map: &Map<String, Value>) -> Result<(), ConfigError> {
    let bytes = serde_json::to_vec(map).map_err(|e| ConfigError::Storage(e.to_string()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_CONFIG_BYTES {
        return Err(ConfigError::StoreFull(MAX_CONFIG_BYTES));
    }
    crate::fsutil::write_atomic(file, &bytes).map_err(|e| ConfigError::Storage(e.to_string()))
}

pub(crate) fn get(file: &Path, key: &str) -> Result<Option<String>, ConfigError> {
    check_key(key)?;
    Ok(load(file)?
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned))
}

pub(crate) fn set(file: &Path, key: &str, value: &str) -> Result<(), ConfigError> {
    check_key(key)?;
    let mut map = load(file)?;
    map.insert(key.to_owned(), Value::String(value.to_owned()));
    save(file, &map)
}

pub(crate) fn delete(file: &Path, key: &str) -> Result<(), ConfigError> {
    check_key(key)?;
    let mut map = load(file)?;
    if map.remove(key).is_some() {
        save(file, &map)?;
    }
    Ok(())
}
