//! The SDK, `hullkit build` and a host, end to end: the example plugin is built, packed,
//! installed and run.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use hullkit::{DevError, pack};
use hullkit_core::{CliConfig, Console, Host};
use hullkit_runtime::Services;
use hullkit_runtime::wit::output::Channel;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn example() -> Result<&'static hullkit::Built, String> {
    static BUILT: OnceLock<Result<hullkit::Built, String>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hello");
            hullkit::build(&dir, true).map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Every `hullkit:manifest` section in a binary, at any depth.
fn manifest_count(wasm: &[u8]) -> usize {
    wasmparser::Parser::new(0)
        .parse_all(wasm)
        .filter(|p| matches!(p, Ok(wasmparser::Payload::CustomSection(s)) if s.name() == "hullkit:manifest"))
        .count()
}

#[derive(Clone, Default)]
struct Capture {
    out: Arc<Mutex<Vec<u8>>>,
    env: Vec<(String, String)>,
}

impl Services for Capture {
    fn write(&mut self, _channel: Channel, bytes: &[u8]) {
        if let Ok(mut out) = self.out.lock() {
            out.extend_from_slice(bytes);
        }
    }

    fn env(&self, name: &str) -> Option<String> {
        self.env
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }
}

impl Capture {
    fn take(&self) -> String {
        self.out.lock().map_or_else(
            |_| String::new(),
            |mut b| String::from_utf8_lossy(&std::mem::take(&mut *b)).into_owned(),
        )
    }
}

#[test]
fn build_packs_exactly_one_valid_manifest() -> TestResult {
    let built = example()?;
    let packed = std::fs::read(&built.path)?;
    assert_eq!(manifest_count(&packed), 1);
    assert_eq!(built.manifest.full_name(), "examples/hello");
    assert_eq!(built.manifest.commands.len(), 2);
    assert!(
        built.size < 1024 * 1024,
        "the Rust hello plugin must stay under 1 MB: {}",
        built.size
    );
    let inspection = hullkit::inspect(&packed)?;
    assert!(
        inspection
            .imports
            .iter()
            .any(|i| i.starts_with("hullkit:plugin/output@"))
    );
    // Packing again is a no-op apart from re-encoding.
    let (again, _) = pack(&packed)?;
    assert_eq!(manifest_count(&again), 1);
    Ok(())
}

#[test]
fn pack_refuses_components_without_a_manifest() {
    let empty = wasm_encoder::Component::new().finish();
    assert!(matches!(pack(&empty), Err(DevError::NoManifest)));
    assert!(matches!(pack(b"nope"), Err(DevError::Wasm(_))));
}

#[test]
fn the_example_installs_and_runs_in_a_host() -> TestResult {
    let built = example()?;
    let root = tempfile::tempdir()?;
    let capture = Capture {
        env: ["DATA", "CONFIG", "CACHE"]
            .iter()
            .map(|kind| {
                (
                    format!("ACME_{kind}_DIR"),
                    root.path().join(kind).to_string_lossy().into_owned(),
                )
            })
            .collect(),
        ..Capture::default()
    };
    let services = capture.clone();
    let console = Console {
        services: Arc::new(move || Box::new(services.clone())),
        interactive: false,
        color: false,
        inherit_stdio: false,
    };
    let mut host = Host::with_console(CliConfig::new("acme", "1.0.0"), console)?;
    host.install(&std::fs::read(&built.path)?, Vec::new())?;

    assert_eq!(host.run(&["hello", "Ada", "--loud", "-n", "2"]), 0);
    assert_eq!(capture.take(), "HELLO, ADA!\nHELLO, ADA!\n");
    assert_eq!(host.run(&["hello", "count", "--json"]), 0);
    assert_eq!(capture.take(), "{\"greetings\":2}\n");
    assert_eq!(host.run(&["hello", "-n", "0"]), 2);
    assert_eq!(
        capture.take(),
        "Error: --times must be at least 1\nTry this: Use --times 1 or more.\n"
    );
    assert_eq!(host.run(&["hello", "--help"]), 0);
    let help = capture.take();
    assert!(
        help.contains("$ acme hello [NAME] [FLAGS]") && help.contains("$ acme hello Ada --loud"),
        "{help}"
    );
    Ok(())
}
