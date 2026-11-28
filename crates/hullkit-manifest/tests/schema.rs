//! The committed JSON Schema matches the Rust types.
//!
//! After changing the manifest types, regenerate it with:
//! `HULLKIT_UPDATE_SCHEMA=1 cargo test -p hullkit-manifest --test schema`

use std::path::PathBuf;

#[test]
fn committed_json_schema_matches_the_manifest_types() -> std::io::Result<()> {
    let generated = hullkit_manifest::generate_json_schema();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("schema/manifest.schema.json");
    if std::env::var_os("HULLKIT_UPDATE_SCHEMA").is_some() {
        std::fs::write(&path, &generated)?;
    }
    let committed = std::fs::read_to_string(&path)?;
    assert!(
        committed == generated,
        "schema/manifest.schema.json is out of date; regenerate it with \
         HULLKIT_UPDATE_SCHEMA=1 cargo test -p hullkit-manifest --test schema"
    );
    assert_eq!(hullkit_manifest::JSON_SCHEMA, committed);
    Ok(())
}
