//! Reading the manifest from a component's `hullkit:manifest` custom section.
//!
//! The binaries are assembled byte by byte so the tests need no WebAssembly toolchain.

use hullkit_manifest::{ManifestError, SECTION_NAME, from_component};

const COMPONENT_HEADER: &[u8] = b"\0asm\x0d\0\x01\0";
const MODULE_HEADER: &[u8] = b"\0asm\x01\0\0\0";
const CORE_MODULE_SECTION: u8 = 1;
const MANIFEST: &str = include_str!("fixtures/full.json");

fn leb128(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let byte = u8::try_from(value & 0x7f).unwrap_or_default();
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn section(id: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![id];
    leb128(contents.len(), &mut out);
    out.extend_from_slice(contents);
    out
}

fn custom_section(name: &str, data: &[u8]) -> Vec<u8> {
    let mut contents = Vec::new();
    leb128(name.len(), &mut contents);
    contents.extend_from_slice(name.as_bytes());
    contents.extend_from_slice(data);
    section(0, &contents)
}

fn binary(header: &[u8], sections: &[Vec<u8>]) -> Vec<u8> {
    let mut out = header.to_vec();
    for section in sections {
        out.extend_from_slice(section);
    }
    out
}

#[test]
fn reads_the_manifest_from_a_component() -> Result<(), ManifestError> {
    let wasm = binary(
        COMPONENT_HEADER,
        &[custom_section(SECTION_NAME, MANIFEST.as_bytes())],
    );
    let manifest = from_component(&wasm)?;
    assert_eq!(manifest.full_name(), "acme/deploy");
    Ok(())
}

#[test]
fn other_custom_sections_are_ignored() -> Result<(), ManifestError> {
    let wasm = binary(
        COMPONENT_HEADER,
        &[
            custom_section("producers", b"anything"),
            custom_section(SECTION_NAME, MANIFEST.as_bytes()),
        ],
    );
    assert_eq!(from_component(&wasm)?.name, "deploy");
    Ok(())
}

#[test]
fn a_core_module_is_refused() {
    let wasm = binary(
        MODULE_HEADER,
        &[custom_section(SECTION_NAME, MANIFEST.as_bytes())],
    );
    assert!(matches!(
        from_component(&wasm),
        Err(ManifestError::NotAComponent)
    ));
}

#[test]
fn a_component_without_the_section_is_refused() {
    let wasm = binary(COMPONENT_HEADER, &[]);
    assert!(matches!(
        from_component(&wasm),
        Err(ManifestError::MissingSection)
    ));
}

#[test]
fn a_section_inside_a_nested_module_does_not_count() {
    let nested = binary(
        MODULE_HEADER,
        &[custom_section(SECTION_NAME, MANIFEST.as_bytes())],
    );
    let wasm = binary(COMPONENT_HEADER, &[section(CORE_MODULE_SECTION, &nested)]);
    assert!(matches!(
        from_component(&wasm),
        Err(ManifestError::MissingSection)
    ));
}

#[test]
fn two_manifest_sections_are_refused() {
    let wasm = binary(
        COMPONENT_HEADER,
        &[
            custom_section(SECTION_NAME, MANIFEST.as_bytes()),
            custom_section(SECTION_NAME, MANIFEST.as_bytes()),
        ],
    );
    assert!(matches!(
        from_component(&wasm),
        Err(ManifestError::DuplicateSection { count: 2 })
    ));
}

#[test]
fn garbage_is_refused_as_invalid_webassembly() {
    assert!(matches!(
        from_component(b"not wasm at all"),
        Err(ManifestError::Wasm(_))
    ));
}

#[test]
fn an_invalid_manifest_in_a_valid_component_reports_its_violations() {
    let wasm = binary(
        COMPONENT_HEADER,
        &[custom_section(SECTION_NAME, br#"{"schema": 1}"#)],
    );
    assert!(matches!(from_component(&wasm), Err(ManifestError::Json(_))));
}
