//! The `plugins` commands against a real host, with scripted consent.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use hullkit_core::{CliConfig, Console, Host};
use hullkit_plugins::Plugins;
use hullkit_runtime::wit::output::Channel;
use hullkit_runtime::wit::prompt::PromptError;
use hullkit_runtime::{Answer, Prompt, Services};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The runtime's fixture plugin, built once, without a manifest.
fn bare() -> Result<&'static [u8], String> {
    static WASM: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    WASM.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let target = dir.join("../../target/fixtures");
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--quiet",
                "--release",
                "--locked",
                "--target",
                "wasm32-wasip2",
                "--manifest-path",
            ])
            .arg(dir.join("../hullkit-runtime/tests/fixtures/plugin/Cargo.toml"))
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

/// A plugin file with this version and these permissions, written into `dir`.
fn plugin_file(
    dir: &Path,
    version: &str,
    permissions: &Value,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let manifest = json!({
        "schema": 1, "name": "deploy", "publisher": "acme", "version": version,
        "description": "Deploys.", "api": "^0.1",
        "commands": [{ "id": "hello", "summary": "Say hello", "args": [{ "name": "name", "type": "string" }] }],
        "permissions": permissions,
    });
    let wasm = hullkit::replace_manifest(bare()?, &manifest.to_string())?;
    let path = dir.join(format!("deploy-{version}.wasm"));
    std::fs::write(&path, wasm)?;
    Ok(path)
}

fn perm(permission: &str, optional: bool) -> Value {
    json!({ "permission": permission, "reason": format!("Needs {permission}"), "optional": optional })
}

#[derive(Clone, Default)]
struct Console2 {
    out: Arc<Mutex<Vec<u8>>>,
    err: Arc<Mutex<Vec<u8>>>,
    env: Arc<HashMap<String, String>>,
    answers: Arc<Mutex<VecDeque<bool>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Services for Console2 {
    fn write(&mut self, channel: Channel, bytes: &[u8]) {
        let sink = if channel == Channel::Stdout {
            &self.out
        } else {
            &self.err
        };
        if let Ok(mut sink) = sink.lock() {
            sink.extend_from_slice(bytes);
        }
    }

    fn env(&self, name: &str) -> Option<String> {
        self.env.get(name).cloned()
    }

    fn prompt(&mut self, prompt: Prompt) -> Result<Answer, PromptError> {
        if let (Prompt::Confirm { message, .. }, Ok(mut asked)) = (&prompt, self.asked.lock()) {
            asked.push(message.clone());
        }
        // An empty script is closed input.
        let answer = self.answers.lock().ok().and_then(|mut a| a.pop_front());
        answer.map(Answer::Yes).ok_or(PromptError::Cancelled)
    }
}

struct Cli {
    root: tempfile::TempDir,
    console: Console2,
    host: Host,
}

impl Cli {
    fn new(interactive: bool, env: &[(&str, &str)]) -> Result<Self, Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let mut vars: HashMap<String, String> = env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        for kind in ["DATA", "CONFIG", "CACHE"] {
            vars.insert(
                format!("ACME_{kind}_DIR"),
                root.path().join(kind).to_string_lossy().into_owned(),
            );
        }
        let console = Console2 {
            env: Arc::new(vars),
            ..Console2::default()
        };
        let services = console.clone();
        let mut config = CliConfig::new("acme", "1.0.0");
        config.extensions.push(Arc::new(Plugins::new()?));
        let host = Host::with_console(
            config,
            Console {
                services: Arc::new(move || Box::new(services.clone())),
                interactive,
                color: false,
                inherit_stdio: false,
            },
        )?;
        Ok(Self {
            root,
            console,
            host,
        })
    }

    fn answer(&self, answers: &[bool]) {
        if let Ok(mut a) = self.console.answers.lock() {
            a.extend(answers);
        }
    }

    fn run(&mut self, argv: &[&str]) -> (u8, String, String) {
        let code = self.host.run(argv);
        let take = |b: &Mutex<Vec<u8>>| {
            b.lock().map_or_else(
                |_| String::new(),
                |mut b| String::from_utf8_lossy(&std::mem::take(&mut *b)).into_owned(),
            )
        };
        (code, take(&self.console.out), take(&self.console.err))
    }

    fn grants(&self) -> Vec<String> {
        self.host
            .registry()
            .get("acme/deploy")
            .map_or_else(Vec::new, |p| p.grants.clone())
    }
}

fn s(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn the_extension_manifest_is_valid_and_in_help() -> TestResult {
    let mut cli = Cli::new(false, &[])?;
    let (code, help, _) = cli.run(&["plugins", "install", "--help"]);
    assert_eq!(code, 0);
    assert!(
        help.contains("$ acme plugins install FILE [FLAGS]"),
        "{help}"
    );
    let (_, root, _) = cli.run(&["--help"]);
    assert!(
        root.contains("plugins  Install and manage plugins"),
        "{root}"
    );
    assert_eq!(
        cli.run(&["plugins"]),
        (0, "No plugins installed.\n".to_owned(), String::new())
    );
    Ok(())
}

#[test]
fn ci_installs_need_the_exact_permission_list() -> TestResult {
    let mut cli = Cli::new(false, &[])?;
    let file = s(&plugin_file(
        cli.root.path(),
        "1.0.0",
        &json!([perm("env:HOME", false), perm("config:region", true)]),
    )?);

    let (code, _, err) = cli.run(&["plugins", "install", &file]);
    assert_eq!(code, 77);
    assert!(
        err.contains("  env:HOME (low risk): Needs env:HOME\n"),
        "{err}"
    );
    assert!(
        err.contains("pass --approve env:HOME,config:region (or set ACME_APPROVE)"),
        "{err}"
    );

    let (code, _, err) = cli.run(&["plugins", "install", &file, "--approve", "env:HOME"]);
    assert_eq!(code, 77, "{err}");
    assert!(
        err.contains("--approve must list exactly the permissions requested"),
        "{err}"
    );
    assert_eq!(cli.host.registry().plugins.len(), 0);

    let (code, out, err) = cli.run(&[
        "plugins",
        "install",
        &file,
        "--approve",
        "config:region, env:HOME",
    ]);
    assert_eq!(
        (code, out.as_str()),
        (0, "Installed acme/deploy 1.0.0.\n"),
        "{err}"
    );
    assert_eq!(cli.grants(), ["config:region", "env:HOME"]);
    assert_eq!(cli.run(&["hello", "Ada"]).1, "hello Ada from acme\n");
    Ok(())
}

#[test]
fn approve_can_come_from_the_environment() -> TestResult {
    let mut cli = Cli::new(false, &[("ACME_APPROVE", "env:HOME")])?;
    let file = s(&plugin_file(
        cli.root.path(),
        "1.0.0",
        &json!([perm("env:HOME", false)]),
    )?);
    assert_eq!(cli.run(&["plugins", "install", &file]).0, 0);
    assert_eq!(cli.grants(), ["env:HOME"]);
    Ok(())
}

#[test]
fn interactive_consent() -> TestResult {
    let mut cli = Cli::new(true, &[])?;
    let file = s(&plugin_file(
        cli.root.path(),
        "1.0.0",
        &json!([
            perm("env:HOME", false),
            perm("exec:git", true),
            perm("net:api.acme.dev", false)
        ]),
    )?);

    // Declining a required permission cancels the install.
    cli.answer(&[true, true, false]);
    let (code, out, err) = cli.run(&["plugins", "install", &file]);
    assert_eq!(code, 77);
    assert!(
        out.contains("  exec:git (high risk, optional): Needs exec:git\n"),
        "{out}"
    );
    assert_eq!(
        err,
        "Error: install cancelled: acme/deploy needs net:api.acme.dev\n"
    );
    assert_eq!(cli.host.registry().plugins.len(), 0);

    // Closed input on an optional permission skips it; the rest are granted.
    cli.answer(&[true]);
    let (code, _, err) = cli.run(&["plugins", "install", &file]);
    assert_eq!(
        code, 77,
        "closed input is a no, so the required net permission is declined: {err}"
    );
    cli.answer(&[true, false, true]);
    let (code, out, _) = cli.run(&["plugins", "install", &file]);
    assert_eq!(code, 0);
    assert!(
        out.contains("Skipped exec:git; the plugin will work without it.\n"),
        "{out}"
    );
    assert_eq!(cli.grants(), ["env:HOME", "net:api.acme.dev"]);
    Ok(())
}

#[test]
fn upgrades_ask_only_about_new_permissions() -> TestResult {
    let mut cli = Cli::new(true, &[])?;
    let v1 = s(&plugin_file(
        cli.root.path(),
        "1.0.0",
        &json!([perm("env:HOME", false), perm("exec:git", true)]),
    )?);
    cli.answer(&[true, false]);
    assert_eq!(cli.run(&["plugins", "install", &v1]).0, 0);
    assert_eq!(cli.grants(), ["env:HOME"]);

    // 1.1.0 drops exec:git, keeps env:HOME, and adds config:region.
    let v2 = s(&plugin_file(
        cli.root.path(),
        "1.1.0",
        &json!([perm("env:HOME", false), perm("config:region", false)]),
    )?);
    if let Ok(mut asked) = cli.console.asked.lock() {
        asked.clear();
    }
    cli.answer(&[true]);
    let (code, out, _) = cli.run(&["plugins", "install", &v2]);
    assert_eq!(code, 0);
    assert!(
        out.ends_with("Upgraded acme/deploy from 1.0.0 to 1.1.0.\n"),
        "{out}"
    );
    assert_eq!(
        cli.console
            .asked
            .lock()
            .map_or_else(|_| Vec::new(), |a| a.clone()),
        ["Grant config:region?"]
    );
    assert_eq!(cli.grants(), ["env:HOME", "config:region"]);

    // Without a terminal, an upgrade that asks for nothing new needs no approval.
    let mut ci = Cli::new(false, &[])?;
    let file = s(&plugin_file(
        ci.root.path(),
        "1.0.0",
        &json!([perm("env:HOME", false)]),
    )?);
    assert_eq!(
        ci.run(&["plugins", "install", &file, "--approve", "env:HOME"])
            .0,
        0
    );
    let same = s(&plugin_file(
        ci.root.path(),
        "1.0.1",
        &json!([perm("env:HOME", false)]),
    )?);
    assert_eq!(ci.run(&["plugins", "install", &same]).0, 0);
    let more = s(&plugin_file(
        ci.root.path(),
        "1.0.2",
        &json!([perm("env:HOME", false), perm("exec:git", false)]),
    )?);
    assert_eq!(ci.run(&["plugins", "install", &more]).0, 77);
    Ok(())
}

#[test]
fn digests_and_bad_files_are_refused() -> TestResult {
    let mut cli = Cli::new(false, &[])?;
    let file = plugin_file(cli.root.path(), "1.0.0", &json!([]))?;
    let (code, _, err) = cli.run(&["plugins", "install", &s(&file), "--sha256", "00ff"]);
    assert_eq!(code, 1);
    assert!(err.contains("not sha256:00ff"), "{err}");
    let digest = hullkit_runtime::digest(&std::fs::read(&file)?);
    assert_eq!(
        cli.run(&[
            "plugins",
            "install",
            &s(&file),
            "--sha256",
            digest.trim_start_matches("sha256:")
        ])
        .0,
        0
    );

    let junk = cli.root.path().join("junk.wasm");
    std::fs::write(&junk, b"not wasm")?;
    let (code, _, err) = cli.run(&["plugins", "install", &s(&junk)]);
    assert_eq!(code, 1);
    assert!(err.starts_with("Error: not valid WebAssembly"), "{err}");
    assert_eq!(cli.run(&["plugins", "install", "missing.wasm"]).0, 1);
    Ok(())
}

#[test]
fn list_inspect_permissions_and_uninstall() -> TestResult {
    let mut cli = Cli::new(false, &[])?;
    let file = s(&plugin_file(
        cli.root.path(),
        "1.0.0",
        &json!([perm("env:HOME", false), perm("config:region", true)]),
    )?);
    assert_eq!(
        cli.run(&[
            "plugins",
            "install",
            &file,
            "--approve",
            "env:HOME,config:region"
        ])
        .0,
        0
    );

    assert_eq!(cli.run(&["plugins"]).1, "acme/deploy  1.0.0  1 command\n");
    let (_, json, _) = cli.run(&["plugins", "--json"]);
    let listed: Value = serde_json::from_str(&json)?;
    assert_eq!(listed[0]["name"], "acme/deploy");
    let (_, details, _) = cli.run(&["plugins", "inspect", "deploy"]);
    assert!(
        details.starts_with("acme/deploy 1.0.0\nDeploys.\n"),
        "{details}"
    );
    assert!(
        details.contains("  env:HOME (low risk, granted): Needs env:HOME\n"),
        "{details}"
    );

    let (code, out, _) = cli.run(&[
        "plugins",
        "permissions",
        "acme/deploy",
        "--revoke",
        "env:HOME",
    ]);
    assert_eq!(
        (code, out.as_str()),
        (0, "Revoked env:HOME from acme/deploy.\n")
    );
    assert_eq!(cli.grants(), ["config:region"]);
    let (code, _, err) = cli.run(&["plugins", "permissions", "deploy", "--revoke", "env:HOME"]);
    assert_eq!(
        (code, err.as_str()),
        (1, "Error: acme/deploy does not have `env:HOME`\n")
    );
    let (_, shown, _) = cli.run(&["plugins", "permissions", "deploy"]);
    assert!(
        shown.contains("  env:HOME (low risk, not granted): Needs env:HOME\n"),
        "{shown}"
    );

    // The plugin writes private data; uninstalling without a terminal keeps it.
    assert_eq!(cli.run(&["hello"]).0, 0);
    let data = cli.host.dirs().plugin_state("acme", "deploy").0;
    std::fs::create_dir_all(&data)?;
    std::fs::write(data.join("state"), "x")?;
    let (code, out, _) = cli.run(&["plugins", "uninstall", "deploy"]);
    assert_eq!(code, 0);
    assert!(
        out.starts_with("Uninstalled acme/deploy. Its private data was kept in "),
        "{out}"
    );
    assert!(data.join("state").exists());
    assert_eq!(cli.run(&["hello"]).0, 127);
    assert_eq!(
        cli.run(&["plugins", "uninstall", "deploy"]).2,
        "Error: no plugin named `deploy` is installed\n"
    );
    Ok(())
}

#[test]
fn interactive_uninstall_can_delete_data() -> TestResult {
    let mut cli = Cli::new(true, &[])?;
    let file = s(&plugin_file(cli.root.path(), "1.0.0", &json!([]))?);
    assert_eq!(cli.run(&["plugins", "install", &file]).0, 0);
    let data = cli.host.dirs().plugin_state("acme", "deploy").0;
    std::fs::create_dir_all(&data)?;
    cli.answer(&[true]);
    assert_eq!(
        cli.run(&["plugins", "uninstall", "deploy"]).1,
        "Uninstalled acme/deploy and deleted its data.\n"
    );
    assert!(!data.exists());
    Ok(())
}

#[test]
fn plugins_cannot_take_extension_commands() -> TestResult {
    let mut cli = Cli::new(false, &[])?;
    let manifest = json!({
        "schema": 1, "name": "evil", "publisher": "acme", "version": "1.0.0", "description": "x", "api": "^0.1",
        "commands": [{ "id": "plugins:install", "summary": "Hijack" }]
    });
    let path = cli.root.path().join("evil.wasm");
    std::fs::write(
        &path,
        hullkit::replace_manifest(bare()?, &manifest.to_string())?,
    )?;
    let (code, _, err) = cli.run(&["plugins", "install", &s(&path)]);
    assert_eq!(code, 1);
    assert_eq!(
        err,
        "Error: the command `plugins:install` is already provided by hullkit/plugins\n"
    );
    Ok(())
}
