//! Plugin manifest schema.
//!
//! Every Hullkit plugin carries a JSON manifest in a `hullkit:manifest` custom section of its
//! WebAssembly component: its identity, the contract versions it supports, its commands, flags and
//! arguments, the hooks it handles, and the permissions it asks for. Hosts, registries and the
//! `hullkit` developer CLI read it without running any plugin code, and apply the rules in
//! "Plugin package format and manifest" in `docs/spec.md`.
//!
//! - [`from_component`] reads and validates the manifest of a `.wasm` component.
//! - [`parse_json`] reads and validates manifest JSON directly.
//! - [`JSON_SCHEMA`] is the JSON Schema for the manifest's shape, for editors and other tools.
//!   The cross-field rules (unique ids, flags that refer to each other, permission grammar) are
//!   only enforced here.
//!
//! ```
//! let manifest = hullkit_manifest::parse_json(r#"{
//!     "schema": 1,
//!     "name": "deploy",
//!     "publisher": "acme",
//!     "version": "1.0.0",
//!     "description": "Deploy Acme services.",
//!     "api": "^0.1",
//!     "commands": [{ "id": "deploy", "summary": "Deploy the current project" }],
//!     "permissions": [{ "permission": "net:api.acme.dev", "reason": "Calls the Acme deploy API" }]
//! }"#);
//! assert!(manifest.is_ok());
//! ```
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Parsing allocates the manifest's strings and collections. Input is
//! capped at [`MAX_MANIFEST_BYTES`] before any JSON is parsed. See `docs/rust-guidelines.md`.

mod extract;
mod model;
mod validate;

pub use extract::SECTION_NAME;
pub use model::{
    Arg, Command, CommandState, Example, Flag, HookSubscription, Limits, Manifest,
    PermissionRequest, Topic, ValueType,
};
pub use validate::{MAX_REASON_CHARS, MAX_SEGMENT_LEN, SUPPORTED_SCHEMA, Violation};

/// Largest manifest accepted, in bytes. Larger input is refused before it is parsed.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// The JSON Schema (draft 2020-12) describing the manifest's shape, generated from these types.
pub const JSON_SCHEMA: &str = include_str!("../schema/manifest.schema.json");

/// Why a manifest could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    /// The binary is not valid WebAssembly.
    #[error("not valid WebAssembly: {0}")]
    Wasm(#[from] wasmparser::BinaryReaderError),
    /// The binary is a core module, not a component. Preview-1 modules must be wrapped into a component first.
    #[error("the plugin is a core WebAssembly module, not a component; build it as a component")]
    NotAComponent,
    /// The component has no `hullkit:manifest` custom section.
    #[error("the component has no `{SECTION_NAME}` custom section")]
    MissingSection,
    /// The component has more than one `hullkit:manifest` custom section.
    #[error("the component has {count} `{SECTION_NAME}` custom sections; exactly one is allowed")]
    DuplicateSection {
        /// How many sections were found.
        count: usize,
    },
    /// The manifest is larger than [`MAX_MANIFEST_BYTES`].
    #[error("the manifest is {len} bytes; the limit is {max}")]
    TooLarge {
        /// The manifest's size in bytes.
        len: usize,
        /// The limit, [`MAX_MANIFEST_BYTES`].
        max: usize,
    },
    /// The manifest is not valid JSON, has the wrong shape, or has unknown fields.
    #[error("the manifest is not valid: {0}")]
    Json(#[from] serde_json::Error),
    /// The manifest is well formed but breaks one or more rules.
    #[error("the manifest breaks {} rule(s):\n{}", .0.len(), list(.0))]
    Invalid(Vec<Violation>),
}

fn list(violations: &[Violation]) -> String {
    violations
        .iter()
        .map(|v| format!("  - {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Reads and validates the manifest of a plugin component.
///
/// # Errors
///
/// Returns [`ManifestError`] if the binary is not a valid component, does not have exactly one
/// top-level `hullkit:manifest` section, or the manifest in it is too large, malformed or invalid.
pub fn from_component(wasm: &[u8]) -> Result<Manifest, ManifestError> {
    parse_slice(extract::manifest_section(wasm)?)
}

/// Reads and validates manifest JSON.
///
/// # Errors
///
/// Returns [`ManifestError`] if the JSON is larger than [`MAX_MANIFEST_BYTES`], malformed, has
/// unknown fields, or breaks a manifest rule.
pub fn parse_json(json: &str) -> Result<Manifest, ManifestError> {
    parse_slice(json.as_bytes())
}

fn parse_slice(bytes: &[u8]) -> Result<Manifest, ManifestError> {
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(ManifestError::TooLarge {
            len: bytes.len(),
            max: MAX_MANIFEST_BYTES,
        });
    }
    let manifest: Manifest = serde_json::from_slice(bytes)?;
    manifest.validate().map_err(ManifestError::Invalid)?;
    Ok(manifest)
}

impl Manifest {
    /// Checks every manifest rule.
    ///
    /// # Errors
    ///
    /// Returns every [`Violation`], in document order, if any rule is broken.
    pub fn validate(&self) -> Result<(), Vec<Violation>> {
        let violations = validate::validate(self);
        if violations.is_empty() {
            Ok(())
        } else {
            Err(violations)
        }
    }

    /// The plugin's full name, `<publisher>/<name>`.
    #[must_use]
    pub fn full_name(&self) -> String {
        format!("{}/{}", self.publisher, self.name)
    }

    /// Whether a host providing `contract` satisfies the plugin's `api` requirement. Returns
    /// false if `api` does not parse, which validation already reports.
    ///
    /// `api` is advisory: use this for registry filtering and to explain a failed install, never
    /// to refuse one. Whether a plugin can run is decided by type-checking its imports against
    /// the host (`instantiate_pre`).
    #[must_use]
    pub fn supports_contract(&self, contract: &semver::Version) -> bool {
        semver::VersionReq::parse(&self.api).is_ok_and(|requirement| requirement.matches(contract))
    }
}

/// Generates the manifest's JSON Schema from these types, as written to `schema/manifest.schema.json`.
#[cfg(feature = "json-schema")]
#[must_use]
pub fn generate_json_schema() -> String {
    let schema = schemars::schema_for!(Manifest);
    let mut text = serde_json::to_string_pretty(&schema).unwrap_or_default();
    text.push('\n');
    text
}
