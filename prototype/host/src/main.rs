//! `mycli`: prototype CLI host with permission-gated WASM plugins.

mod manifest;
mod permissions;
mod registry;
mod runtime;

use anyhow::{bail, Context, Result};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use registry::{plugin_dir, Installed, Registry};
use sha2::{Digest, Sha256};
use std::io::{BufRead, IsTerminal, Write};

/// Built-in command names plugins may never claim. Built-ins always win, and
/// two plugins may never provide the same command: collisions fail at install.
const RESERVED: &[&str] = &["plugins", "help"];

#[derive(Parser)]
#[command(name = "mycli", version, about = "Prototype CLI with permission-gated WASM plugins")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Manage plugins
    #[command(subcommand)]
    Plugins(PluginsCmd),
    #[command(external_subcommand)]
    External(Vec<String>),
}

#[derive(Subcommand)]
enum PluginsCmd {
    /// Install a plugin from a .wasm file path or http(s) URL
    Install {
        source: String,
        /// Expected SHA-256 of the .wasm; install aborts on mismatch
        #[arg(long)]
        sha256: Option<String>,
        /// Grant all requested permissions without prompting
        #[arg(long, short)]
        yes: bool,
    },
    /// List installed plugins
    List,
    /// Show a plugin's commands and granted permissions
    Inspect { name: String },
    /// Remove a plugin
    Uninstall { name: String },
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn fetch(source: &str) -> Result<Vec<u8>> {
    if source.starts_with("http://") || source.starts_with("https://") {
        // Following redirects is fine here (e.g. release CDNs): integrity comes
        // from --sha256, and nothing runs before the user approves.
        let resp = ureq::get(source).call().with_context(|| format!("downloading {source}"))?;
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut resp.into_reader(), &mut buf)?;
        Ok(buf)
    } else {
        std::fs::read(source).with_context(|| format!("reading {source}"))
    }
}

fn confirm(question: &str) -> Result<bool> {
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line)? == 0 && !std::io::stdin().is_terminal() {
        return Ok(false); // no input available: never grant by default
    }
    Ok(matches!(line.trim(), "y" | "Y" | "yes"))
}

fn install(source: &str, expected_sha: Option<&str>, yes: bool) -> Result<()> {
    let wasm = fetch(source)?;
    let sha = sha256_hex(&wasm);
    if let Some(want) = expected_sha {
        if !want.eq_ignore_ascii_case(&sha) {
            bail!("SHA-256 mismatch: expected {want}, got {sha}. Not installing.");
        }
    }
    let m = manifest::read(&wasm)?;
    let mut reg = Registry::load()?;

    // Command collisions: built-ins win; two plugins may not share a command.
    for c in &m.commands {
        if RESERVED.contains(&c.id.as_str()) {
            bail!("plugin command '{}' conflicts with a built-in command", c.id);
        }
        if let Some((owner, _)) = reg.find_command(&c.id) {
            if owner != &m.name {
                bail!("plugin command '{}' is already provided by plugin '{owner}'; uninstall it first", c.id);
            }
        }
    }

    let previous = reg.plugins.get(&m.name);
    println!("Plugin {} v{}  ({})", m.name, m.version, if m.description.is_empty() { "no description" } else { &m.description });
    println!("  source: {source}\n  sha256: {sha}");
    if let Some(p) = previous {
        println!("  upgrading from v{}", p.version);
    }
    let perms = m.parsed_permissions();
    let new_perms: Vec<_> = perms
        .iter()
        .filter(|p| previous.map_or(true, |prev| !prev.granted.contains(&p.to_string())))
        .collect();
    if perms.is_empty() {
        println!("  permissions: none (pure computation, stdin/stdout only)");
    } else {
        println!("  requested permissions:");
        for p in &perms {
            let tag = if new_perms.contains(&p) { if previous.is_some() { "NEW " } else { "" } } else { "kept" };
            println!("    {tag:4} {:<24} {}", p.to_string(), p.describe());
        }
    }
    if !new_perms.is_empty() && !yes && !confirm("Grant these permissions and install?")? {
        bail!("installation cancelled; nothing was changed");
    }

    // Validate + compile before touching the registry; the cache is built here, locally.
    let engine = runtime::engine()?;
    let cwasm = runtime::precompile(&engine, &wasm)?;
    let dir = plugin_dir(&m.name);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("plugin.wasm"), &wasm)?;
    std::fs::write(dir.join("plugin.cwasm"), &cwasm)?;
    reg.plugins.insert(
        m.name.clone(),
        Installed {
            version: m.version.clone(),
            description: m.description.clone(),
            sha256: sha,
            source: source.to_string(),
            commands: m.commands.clone(),
            granted: perms.iter().map(|p| p.to_string()).collect(),
        },
    );
    reg.save()?;
    println!("Installed {} v{} ({} commands).", m.name, m.version, m.commands.len());
    Ok(())
}

fn plugins_cmd(cmd: PluginsCmd) -> Result<i32> {
    match cmd {
        PluginsCmd::Install { source, sha256, yes } => install(&source, sha256.as_deref(), yes)?,
        PluginsCmd::List => {
            let reg = Registry::load()?;
            if reg.plugins.is_empty() {
                println!("No plugins installed.");
            }
            for (name, p) in &reg.plugins {
                let ids: Vec<_> = p.commands.iter().map(|c| c.id.as_str()).collect();
                println!("{name} {}  commands: {}", p.version, ids.join(", "));
            }
        }
        PluginsCmd::Inspect { name } => {
            let reg = Registry::load()?;
            let p = reg.plugins.get(&name).with_context(|| format!("plugin '{name}' is not installed"))?;
            println!("{name} v{}\n  {}\n  source: {}\n  sha256: {}\n  commands:", p.version, p.description, p.source, p.sha256);
            for c in &p.commands {
                println!("    {:<12} {}", c.id, c.summary);
            }
            println!("  granted permissions:{}", if p.granted.is_empty() { " none" } else { "" });
            for g in &p.granted {
                println!("    {g}");
            }
        }
        PluginsCmd::Uninstall { name } => {
            let mut reg = Registry::load()?;
            if reg.plugins.remove(&name).is_none() {
                bail!("plugin '{name}' is not installed");
            }
            reg.save()?;
            let _ = std::fs::remove_dir_all(plugin_dir(&name));
            println!("Uninstalled {name}.");
        }
    }
    Ok(0)
}

/// Help lists plugin commands straight from registry.json (no plugin code loaded).
fn plugin_help(reg: &Registry) -> String {
    if reg.plugins.is_empty() {
        return "Plugin commands: none installed (see `mycli plugins install`)".into();
    }
    let mut s = String::from("Plugin commands:\n");
    for (name, p) in &reg.plugins {
        for c in &p.commands {
            s.push_str(&format!("  {:<12} {}  [{name}]\n", c.id, c.summary));
        }
    }
    s
}

fn real_main() -> Result<i32> {
    let reg = Registry::load()?;
    let matches = match Cli::command().after_help(plugin_help(&reg)).try_get_matches() {
        Ok(m) => m,
        Err(e) => {
            // --help / --version / usage errors: print like clap would, keep its exit code.
            e.print()?;
            return Ok(e.exit_code());
        }
    };
    let cli = Cli::from_arg_matches(&matches)?;
    match cli.cmd {
        Cmd::Plugins(p) => plugins_cmd(p),
        Cmd::External(argv) => {
            let (command, args) = argv.split_first().expect("clap gives at least one");
            let Some((name, plugin)) = reg.find_command(command) else {
                bail!("unknown command '{command}'. Run `mycli --help` to see available commands.");
            };
            runtime::run(name, plugin, command, args, &runtime::Limits::from_env())
        }
    }
}

/// Peak resident memory of this process (Linux only), for MYCLI_DEBUG output.
fn peak_rss_kb() -> Option<String> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM"))?;
    Some(line.split_whitespace().nth(1)?.to_string())
}

fn main() {
    let code = match real_main() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e:#}");
            1
        }
    };
    if std::env::var_os("MYCLI_DEBUG").is_some() {
        eprintln!("[mycli debug] peak RSS {} KB", peak_rss_kb().unwrap_or_else(|| "n/a".into()));
    }
    std::process::exit(code);
}
