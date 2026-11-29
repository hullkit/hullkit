//! Hullkit developer CLI.
//!
//! Tools for plugin authors:
//!
//! - [`pack`] moves the manifest an SDK embedded in a plugin's core module to the component's
//!   top-level `hullkit:manifest` section, the only place hosts read it, and validates it.
//! - [`build`] compiles a plugin crate for `wasm32-wasip2`, packs it, and runs the host's install
//!   check, so a plugin that would not install fails here instead.
//! - [`inspect`] describes a plugin: its manifest and imports.
//!
//! The `hullkit` binary also has `hullkit run`, which runs a plugin in a development host.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Plugin files are read whole and rewritten once. See
//! `docs/rust-guidelines.md`.

use std::path::{Path, PathBuf};

use hullkit_manifest::{Manifest, SECTION_NAME};
use wasm_encoder::reencode::{
    Error as ReencodeError, Reencode, ReencodeComponent, component_utils, utils,
};

/// Why a developer command failed.
#[derive(Debug, thiserror::Error)]
pub enum DevError {
    /// A file or command could not be read, written or run.
    #[error("{0}")]
    Io(String),
    /// The binary is not a valid component.
    #[error("not a valid WebAssembly component: {0}")]
    Wasm(String),
    /// No manifest was found anywhere in the component.
    #[error("the plugin has no manifest; declare one and call `hullkit_sdk::export_plugin!`")]
    NoManifest,
    /// The component holds different manifests.
    #[error("the plugin holds {0} different manifests; it must hold one")]
    ConflictingManifests(usize),
    /// The manifest is invalid.
    #[error(transparent)]
    Manifest(#[from] hullkit_manifest::ManifestError),
    /// The plugin would not install on a host.
    #[error(transparent)]
    Runtime(#[from] hullkit_runtime::RuntimeError),
    /// `cargo build` failed or produced no plugin.
    #[error("{0}")]
    Build(String),
}

/// Every `hullkit:manifest` custom section, at any depth.
fn manifest_sections(wasm: &[u8]) -> Result<Vec<Vec<u8>>, DevError> {
    let mut found = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(wasm) {
        if let wasmparser::Payload::CustomSection(section) =
            payload.map_err(|e| DevError::Wasm(e.to_string()))?
            && section.name() == SECTION_NAME
        {
            found.push(section.data().to_vec());
        }
    }
    Ok(found)
}

/// Copies a component without any `hullkit:manifest` sections.
struct StripManifests;

impl Reencode for StripManifests {
    type Error = std::convert::Infallible;

    fn parse_custom_section(
        &mut self,
        module: &mut wasm_encoder::Module,
        section: wasmparser::CustomSectionReader<'_>,
    ) -> Result<(), ReencodeError<Self::Error>> {
        if section.name() == SECTION_NAME {
            return Ok(());
        }
        utils::parse_custom_section(self, module, section)
    }
}

impl ReencodeComponent for StripManifests {
    fn parse_component_custom_section(
        &mut self,
        component: &mut wasm_encoder::Component,
        section: wasmparser::CustomSectionReader<'_>,
    ) -> Result<(), ReencodeError<Self::Error>> {
        if section.name() == SECTION_NAME {
            return Ok(());
        }
        component_utils::parse_component_custom_section(self, component, section)
    }
}

/// Moves the plugin's manifest to the component's top level and validates it. Every other copy
/// is removed, so the packed plugin holds exactly one.
///
/// # Errors
///
/// Returns [`DevError`] if the component is invalid, holds no manifest or conflicting ones, or
/// the manifest breaks a rule.
pub fn pack(wasm: &[u8]) -> Result<(Vec<u8>, Manifest), DevError> {
    let mut sections = manifest_sections(wasm)?;
    sections.sort();
    sections.dedup();
    let json = match sections.as_slice() {
        [] => return Err(DevError::NoManifest),
        [one] => one,
        many => return Err(DevError::ConflictingManifests(many.len())),
    };
    let text = std::str::from_utf8(json)
        .map_err(|e| DevError::Wasm(format!("the manifest is not UTF-8: {e}")))?;
    hullkit_manifest::parse_json(text)?;
    let mut component = wasm_encoder::Component::new();
    StripManifests
        .parse_component(&mut component, wasmparser::Parser::new(0), wasm)
        .map_err(|e| DevError::Wasm(e.to_string()))?;
    component.section(&wasm_encoder::CustomSection {
        name: SECTION_NAME.into(),
        data: json.as_slice().into(),
    });
    let packed = component.finish();
    let manifest = hullkit_manifest::from_component(&packed)?;
    Ok((packed, manifest))
}

/// Replaces a plugin's manifest with `json`, removing every existing copy. Useful for tests and
/// benchmarks that need many distinct plugins from one build.
///
/// # Errors
///
/// Returns [`DevError`] if the component is invalid or `json` is not a valid manifest.
pub fn replace_manifest(wasm: &[u8], json: &str) -> Result<Vec<u8>, DevError> {
    hullkit_manifest::parse_json(json)?;
    let mut component = wasm_encoder::Component::new();
    StripManifests
        .parse_component(&mut component, wasmparser::Parser::new(0), wasm)
        .map_err(|e| DevError::Wasm(e.to_string()))?;
    component.section(&wasm_encoder::CustomSection {
        name: SECTION_NAME.into(),
        data: json.as_bytes().into(),
    });
    Ok(component.finish())
}

/// A built plugin.
#[derive(Debug)]
pub struct Built {
    /// The packed plugin file.
    pub path: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// Its size in bytes.
    pub size: usize,
}

/// Builds the plugin crate in `dir` for `wasm32-wasip2`, packs it, checks that it would install
/// on this host, and writes it to `target/hullkit/<publisher>-<name>-<version>.wasm`.
///
/// # Errors
///
/// Returns [`DevError`] if cargo fails, no `cdylib` is produced, or packing or the install
/// check fails.
pub fn build(dir: &Path, release: bool) -> Result<Built, DevError> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = std::process::Command::new(cargo);
    command
        .current_dir(dir)
        .args([
            "build",
            "--target",
            "wasm32-wasip2",
            "--message-format=json-render-diagnostics",
        ])
        .stderr(std::process::Stdio::inherit());
    if release {
        command.arg("--release");
    }
    let output = command
        .output()
        .map_err(|e| DevError::Io(format!("running cargo: {e}")))?;
    if !output.status.success() {
        return Err(DevError::Build(format!(
            "cargo build failed: {}",
            output.status
        )));
    }
    let artifact = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .filter(|message| {
            message["target"]["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "cdylib"))
        })
        .filter_map(|message| {
            message["filenames"]
                .as_array()?
                .iter()
                .filter_map(|f| f.as_str())
                .find(|f| {
                    Path::new(f)
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("wasm"))
                })
                .map(PathBuf::from)
        })
        .next_back()
        .ok_or_else(|| {
            DevError::Build("cargo produced no .wasm; is the crate type `cdylib`?".to_owned())
        })?;
    let wasm = std::fs::read(&artifact)
        .map_err(|e| DevError::Io(format!("{}: {e}", artifact.display())))?;
    let (packed, manifest) = pack(&wasm)?;
    hullkit_runtime::Runtime::new()?.check(&packed)?;
    let out_dir = artifact
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "wasm32-wasip2"))
        .and_then(Path::parent)
        .unwrap_or(dir)
        .join("hullkit");
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| DevError::Io(format!("{}: {e}", out_dir.display())))?;
    let path = out_dir.join(format!(
        "{}-{}-{}.wasm",
        manifest.publisher, manifest.name, manifest.version
    ));
    std::fs::write(&path, &packed).map_err(|e| DevError::Io(format!("{}: {e}", path.display())))?;
    Ok(Built {
        path,
        size: packed.len(),
        manifest,
    })
}

/// A description of a plugin file.
#[derive(Debug)]
pub struct Inspection {
    /// Its manifest.
    pub manifest: Manifest,
    /// The interfaces it imports.
    pub imports: Vec<String>,
    /// Its digest.
    pub digest: String,
}

/// Reads a plugin's manifest and imports without running it.
///
/// # Errors
///
/// Returns [`DevError`] if the file is not a component with a valid manifest.
pub fn inspect(wasm: &[u8]) -> Result<Inspection, DevError> {
    let manifest = hullkit_manifest::from_component(wasm)?;
    let mut imports = Vec::new();
    let mut depth = 0_usize;
    for payload in wasmparser::Parser::new(0).parse_all(wasm) {
        match payload.map_err(|e| DevError::Wasm(e.to_string()))? {
            wasmparser::Payload::ModuleSection { .. }
            | wasmparser::Payload::ComponentSection { .. } => depth += 1,
            wasmparser::Payload::End(_) => depth = depth.saturating_sub(1),
            wasmparser::Payload::ComponentImportSection(reader) if depth == 0 => {
                for import in reader {
                    let import = import.map_err(|e| DevError::Wasm(e.to_string()))?;
                    imports.push(import.name.name.to_owned());
                }
            }
            _ => {}
        }
    }
    Ok(Inspection {
        manifest,
        imports,
        digest: hullkit_runtime::digest(wasm),
    })
}
