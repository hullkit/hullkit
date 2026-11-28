//! Reading and validating the manifest embedded in a plugin's `mycli:manifest`
//! custom section. Nothing here executes plugin code.

use crate::permissions::Permission;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use wasmparser::{Parser, Payload, TypeRef};

pub const SECTION: &str = "mycli:manifest";
pub const SUPPORTED_API: u32 = 1;
/// Host functions a plugin may import from the `mycli` module.
pub const HOST_FUNCS: &[&str] = &["log", "http_get", "exec", "result_read", "error_read"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandMeta {
    pub id: String,
    pub summary: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub api: u32,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub commands: Vec<CommandMeta>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !s.starts_with('-')
}

impl Manifest {
    /// Parsed permissions. Validated in `read`, so this cannot fail afterwards.
    pub fn parsed_permissions(&self) -> Vec<Permission> {
        self.permissions.iter().map(|p| Permission::parse(p).expect("validated")).collect()
    }
}

/// Extract + validate the manifest, and check the module only imports what the host provides.
pub fn read(wasm: &[u8]) -> Result<Manifest> {
    let mut raw: Option<&[u8]> = None;
    let mut bad_imports = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        match payload.context("not a valid WebAssembly module")? {
            Payload::Version { encoding: wasmparser::Encoding::Component, .. } => {
                bail!("WASM components are not supported by this prototype; build for wasm32-wasip1")
            }
            Payload::CustomSection(r) if r.name() == SECTION => {
                if raw.is_some() {
                    bail!("multiple {SECTION} sections");
                }
                raw = Some(r.data());
            }
            Payload::ImportSection(imports) => {
                for imp in imports.into_imports() {
                    let imp = imp?;
                    let ok = match imp.module {
                        "wasi_snapshot_preview1" => true,
                        "mycli" => matches!(imp.ty, TypeRef::Func(_)) && HOST_FUNCS.contains(&imp.name),
                        _ => false,
                    };
                    if !ok {
                        bad_imports.push(format!("{}::{}", imp.module, imp.name));
                    }
                }
            }
            _ => {}
        }
    }
    if !bad_imports.is_empty() {
        bail!("plugin imports functions this host does not provide: {}", bad_imports.join(", "));
    }
    let raw = raw.with_context(|| format!("no '{SECTION}' custom section; is this a mycli plugin?"))?;
    let m: Manifest = serde_json::from_slice(raw).context("manifest is not valid JSON")?;

    if m.api != SUPPORTED_API {
        bail!("plugin targets host API v{}, this host supports v{SUPPORTED_API}", m.api);
    }
    if !valid_ident(&m.name) {
        bail!("invalid plugin name '{}': use lowercase letters, digits and '-'", m.name);
    }
    if m.commands.is_empty() {
        bail!("plugin declares no commands");
    }
    let mut seen = std::collections::HashSet::new();
    for c in &m.commands {
        if !valid_ident(&c.id) {
            bail!("invalid command id '{}'", c.id);
        }
        if !seen.insert(&c.id) {
            bail!("command '{}' declared twice", c.id);
        }
    }
    for p in &m.permissions {
        Permission::parse(p)?;
    }
    Ok(m)
}
