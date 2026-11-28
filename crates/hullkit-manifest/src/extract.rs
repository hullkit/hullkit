//! Finding the `hullkit:manifest` custom section in a plugin component.

use wasmparser::{Encoding, Parser, Payload};

use crate::ManifestError;

/// The custom section that holds the manifest JSON.
pub const SECTION_NAME: &str = "hullkit:manifest";

/// Returns the bytes of the component's single top-level `hullkit:manifest` section.
///
/// Only the outer component is searched: a section inside a nested core module or component does
/// not count. No plugin code is executed.
pub(crate) fn manifest_section(wasm: &[u8]) -> Result<&[u8], ManifestError> {
    let mut depth = 0usize;
    let mut found: Option<&[u8]> = None;
    let mut count = 0usize;
    for payload in Parser::new(0).parse_all(wasm) {
        match payload? {
            Payload::Version { encoding, .. } => {
                if depth == 0 && encoding != Encoding::Component {
                    return Err(ManifestError::NotAComponent);
                }
                depth += 1;
            }
            Payload::End(_) => depth = depth.saturating_sub(1),
            Payload::CustomSection(section) if depth == 1 && section.name() == SECTION_NAME => {
                count += 1;
                found = Some(section.data());
            }
            _ => {}
        }
    }
    match (found, count) {
        (Some(data), 1) => Ok(data),
        (None, _) => Err(ManifestError::MissingSection),
        (Some(_), count) => Err(ManifestError::DuplicateSection { count }),
    }
}
