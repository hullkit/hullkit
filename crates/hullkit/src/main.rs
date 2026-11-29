//! The `hullkit` developer CLI.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use hullkit_core::{CliConfig, Console, CorePlugin, Host, Terminal};
use hullkit_runtime::wit::output::Channel;
use hullkit_runtime::wit::prompt::PromptError;
use hullkit_runtime::{Answer, Prompt, Services};

const USAGE: &str = "\
Hullkit developer CLI

USAGE
  $ hullkit build [--debug] [--path <plugin-crate>]
  $ hullkit inspect <plugin.wasm>
  $ hullkit run <plugin.wasm> [command] [args...]

COMMANDS
  build    Build the plugin crate for wasm32-wasip2, embed its manifest, and check it would install
  inspect  Show a plugin's manifest, imports and digest
  run      Run a plugin in a development host, with every permission it requests
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("Error: {error}");
            ExitCode::from(1)
        }
    }
}

fn run(args: &[String]) -> Result<u8, Box<dyn std::error::Error>> {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("hullkit {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        None | Some("--help" | "-h" | "help") => {
            print!("{USAGE}");
            Ok(0)
        }
        Some("build") => {
            let rest = &args[1..];
            let release = !rest.iter().any(|a| a == "--debug");
            let dir = rest
                .iter()
                .position(|a| a == "--path")
                .and_then(|i| rest.get(i + 1))
                .map_or_else(|| PathBuf::from("."), PathBuf::from);
            let built = hullkit::build(&dir, release)?;
            println!(
                "Built {}/{} {} ({} commands, {} KB): {}",
                built.manifest.publisher,
                built.manifest.name,
                built.manifest.version,
                built.manifest.commands.len(),
                built.size.div_ceil(1024),
                built.path.display()
            );
            Ok(0)
        }
        Some("inspect") => {
            let path = args.get(1).ok_or("usage: hullkit inspect <plugin.wasm>")?;
            let inspection = hullkit::inspect(&read(Path::new(path))?)?;
            println!("{}", serde_json::to_string_pretty(&inspection.manifest)?);
            println!("\nDigest: {}", inspection.digest);
            println!("Imports:");
            for import in &inspection.imports {
                println!("  {import}");
            }
            Ok(0)
        }
        Some("run") => {
            let path = args
                .get(1)
                .ok_or("usage: hullkit run <plugin.wasm> [command] [args...]")?;
            let wasm = read(Path::new(path))?;
            let manifest = hullkit_manifest::from_component(&wasm)?;
            let mut config = CliConfig::new("hullkit run", env!("CARGO_PKG_VERSION"));
            "hullkit-dev".clone_into(&mut config.dirname);
            config.core_plugins.push(CorePlugin {
                grants: manifest
                    .permissions
                    .iter()
                    .map(|p| p.permission.clone())
                    .collect(),
                wasm: wasm.into(),
            });
            // Development state stays out of the user's real CLI directories.
            let state = std::env::temp_dir()
                .join("hullkit-dev")
                .join(format!("{}-{}", manifest.publisher, manifest.name));
            let console = Console {
                services: Arc::new(move || {
                    Box::new(DevTerminal {
                        state: state.clone(),
                    })
                }),
                interactive: Terminal::interactive(),
                color: Terminal::color(),
                inherit_stdio: true,
            };
            let mut host = Host::with_console(config, console)?;
            Ok(host.run(&args[2..]))
        }
        Some(other) => Err(format!("unknown command `{other}`; run `hullkit --help`").into()),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The terminal, with the development host's directories under `state`.
struct DevTerminal {
    state: PathBuf,
}

impl Services for DevTerminal {
    fn write(&mut self, channel: Channel, bytes: &[u8]) {
        Terminal.write(channel, bytes);
    }

    fn env(&self, name: &str) -> Option<String> {
        let dir = match name {
            "HULLKIT_RUN_DATA_DIR" => "data",
            "HULLKIT_RUN_CONFIG_DIR" => "config",
            "HULLKIT_RUN_CACHE_DIR" => "cache",
            _ => return std::env::var(name).ok(),
        };
        std::env::var(name)
            .ok()
            .or_else(|| Some(self.state.join(dir).to_string_lossy().into_owned()))
    }

    fn prompt(&mut self, prompt: Prompt) -> Result<Answer, PromptError> {
        Terminal.prompt(prompt)
    }
}
