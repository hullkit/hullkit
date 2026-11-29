//! The `plugins` commands, as a host extension.
//!
//! Add [`Plugins`] to a CLI's extensions to give users:
//!
//! | Command | Does |
//! | --- | --- |
//! | `plugins` | Lists installed plugins (`--json` for tooling) |
//! | `plugins install <file>` | Installs or upgrades a plugin from a `.wasm` file, after consent |
//! | `plugins inspect <name>` | Shows a plugin's details, commands and permissions |
//! | `plugins permissions <name>` | Shows what a plugin requests and was granted; `--revoke` removes grants |
//! | `plugins uninstall <name>` | Removes a plugin; asks before deleting its private data |
//!
//! **Consent** follows `docs/spec.md`. Interactively, each permission is shown with its risk
//! and the plugin's reason, and the user approves or declines it; declining a required
//! permission cancels the install, declining an optional one skips it, and closed input counts
//! as "no". Without a terminal, `--approve <permission>,…` or `<PREFIX>_APPROVE` must list
//! exactly the permissions requested, or the install fails with exit code 77 and prints them, so
//! an upgrade that asks for more breaks the pipeline instead of being granted silently. On
//! upgrade, only newly requested permissions are asked about, and permissions the new version
//! no longer requests are dropped.
//!
//! Plugins are installed from files in this release; registries, URLs and OCI references come
//! with `hullkit-registry-client`.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Plugin files are read whole, up to [`MAX_PLUGIN_BYTES`]. See
//! `docs/rust-guidelines.md`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use hullkit_core::{Extension, ExtensionContext, Host, InstalledPlugin, PERMISSION_EXIT_CODE};
use hullkit_manifest::{Manifest, PermissionRequest};
use hullkit_parser::{Parsed, Value};
use hullkit_permissions::{Permission, Risk};
use hullkit_runtime::{Answer, Prompt};

/// Largest plugin file accepted, in bytes.
pub const MAX_PLUGIN_BYTES: u64 = 50 * 1024 * 1024;

const MANIFEST: &str = r#"{
    "schema": 1, "publisher": "hullkit", "name": "plugins", "version": "0.1.0",
    "description": "Manage plugins.", "api": "^0.1",
    "topics": [{ "name": "plugins", "description": "Install and manage plugins" }],
    "commands": [
        { "id": "plugins", "summary": "List installed plugins", "json": true },
        { "id": "plugins:install", "summary": "Install or upgrade a plugin from a file",
          "description": "Reads the plugin's manifest, asks you to approve the permissions it requests, checks that it is compatible, and installs it. No plugin code runs. Without a terminal, pass --approve with exactly the permissions it requests.",
          "examples": [
            { "command": "{bin} {command} ./deploy.wasm" },
            { "command": "{bin} {command} ./deploy.wasm --approve net:api.acme.dev,env:ACME_TOKEN", "description": "Approve permissions in CI" }
          ],
          "args": [{ "name": "file", "type": "path", "summary": "The plugin's .wasm file", "required": true }],
          "flags": [
            { "name": "approve", "type": "string", "summary": "Comma-separated permissions to grant; must match the request exactly" },
            { "name": "sha256", "type": "string", "summary": "Refuse the file unless its SHA-256 digest is this hex value" }
          ] },
        { "id": "plugins:uninstall", "summary": "Remove a plugin",
          "args": [{ "name": "name", "type": "string", "summary": "The plugin, as publisher/name or name", "required": true }],
          "flags": [{ "name": "keep-data", "type": "boolean", "summary": "Keep the plugin's private data without asking" }] },
        { "id": "plugins:inspect", "summary": "Show a plugin's details", "json": true,
          "args": [{ "name": "name", "type": "string", "summary": "The plugin, as publisher/name or name", "required": true }] },
        { "id": "plugins:permissions", "summary": "Show or revoke a plugin's permissions",
          "args": [{ "name": "name", "type": "string", "summary": "The plugin, as publisher/name or name", "required": true }],
          "flags": [{ "name": "revoke", "type": "string", "summary": "A granted permission to remove", "multiple": true }] }
    ]
}"#;

/// The `plugins` extension.
#[derive(Debug)]
pub struct Plugins {
    manifest: Manifest,
}

impl Plugins {
    /// The extension.
    ///
    /// # Errors
    ///
    /// Never in practice: the built-in manifest is checked by this crate's tests.
    pub fn new() -> Result<Self, hullkit_manifest::ManifestError> {
        Ok(Self {
            manifest: hullkit_manifest::parse_json(MANIFEST)?,
        })
    }
}

impl Extension for Plugins {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn run(&self, context: &mut ExtensionContext<'_>, command: &str, parsed: &Parsed) -> u8 {
        let result = match command {
            "plugins" => {
                list(context, parsed.json);
                Ok(())
            }
            "plugins:install" => install(context, parsed),
            "plugins:uninstall" => uninstall(context, parsed),
            "plugins:inspect" => inspect(context, parsed),
            "plugins:permissions" => permissions(context, parsed),
            other => Err(Failure::new(format!("unknown command {other}"))),
        };
        match result {
            Ok(()) => 0,
            Err(failure) => {
                context.eprint(&format!("Error: {}\n", failure.message));
                failure.code
            }
        }
    }
}

/// A failed command: what to print, and the exit code.
struct Failure {
    message: String,
    code: u8,
}

impl Failure {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: 1,
        }
    }

    fn permission(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            code: PERMISSION_EXIT_CODE,
        }
    }
}

impl From<hullkit_core::CoreError> for Failure {
    fn from(error: hullkit_core::CoreError) -> Self {
        Self::new(error.to_string())
    }
}

fn text<'p>(parsed: &'p Parsed, name: &str) -> Option<&'p str> {
    parsed
        .flag(name)
        .map(|f| f.values.as_slice())
        .or_else(|| parsed.arg(name).map(|a| a.values.as_slice()))
        .and_then(|values| match values.first() {
            Some(Value::Text(text)) => Some(text.as_str()),
            _ => None,
        })
}

fn texts<'p>(parsed: &'p Parsed, name: &str) -> Vec<&'p str> {
    parsed.flag(name).map_or_else(Vec::new, |f| {
        f.values
            .iter()
            .filter_map(|v| match v {
                Value::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    })
}

fn flag(parsed: &Parsed, name: &str) -> bool {
    parsed
        .flag(name)
        .is_some_and(|f| f.values.first() == Some(&Value::Boolean(true)))
}

/// Finds an installed plugin by full name or, when unambiguous, by its name alone.
fn find<'h>(host: &'h Host, name: &str) -> Result<&'h InstalledPlugin, Failure> {
    let plugins = &host.registry().plugins;
    if let Some(plugin) = plugins.iter().find(|p| p.manifest.full_name() == name) {
        return Ok(plugin);
    }
    let matches: Vec<&InstalledPlugin> =
        plugins.iter().filter(|p| p.manifest.name == name).collect();
    match matches.as_slice() {
        [one] => Ok(one),
        [] => Err(Failure::new(format!(
            "no plugin named `{name}` is installed"
        ))),
        many => Err(Failure::new(format!(
            "`{name}` is ambiguous: {}",
            many.iter()
                .map(|p| p.manifest.full_name())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

fn risk(permission: &str) -> &'static str {
    match Permission::parse(permission).map(Permission::risk) {
        Ok(Risk::Low) => "low risk",
        Ok(Risk::Medium) => "medium risk",
        Ok(Risk::High) => "high risk",
        Ok(Risk::HostDefined) => "risk set by the CLI",
        Err(_) => "invalid",
    }
}

fn describe(request: &PermissionRequest) -> String {
    let optional = if request.optional { ", optional" } else { "" };
    format!(
        "  {} ({}{optional}): {}\n",
        request.permission,
        risk(&request.permission),
        request.reason
    )
}

fn list(context: &mut ExtensionContext<'_>, json: bool) {
    let plugins = context.host().registry().plugins.clone();
    if json {
        let entries: Vec<serde_json::Value> = plugins
            .iter()
            .map(|p| {
                serde_json::json!({
                    "name": p.manifest.full_name(),
                    "version": p.manifest.version,
                    "digest": p.digest,
                    "commands": p.manifest.commands.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
                    "grants": p.grants,
                    "linked": p.linked,
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&entries).unwrap_or_default();
        context.print(&format!("{text}\n"));
        return;
    }
    if plugins.is_empty() {
        context.print("No plugins installed.\n");
        return;
    }
    let width = plugins
        .iter()
        .map(|p| p.manifest.full_name().len())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for plugin in &plugins {
        let commands = plugin.manifest.commands.len();
        let _ = writeln!(
            out,
            "{:width$}  {}  {commands} command{}",
            plugin.manifest.full_name(),
            plugin.manifest.version,
            if commands == 1 { "" } else { "s" }
        );
    }
    context.print(&out);
}

fn install(context: &mut ExtensionContext<'_>, parsed: &Parsed) -> Result<(), Failure> {
    let path = Path::new(text(parsed, "file").unwrap_or_default());
    let size = std::fs::metadata(path)
        .map_err(|e| Failure::new(format!("{}: {e}", path.display())))?
        .len();
    if size > MAX_PLUGIN_BYTES {
        return Err(Failure::new(format!(
            "{} is {size} bytes; the limit is {MAX_PLUGIN_BYTES}",
            path.display()
        )));
    }
    let wasm = std::fs::read(path).map_err(|e| Failure::new(format!("{}: {e}", path.display())))?;
    if let Some(expected) = text(parsed, "sha256") {
        let actual = hullkit_runtime::digest(&wasm);
        if !actual
            .trim_start_matches("sha256:")
            .eq_ignore_ascii_case(expected.trim_start_matches("sha256:"))
        {
            return Err(Failure::new(format!(
                "{} is {actual}, not sha256:{expected}",
                path.display()
            )));
        }
    }
    let manifest =
        hullkit_manifest::from_component(&wasm).map_err(|e| Failure::new(e.to_string()))?;
    let full_name = manifest.full_name();
    let previous = context.host().registry().get(&full_name).cloned();

    let grants = consent(context, &manifest, previous.as_ref(), parsed)?;
    let installed = context.host().install(&wasm, grants)?.clone();
    let verb = match previous {
        Some(old) if old.manifest.version != installed.manifest.version => {
            format!("Upgraded {full_name} from {} to", old.manifest.version)
        }
        Some(_) => format!("Reinstalled {full_name}"),
        None => format!("Installed {full_name}"),
    };
    context.print(&format!("{verb} {}.\n", installed.manifest.version));
    Ok(())
}

/// Decides the grants for a plugin being installed: from `--approve` or `<PREFIX>_APPROVE`
/// without a terminal, otherwise by asking about each permission not already approved.
fn consent(
    context: &mut ExtensionContext<'_>,
    manifest: &Manifest,
    previous: Option<&InstalledPlugin>,
    parsed: &Parsed,
) -> Result<Vec<String>, Failure> {
    let requested: Vec<&PermissionRequest> = manifest.permissions.iter().collect();
    let full_name = manifest.full_name();
    let listing: String = requested.iter().map(|r| describe(r)).collect();
    let prefix = context.host().config().env_prefix();
    let approve = text(parsed, "approve")
        .map(str::to_owned)
        .or_else(|| context.env(&format!("{prefix}_APPROVE")));

    if let Some(approve) = approve {
        let approved: BTreeSet<&str> = approve
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .collect();
        let wanted: BTreeSet<&str> = requested.iter().map(|r| r.permission.as_str()).collect();
        if approved != wanted {
            return Err(Failure::permission(format!(
                "{full_name} {} requests {}; --approve must list exactly the permissions requested:\n{listing}",
                manifest.version,
                if wanted.is_empty() {
                    "no permissions".to_owned()
                } else {
                    format!("{} permission(s)", wanted.len())
                }
            )));
        }
        return Ok(wanted.into_iter().map(str::to_owned).collect());
    }

    // Already granted and still requested: kept. Requested before but declined: not asked again.
    let asked_before: BTreeSet<&str> = previous.map_or_else(BTreeSet::new, |p| {
        p.manifest
            .permissions
            .iter()
            .map(|r| r.permission.as_str())
            .collect()
    });
    let mut grants: Vec<String> = previous.map_or_else(Vec::new, |p| {
        p.grants
            .iter()
            .filter(|g| requested.iter().any(|r| &r.permission == *g))
            .cloned()
            .collect()
    });
    let new: Vec<&PermissionRequest> = requested
        .iter()
        .copied()
        .filter(|r| !asked_before.contains(r.permission.as_str()))
        .collect();
    if new.is_empty() {
        return Ok(grants);
    }
    if !context.interactive() {
        let all: Vec<&str> = requested.iter().map(|r| r.permission.as_str()).collect();
        return Err(Failure::permission(format!(
            "{full_name} {} requests permissions that need your approval:\n{}Run this again in a terminal, or pass --approve {} (or set {prefix}_APPROVE).",
            manifest.version,
            new.iter().map(|r| describe(r)).collect::<String>(),
            all.join(",")
        )));
    }
    context.print(&format!(
        "{full_name} {} requests {}:\n{}",
        manifest.version,
        if previous.is_some() {
            "new permissions"
        } else {
            "these permissions"
        },
        new.iter().map(|r| describe(r)).collect::<String>()
    ));
    for request in new {
        let answer = context.prompt(Prompt::Confirm {
            message: format!("Grant {}?", request.permission),
            default: false,
        });
        if matches!(answer, Ok(Answer::Yes(true))) {
            grants.push(request.permission.clone());
        } else if request.optional {
            context.print(&format!(
                "Skipped {}; the plugin will work without it.\n",
                request.permission
            ));
        } else {
            return Err(Failure::permission(format!(
                "install cancelled: {} needs {}",
                full_name, request.permission
            )));
        }
    }
    Ok(grants)
}

fn uninstall(context: &mut ExtensionContext<'_>, parsed: &Parsed) -> Result<(), Failure> {
    let name = text(parsed, "name").unwrap_or_default();
    let full_name = find(context.host(), name)?.manifest.full_name();
    let removed = context.host().uninstall(&full_name)?;
    let (data, cache, config) = context
        .host()
        .dirs()
        .plugin_state(&removed.manifest.publisher, &removed.manifest.name);
    let _ = std::fs::remove_dir_all(&cache);
    let has_data = data.exists() || config.exists();
    let delete = has_data
        && !flag(parsed, "keep-data")
        && matches!(
            context.prompt(Prompt::Confirm {
                message: format!("Also delete {full_name}'s private data?"),
                default: false,
            }),
            Ok(Answer::Yes(true))
        );
    if delete {
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_file(&config);
        context.print(&format!("Uninstalled {full_name} and deleted its data.\n"));
    } else if has_data {
        context.print(&format!(
            "Uninstalled {full_name}. Its private data was kept in {}.\n",
            data.display()
        ));
    } else {
        context.print(&format!("Uninstalled {full_name}.\n"));
    }
    Ok(())
}

fn inspect(context: &mut ExtensionContext<'_>, parsed: &Parsed) -> Result<(), Failure> {
    let name = text(parsed, "name").unwrap_or_default();
    let plugin = find(context.host(), name)?.clone();
    if parsed.json {
        let mut value = serde_json::to_value(&plugin).unwrap_or_default();
        if let Some(object) = value.as_object_mut() {
            object.insert("name".into(), plugin.manifest.full_name().into());
        }
        context.print(&format!(
            "{}\n",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        ));
        return Ok(());
    }
    let m = &plugin.manifest;
    let mut out = format!(
        "{} {}\n{}\n\nDigest: {}\n",
        m.full_name(),
        m.version,
        m.description,
        plugin.digest
    );
    if let Some(license) = &m.license {
        let _ = writeln!(out, "License: {license}");
    }
    let _ = writeln!(out, "\nCommands:");
    for command in &m.commands {
        let _ = writeln!(out, "  {}  {}", command.id, command.summary);
    }
    out.push_str(&permission_lines(&plugin));
    context.print(&out);
    Ok(())
}

fn permission_lines(plugin: &InstalledPlugin) -> String {
    if plugin.manifest.permissions.is_empty() {
        return "\nPermissions: none requested\n".to_owned();
    }
    let mut out = String::from("\nPermissions:\n");
    for request in &plugin.manifest.permissions {
        let state = if plugin.grants.contains(&request.permission) {
            "granted"
        } else {
            "not granted"
        };
        let _ = writeln!(
            out,
            "  {} ({}, {state}): {}",
            request.permission,
            risk(&request.permission),
            request.reason
        );
    }
    out
}

fn permissions(context: &mut ExtensionContext<'_>, parsed: &Parsed) -> Result<(), Failure> {
    let name = text(parsed, "name").unwrap_or_default();
    let plugin = find(context.host(), name)?.clone();
    let revoke = texts(parsed, "revoke");
    if revoke.is_empty() {
        let text = format!(
            "{} {}{}",
            plugin.manifest.full_name(),
            plugin.manifest.version,
            permission_lines(&plugin)
        );
        context.print(&text);
        return Ok(());
    }
    if let Some(missing) = revoke
        .iter()
        .find(|r| !plugin.grants.iter().any(|g| g == *r))
    {
        return Err(Failure::new(format!(
            "{} does not have `{missing}`",
            plugin.manifest.full_name()
        )));
    }
    let grants: Vec<String> = plugin
        .grants
        .iter()
        .filter(|g| !revoke.contains(&g.as_str()))
        .cloned()
        .collect();
    context
        .host()
        .set_grants(&plugin.manifest.full_name(), grants)?;
    for permission in revoke {
        context.print(&format!(
            "Revoked {permission} from {}.\n",
            plugin.manifest.full_name()
        ));
    }
    Ok(())
}
