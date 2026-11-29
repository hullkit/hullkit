//! Install checks and the precompile cache.

mod support;

use hullkit_runtime::{Runtime, RuntimeError, digest};
use support::{Dirs, TestResult, fixture};

fn component(wat: &str) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(wat::parse_str(wat)?)
}

#[test]
fn install_checks() -> TestResult {
    let runtime = Runtime::new()?;
    assert!(runtime.check(fixture()?).is_ok());

    assert!(matches!(
        runtime.check(b"not wasm"),
        Err(RuntimeError::Invalid(_))
    ));
    let core_module = component("(module)")?;
    assert!(matches!(
        runtime.check(&core_module),
        Err(RuntimeError::Invalid(_))
    ));

    let sockets = component(r#"(component (import "wasi:sockets/tcp@0.2.0" (instance)))"#)?;
    let error = runtime
        .check(&sockets)
        .err()
        .ok_or("sockets must be refused")?;
    assert_eq!(
        error.to_string(),
        "the plugin imports `wasi:sockets/tcp@0.2.0`, which Hullkit hosts do not provide"
    );

    let unknown_function = component(
        r#"(component (import "hullkit:plugin/host@0.1.0" (instance (export "self-destruct" (func)))))"#,
    )?;
    let error = runtime
        .check(&unknown_function)
        .err()
        .ok_or("unknown functions must be refused")?;
    assert!(
        matches!(&error, RuntimeError::Incompatible(m) if m.contains("self-destruct")),
        "{error}"
    );

    let newer_contract =
        component(r#"(component (import "hullkit:plugin/host@0.2.0" (instance)))"#)?;
    assert!(matches!(
        runtime.check(&newer_contract),
        Err(RuntimeError::Incompatible(_))
    ));

    let no_exports = component("(component)")?;
    let error = runtime
        .check(&no_exports)
        .err()
        .ok_or("plugins must export commands")?;
    assert!(
        matches!(&error, RuntimeError::Incompatible(m) if m.contains("commands")),
        "{error}"
    );
    Ok(())
}

#[test]
fn cache_round_trip_and_recovery() -> TestResult {
    let runtime = Runtime::new()?;
    let dirs = Dirs::new()?;
    let wasm = fixture()?;
    let wasm_path = dirs.root.path().join("plugin.wasm");
    std::fs::write(&wasm_path, wasm)?;

    let installed = runtime.install(wasm, &dirs.cache())?;
    assert_eq!(installed, digest(wasm));
    assert!(installed.starts_with("sha256:") && installed.len() == 71);
    let cache_files: Vec<_> = std::fs::read_dir(dirs.cache())?.collect::<Result<_, _>>()?;
    assert_eq!(cache_files.len(), 1);
    let cache_file = cache_files[0].path();
    let name = cache_file
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    assert_eq!(
        name,
        format!("{}-{}.cwasm", &installed[7..], runtime.fingerprint())
    );

    // A cache hit never reads the plugin file.
    std::fs::remove_file(&wasm_path)?;
    assert_eq!(
        runtime
            .load(&wasm_path, &installed, &dirs.cache())?
            .digest(),
        installed
    );

    // A corrupt cache is rebuilt from the plugin file.
    std::fs::write(&wasm_path, wasm)?;
    std::fs::write(&cache_file, b"garbage")?;
    runtime.load(&wasm_path, &installed, &dirs.cache())?;
    assert_ne!(std::fs::read(&cache_file)?, b"garbage");

    // Without a cache, a changed plugin file is refused.
    std::fs::remove_file(&cache_file)?;
    let mut tampered = wasm.to_vec();
    tampered.extend_from_slice(b"\0");
    std::fs::write(&wasm_path, &tampered)?;
    let error = runtime
        .load(&wasm_path, &installed, &dirs.cache())
        .err()
        .ok_or("tampering must be caught")?;
    assert!(
        matches!(error, RuntimeError::DigestMismatch { .. }),
        "{error}"
    );
    Ok(())
}

#[test]
fn embedded_plugins_use_the_cache() -> TestResult {
    let runtime = Runtime::new()?;
    let dirs = Dirs::new()?;
    let wasm = fixture()?;
    let first = runtime.load_embedded(wasm, &dirs.cache())?;
    assert_eq!(first.digest(), digest(wasm));
    assert_eq!(std::fs::read_dir(dirs.cache())?.count(), 1);
    let second = runtime.load_embedded(wasm, &dirs.cache())?;
    assert_eq!(second.digest(), first.digest());
    Ok(())
}

#[test]
fn dropping_the_runtime_is_immediate() -> TestResult {
    for _ in 0..20 {
        let runtime = Runtime::new()?;
        std::thread::sleep(std::time::Duration::from_millis(3));
        let start = std::time::Instant::now();
        drop(runtime);
        // The epoch thread is woken, not waited out for the rest of its 10 ms tick.
        assert!(
            start.elapsed() < std::time::Duration::from_millis(5),
            "{:?}",
            start.elapsed()
        );
    }
    Ok(())
}
