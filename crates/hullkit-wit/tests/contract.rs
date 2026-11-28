//! The WIT package parses, matches the constants in the crate, and generates guest bindings.

use std::collections::BTreeSet;
use std::error::Error;
use std::path::PathBuf;

use hullkit_wit::{ALLOWED_WASI_INTERFACES, FILES, PACKAGE_NAME, PACKAGE_VERSION, WORLD};
use wit_bindgen_core::wit_parser::{PackageId, Resolve};
use wit_bindgen_core::{Files, WorldGenerator};

type TestResult = Result<(), Box<dyn Error>>;

fn wit_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("wit")
}

fn resolve() -> Result<(Resolve, PackageId), Box<dyn Error>> {
    let mut resolve = Resolve::default();
    let (package, _sources) = resolve.push_dir(wit_dir())?;
    Ok((resolve, package))
}

#[test]
fn package_declares_the_documented_name_and_version() -> TestResult {
    let (resolve, package) = resolve()?;
    let name = &resolve.packages[package].name;
    assert_eq!(format!("{}:{}", name.namespace, name.name), PACKAGE_NAME);
    assert_eq!(
        name.version.as_ref().map(ToString::to_string).as_deref(),
        Some(PACKAGE_VERSION)
    );
    Ok(())
}

#[test]
fn files_constant_matches_the_wit_directory_exactly() -> TestResult {
    let mut on_disk = BTreeSet::new();
    for entry in std::fs::read_dir(wit_dir())? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let source = std::fs::read_to_string(entry.path())?;
        on_disk.insert((name, source));
    }
    let embedded: BTreeSet<_> = FILES
        .iter()
        .map(|file| (file.name.to_owned(), file.source.to_owned()))
        .collect();
    assert_eq!(embedded, on_disk);
    Ok(())
}

#[test]
fn file_returns_sources_by_name() {
    assert_eq!(
        hullkit_wit::file("types.wit").map(|s| s.contains("interface types")),
        Some(true)
    );
    assert_eq!(hullkit_wit::file("missing.wit"), None);
}

#[test]
fn plugin_world_imports_and_exports_exactly_the_documented_interfaces() -> TestResult {
    let (resolve, package) = resolve()?;
    let world = &resolve.worlds[resolve.select_world(&[package], Some(WORLD))?];
    let qualified = |name: &str| format!("{PACKAGE_NAME}/{name}@{PACKAGE_VERSION}");

    let imports: BTreeSet<String> = world
        .imports
        .keys()
        .map(|key| resolve.name_world_key(key))
        .collect();
    let expected_imports: BTreeSet<String> = [
        "output", "prompt", "log", "config", "secrets", "process", "host", "types",
    ]
    .into_iter()
    .map(qualified)
    .collect();
    assert_eq!(imports, expected_imports);

    let exports: BTreeSet<String> = world
        .exports
        .keys()
        .map(|key| resolve.name_world_key(key))
        .collect();
    let expected_exports: BTreeSet<String> =
        ["commands", "hooks"].into_iter().map(qualified).collect();
    assert_eq!(exports, expected_exports);
    Ok(())
}

#[test]
fn rust_guest_bindings_generate_for_the_plugin_world() -> TestResult {
    let (mut resolve, package) = resolve()?;
    let world = resolve.select_world(&[package], Some(WORLD))?;
    let mut files = Files::default();
    wit_bindgen_rust::Opts::default()
        .build()
        .generate(&mut resolve, world, &mut files)?;

    let (name, contents) = files.iter().next().ok_or("no bindings were generated")?;
    let code = std::str::from_utf8(contents)?;
    assert_eq!(name, "plugin.rs");
    // Spot-check that the exported entry points the SDKs wrap are present.
    assert!(code.contains("fn run("), "missing commands.run");
    assert!(code.contains("fn on_event("), "missing hooks.on-event");
    Ok(())
}

#[test]
fn allowed_wasi_interfaces_are_well_formed_unique_and_exclude_sockets() {
    let mut seen = BTreeSet::new();
    for interface in ALLOWED_WASI_INTERFACES {
        let (package, name) = interface.split_once('/').unwrap_or_default();
        assert!(
            package.starts_with("wasi:") && !name.is_empty() && !name.contains('@'),
            "{interface}"
        );
        assert!(
            !package.starts_with("wasi:sockets"),
            "{interface} must not be allowed"
        );
        assert!(seen.insert(interface), "{interface} listed twice");
    }
}
