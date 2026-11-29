//! Conformance suite.
//!
//! Host conformance: the fixture plugin in `fixtures/plugin`, written with the Rust SDK, calls
//! every function of the `hullkit:plugin` contract, and each [`Case`] runs one command line
//! through a host and compares the exit code, standard output and standard error with what the
//! contract requires. The same fixture `.wasm` runs on every platform: CI builds it once and
//! passes it to each platform's job through `HULLKIT_CONFORMANCE_FIXTURE`.
//!
//! Run it with `cargo run -p hullkit-conformance [-- <fixture.wasm>]`, or through
//! `cargo test -p hullkit-conformance`.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Test tooling: captures output in memory. See
//! `docs/rust-guidelines.md`.

mod cases;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hullkit_core::{CliConfig, Console, Host};
use hullkit_runtime::Services;
use hullkit_runtime::wit::output::Channel;

pub use cases::{CASES, Case};

/// The fixture plugin: the file named by `HULLKIT_CONFORMANCE_FIXTURE`, or a fresh build of
/// `fixtures/plugin` with `hullkit build`.
///
/// # Errors
///
/// Returns why the fixture could not be read or built.
pub fn fixture() -> Result<Vec<u8>, String> {
    if let Some(path) = std::env::var_os("HULLKIT_CONFORMANCE_FIXTURE") {
        return std::fs::read(&path).map_err(|e| format!("{}: {e}", PathBuf::from(path).display()));
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/plugin");
    let built = hullkit::build(&dir, true).map_err(|e| e.to_string())?;
    std::fs::read(&built.path).map_err(|e| e.to_string())
}

/// One case's outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    /// The exit code.
    pub code: u8,
    /// Standard output.
    pub stdout: String,
    /// Standard error.
    pub stderr: String,
}

/// A failed case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The case's name.
    pub case: &'static str,
    /// What the contract requires.
    pub expected: Observed,
    /// What the host did.
    pub actual: Observed,
}

#[derive(Clone, Default)]
struct Capture {
    stdout: Arc<Mutex<Vec<u8>>>,
    stderr: Arc<Mutex<Vec<u8>>>,
    env: Arc<HashMap<String, String>>,
}

impl Capture {
    fn take(&self) -> (String, String) {
        let take = |buf: &Mutex<Vec<u8>>| {
            buf.lock().map_or_else(
                |_| String::new(),
                |mut b| String::from_utf8_lossy(&std::mem::take(&mut *b)).into_owned(),
            )
        };
        (take(&self.stdout), take(&self.stderr))
    }
}

impl Services for Capture {
    fn write(&mut self, channel: Channel, bytes: &[u8]) {
        let sink = match channel {
            Channel::Stdout => &self.stdout,
            Channel::Stderr => &self.stderr,
        };
        if let Ok(mut sink) = sink.lock() {
            sink.extend_from_slice(bytes);
        }
    }

    fn env(&self, name: &str) -> Option<String> {
        self.env.get(name).cloned()
    }
}

/// The CLI the suite runs: `conformance` version `1.0.0`, space-separated topics, no
/// terminal. Cases run in a temporary working directory holding `conformance-input.txt`.
pub const CLI_NAME: &str = "conformance";

/// The CLI version the suite configures.
pub const CLI_VERSION: &str = "1.0.0";

/// Fills in host-specific values in expected output.
fn expand(text: &str) -> String {
    text.replace("{os}", std::env::consts::OS)
        .replace("{arch}", std::env::consts::ARCH)
        .replace("{contract}", hullkit_wit::PACKAGE_VERSION)
}

/// Runs every case against a `hullkit-core` host with the fixture installed and every
/// permission it requests granted.
///
/// # Errors
///
/// Returns a message if the host cannot be set up or the fixture cannot be installed. Case
/// failures are returned in the `Ok` value.
pub fn run(fixture: &[u8]) -> Result<Vec<Failure>, String> {
    run_cases(fixture, CASES).map(|results| {
        results
            .into_iter()
            .filter(|(case, actual)| expected(case) != *actual)
            .map(|(case, actual)| Failure {
                case: case.name,
                expected: expected(case),
                actual,
            })
            .collect()
    })
}

fn expected(case: &Case) -> Observed {
    Observed {
        code: case.code,
        stdout: expand(case.stdout),
        stderr: expand(case.stderr),
    }
}

/// Runs `cases` and returns what the host did for each. Changes the process's working
/// directory while the cases run, so run it on one thread at a time.
///
/// # Errors
///
/// As [`run`].
pub fn run_cases<'c>(
    fixture: &[u8],
    cases: &'c [Case],
) -> Result<Vec<(&'c Case, Observed)>, String> {
    let root = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut env: HashMap<String, String> = HashMap::new();
    for kind in ["DATA", "CONFIG", "CACHE"] {
        env.insert(
            format!("CONFORMANCE_{kind}_DIR"),
            root.path()
                .join(kind.to_lowercase())
                .to_string_lossy()
                .into_owned(),
        );
    }
    env.insert("CONFORMANCE_GRANTED".into(), "granted-value".into());
    env.insert("CONFORMANCE_UNGRANTED".into(), "hidden-value".into());
    env.insert("CONFORMANCE_FALLBACK".into(), "from-env".into());
    let capture = Capture {
        env: Arc::new(env),
        ..Capture::default()
    };
    let services = capture.clone();
    let console = Console {
        services: Arc::new(move || Box::new(services.clone())),
        interactive: false,
        color: false,
        inherit_stdio: false,
    };
    let mut host = Host::with_console(CliConfig::new(CLI_NAME, CLI_VERSION), console)
        .map_err(|e| e.to_string())?;
    let manifest = hullkit_manifest_grants(fixture)?;
    host.install(fixture, manifest).map_err(|e| e.to_string())?;
    let settings = host.dirs().settings();
    if let Some(parent) = settings.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(
        &settings,
        r#"{"region":"eu-west","secret-setting":"hidden"}"#,
    )
    .map_err(|e| e.to_string())?;

    // Commands run in a fresh working directory: the fixture reads a file there through its
    // `fs:read:$CWD` grant, and checks that it cannot write one.
    let work = root.path().join("work");
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    std::fs::write(work.join("conformance-input.txt"), "input file\n")
        .map_err(|e| e.to_string())?;
    let previous = std::env::current_dir().map_err(|e| e.to_string())?;
    std::env::set_current_dir(&work).map_err(|e| e.to_string())?;

    let mut results = Vec::with_capacity(cases.len());
    for case in cases {
        let code = host.run(case.argv);
        let (stdout, stderr) = capture.take();
        results.push((
            case,
            Observed {
                code,
                stdout,
                stderr,
            },
        ));
    }
    std::env::set_current_dir(previous).map_err(|e| e.to_string())?;
    Ok(results)
}

/// Every permission the fixture requests.
fn hullkit_manifest_grants(fixture: &[u8]) -> Result<Vec<String>, String> {
    let inspection = hullkit::inspect(fixture).map_err(|e| e.to_string())?;
    Ok(inspection
        .manifest
        .permissions
        .into_iter()
        .map(|p| p.permission)
        .collect())
}
