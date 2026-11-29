//! Shared test setup: builds the fixture plugin once and provides capturing services.

#![allow(dead_code, reason = "each test file uses a different part")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use hullkit_runtime::wit::output::Channel;
use hullkit_runtime::wit::prompt::PromptError;
use hullkit_runtime::wit::secrets::SecretError;
use hullkit_runtime::wit::types::{Arg, Context, Invocation, Value};
use hullkit_runtime::{Answer, Prompt, SecretOp, Services};

pub type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The fixture plugin, built for wasm32-wasip2 on first use.
pub fn fixture() -> Result<&'static [u8], String> {
    static WASM: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    WASM.get_or_init(build).as_deref().map_err(Clone::clone)
}

fn build() -> Result<Vec<u8>, String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/plugin/Cargo.toml");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures");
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
        .map_err(|e| format!("running cargo: {e}"))?;
    if !status.success() {
        return Err(format!("building the fixture plugin failed: {status}"));
    }
    std::fs::read(target.join("wasm32-wasip2/release/fixture_plugin.wasm"))
        .map_err(|e| e.to_string())
}

/// Services that record output and answer from fixed data.
#[derive(Clone, Default)]
pub struct Fake {
    pub stdout: Arc<Mutex<Vec<u8>>>,
    pub stderr: Arc<Mutex<Vec<u8>>>,
    pub env: HashMap<String, String>,
    pub settings: HashMap<String, String>,
    pub secrets: Arc<Mutex<Option<HashMap<String, String>>>>,
    pub answer: Option<Answer>,
}

impl Fake {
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

    pub fn boxed(&self) -> Box<dyn Services> {
        Box::new(self.clone())
    }
}

impl Services for Fake {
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

    fn cli_value(&self, key: &str) -> Option<String> {
        self.settings.get(key).cloned()
    }

    fn prompt(&mut self, _prompt: Prompt) -> Result<Answer, PromptError> {
        self.answer.clone().ok_or(PromptError::Cancelled)
    }

    fn secret(&mut self, op: SecretOp<'_>) -> Result<Option<String>, SecretError> {
        let mut guard = self.secrets.lock().map_err(|_| SecretError::Unavailable)?;
        let store = guard.as_mut().ok_or(SecretError::Unavailable)?;
        Ok(match op {
            SecretOp::Get(name) => store.get(name).cloned(),
            SecretOp::Set(name, value) => {
                store.insert(name.to_owned(), value.to_owned());
                None
            }
            SecretOp::Delete(name) => {
                store.remove(name);
                None
            }
        })
    }
}

/// An invocation of `command` with raw `argv`, and `name` as a text argument when given.
pub fn invocation(command: &str, argv: &[&str]) -> Invocation {
    Invocation {
        command: command.to_owned(),
        flags: Vec::new(),
        args: argv
            .first()
            .map(|name| Arg {
                name: "name".to_owned(),
                values: vec![Value::Text((*name).to_owned())],
            })
            .into_iter()
            .collect(),
        argv: argv.iter().map(|s| (*s).to_owned()).collect(),
        context: Context {
            cwd: ".".to_owned(),
            interactive: false,
            color: false,
            json: false,
            bin: "acme".to_owned(),
            cli_version: "2.1.0".to_owned(),
            topic_separator: " ".to_owned(),
        },
    }
}

/// A fresh directory for one test, with `work` (the cwd) and `state` (private dirs) inside.
pub struct Dirs {
    pub root: tempfile::TempDir,
}

impl Dirs {
    pub fn new() -> std::io::Result<Self> {
        let root = tempfile::tempdir()?;
        std::fs::create_dir_all(root.path().join("work"))?;
        Ok(Self { root })
    }

    pub fn work(&self) -> PathBuf {
        self.root.path().join("work")
    }

    pub fn state(&self) -> PathBuf {
        self.root.path().join("state")
    }

    pub fn cache(&self) -> PathBuf {
        self.root.path().join("precompiled")
    }
}
