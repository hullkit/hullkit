//! Shared setup: the runtime's fixture plugin with manifests attached, and a capturing console.

#![allow(dead_code, reason = "each test file uses a different part")]

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use hullkit_core::{CliConfig, Console, Host};
use hullkit_runtime::Services;
use hullkit_runtime::wit::output::Channel;
use serde_json::{Value, json};

pub type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The runtime's fixture plugin, built once, without a manifest.
fn bare() -> Result<&'static [u8], String> {
    static WASM: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    WASM.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let manifest = dir.join("../hullkit-runtime/tests/fixtures/plugin/Cargo.toml");
        let target = dir.join("../../target/fixtures");
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--quiet",
                "--release",
                "--locked",
                "--target",
                "wasm32-wasip2",
            ])
            .arg("--manifest-path")
            .arg(&manifest)
            .arg("--target-dir")
            .arg(&target)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("building the fixture failed: {status}"));
        }
        std::fs::read(target.join("wasm32-wasip2/release/fixture_plugin.wasm"))
            .map_err(|e| e.to_string())
    })
    .as_deref()
    .map_err(Clone::clone)
}

fn leb128(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let byte = u8::try_from(n & 0x7f).unwrap_or(0);
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// The fixture with `manifest` in a `hullkit:manifest` custom section.
pub fn plugin(manifest: &Value) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut wasm = bare()?.to_vec();
    let name = b"hullkit:manifest";
    let data = manifest.to_string().into_bytes();
    let mut payload = Vec::new();
    leb128(name.len(), &mut payload);
    payload.extend_from_slice(name);
    payload.extend_from_slice(&data);
    wasm.push(0);
    leb128(payload.len(), &mut wasm);
    wasm.extend_from_slice(&payload);
    Ok(wasm)
}

/// A manifest for the fixture with the given name and commands.
pub fn manifest(name: &str, commands: &Value) -> Value {
    json!({
        "schema": 1, "name": name, "publisher": "acme", "version": "1.0.0",
        "description": "Fixture.", "api": "^0.1", "commands": commands
    })
}

/// The main test plugin: its commands map to the fixture's behaviors.
pub fn main_manifest() -> Value {
    let mut m = manifest(
        "fixture",
        &json!([
            { "id": "hello", "summary": "Say hello",
              "args": [{ "name": "name", "type": "string" }],
              "flags": [{ "name": "loud", "char": "l", "type": "boolean", "summary": "Shout" }] },
            { "id": "greet:formal", "summary": "Greet formally" },
            { "id": "fail", "summary": "Fail" },
            { "id": "trap", "summary": "Crash" },
            { "id": "spin", "summary": "Loop forever" },
            { "id": "count", "summary": "Count calls" },
            { "id": "blocked", "summary": "Blocked by a hook" },
            { "id": "json", "summary": "Set a JSON result", "json": true },
            { "id": "config", "summary": "Use the config store" },
            { "id": "old", "summary": "Old", "state": "deprecated", "deprecation-message": "Use `hello` instead." }
        ]),
    );
    m["hooks"] = json!([{ "event": "prerun", "commands": ["count", "blocked"] }]);
    m["permissions"] = json!([{ "permission": "config:region", "reason": "Reads the region" }]);
    m
}

/// Records host and plugin output; answers environment lookups from a map.
#[derive(Clone, Default)]
pub struct Capture {
    pub stdout: Arc<Mutex<Vec<u8>>>,
    pub stderr: Arc<Mutex<Vec<u8>>>,
    pub env: Arc<HashMap<String, String>>,
}

impl Capture {
    pub fn stdout(&self) -> String {
        self.stdout.lock().map_or_else(
            |_| String::new(),
            |b| String::from_utf8_lossy(&b).into_owned(),
        )
    }

    pub fn stderr(&self) -> String {
        self.stderr.lock().map_or_else(
            |_| String::new(),
            |b| String::from_utf8_lossy(&b).into_owned(),
        )
    }

    pub fn clear(&self) {
        if let Ok(mut b) = self.stdout.lock() {
            b.clear();
        }
        if let Ok(mut b) = self.stderr.lock() {
            b.clear();
        }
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

/// A test CLI named `acme` with its directories in a temporary directory.
pub struct Cli {
    pub root: tempfile::TempDir,
    pub capture: Capture,
}

impl Cli {
    pub fn new(extra_env: &[(&str, &str)]) -> std::io::Result<Self> {
        let root = tempfile::tempdir()?;
        let mut env: HashMap<String, String> = HashMap::new();
        for (key, dir) in [
            ("ACME_DATA_DIR", "data"),
            ("ACME_CONFIG_DIR", "config"),
            ("ACME_CACHE_DIR", "cache"),
        ] {
            env.insert(
                key.into(),
                root.path().join(dir).to_string_lossy().into_owned(),
            );
        }
        for (key, value) in extra_env {
            env.insert((*key).into(), (*value).into());
        }
        Ok(Self {
            root,
            capture: Capture {
                env: Arc::new(env),
                ..Capture::default()
            },
        })
    }

    pub fn console(&self) -> Console {
        let capture = self.capture.clone();
        Console {
            services: Arc::new(move || Box::new(capture.clone())),
            interactive: false,
            color: false,
            inherit_stdio: false,
        }
    }

    pub fn host(&self, config: CliConfig) -> Result<Host, hullkit_core::CoreError> {
        Host::with_console(config, self.console())
    }

    /// Runs a command line and returns the exit code, stdout and stderr, clearing them after.
    pub fn run(&self, host: &mut Host, line: &str) -> (u8, String, String) {
        let argv: Vec<&str> = line.split_whitespace().collect();
        let code = host.run(&argv);
        let result = (code, self.capture.stdout(), self.capture.stderr());
        self.capture.clear();
        result
    }
}

pub fn config() -> CliConfig {
    let mut config = CliConfig::new("acme", "2.1.0");
    config.description = Some("The Acme command line.".to_owned());
    config
}
