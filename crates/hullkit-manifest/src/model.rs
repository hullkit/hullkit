//! The manifest's data model, deserialized from the JSON in a plugin's `hullkit:manifest` section.
//!
//! Field names are kebab-case in JSON (`depends-on`, `allow-no`). Unknown fields are rejected so a
//! typo fails loudly instead of being ignored.

use serde::{Deserialize, Serialize};

/// A Hullkit plugin manifest, stored as JSON in the `hullkit:manifest` custom section of the plugin's WebAssembly component.
//
// Deserializing checks shape only. `Manifest::validate`, `parse_json` and `from_component` apply the
// cross-field rules from the spec. (A `//` comment, so it stays out of the generated JSON Schema.)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct Manifest {
    /// Manifest schema version. Must be 1.
    pub schema: u32,
    /// The plugin's name, unique within its publisher: lowercase letters, digits and `-`.
    pub name: String,
    /// The publisher's name: lowercase letters, digits and `-`. The full name is `<publisher>/<name>`.
    pub publisher: String,
    /// The plugin's semver version, such as `1.4.0`.
    pub version: String,
    /// One or two sentences shown in `plugins inspect` and registries.
    pub description: String,
    /// An SPDX license expression, such as `MIT` or `MIT OR Apache-2.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// The source repository URL (`https://`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// The project homepage URL (`https://`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// The `hullkit:plugin` contract versions the plugin was built for, as a semver requirement such as `^0.1`. Advisory: registries filter by it and errors cite it, but installs are decided by checking the plugin's imports.
    pub api: String,
    /// Extra host interfaces the plugin imports, as `<namespace>:<package>/<interface>@<requirement>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Advisory only: CLI ids the plugin was designed for. Registries use it as a search hint; installs never check it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
    /// The plugin's commands. At least one.
    pub commands: Vec<Command>,
    /// Topic descriptions for help.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<Topic>,
    /// The lifecycle events the plugin handles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooks: Vec<HookSubscription>,
    /// The permissions the plugin asks for, each with the reason shown at consent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<PermissionRequest>,
    /// Requested memory and time limits; the host caps them by policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<Limits>,
}

/// One command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct Command {
    /// The command id: segments of lowercase letters, digits and `-`, topics joined by `:`, such as `deploy:status`.
    pub id: String,
    /// One line shown in command lists.
    pub summary: String,
    /// Longer help text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Usage examples shown in help.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
    /// Other ids that run this command.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// Leave the command out of help and completion.
    #[serde(default)]
    pub hidden: bool,
    /// Whether the command is stable, beta or deprecated.
    #[serde(default)]
    pub state: CommandState,
    /// Required when `state` is `deprecated`: what to use instead. Shown by help and when the command runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecation_message: Option<String>,
    /// Reject arguments beyond the declared `args`. Defaults to true.
    #[serde(default = "default_true")]
    pub strict: bool,
    /// The command supports `--json` output.
    #[serde(default)]
    pub json: bool,
    /// The command's flags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<Flag>,
    /// The command's positional arguments, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<Arg>,
}

fn default_true() -> bool {
    true
}

/// A usage example.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct Example {
    /// The command line, such as `{bin} {command} --env prod`. Help replaces `{bin}` with the CLI's name and `{command}` with this command as typed in that CLI, so the example is right in any host.
    pub command: String,
    /// What the example does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A command's stability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub enum CommandState {
    /// Stable (the default).
    #[default]
    Stable,
    /// Usable, but may change; help marks it.
    Beta,
    /// Scheduled for removal; `deprecation-message` says what to use instead.
    Deprecated,
}

/// The type of a flag or argument value. The host parses and validates values before the plugin runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub enum ValueType {
    /// `true` or `false`; a flag without a value.
    Boolean,
    /// Any text.
    String,
    /// A signed 64-bit integer.
    Integer,
    /// A 64-bit float.
    Float,
    /// One of `options`.
    Enum,
    /// A file system path.
    Path,
    /// A URL.
    Url,
    /// A duration such as `30s` or `5m`; delivered in milliseconds. Defaults are given in milliseconds.
    Duration,
}

/// A flag.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the manifest's independent JSON flags"
)]
pub struct Flag {
    /// The long name, without dashes: lowercase letters, digits and `-`.
    pub name: String,
    /// A one-letter short name, such as `e` for `-e`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char: Option<char>,
    /// The value type.
    #[serde(rename = "type")]
    pub value_type: ValueType,
    /// One line shown in help.
    pub summary: String,
    /// The flag must be given.
    #[serde(default)]
    pub required: bool,
    /// The flag may be given more than once.
    #[serde(default)]
    pub multiple: bool,
    /// A static default, matching `type` (an array when `multiple`). Durations are in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Allowed values. Required for `enum`; allowed for `string`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// An environment variable that supplies the value when the flag is not given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// Flags that cannot be combined with this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclusive: Vec<String>,
    /// Flags that must be given with this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    /// For `boolean` flags: also accept `--no-<name>`.
    #[serde(default)]
    pub allow_no: bool,
    /// A heading to group the flag under in help.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help_group: Option<String>,
    /// Leave the flag out of help.
    #[serde(default)]
    pub hidden: bool,
}

/// A positional argument.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct Arg {
    /// The argument's name: lowercase letters, digits and `-`.
    pub name: String,
    /// The value type.
    #[serde(rename = "type")]
    pub value_type: ValueType,
    /// One line shown in help.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The argument must be given. Required arguments come before optional ones.
    #[serde(default)]
    pub required: bool,
    /// The argument takes every remaining value. Only the last argument may be multiple.
    #[serde(default)]
    pub multiple: bool,
    /// A static default, matching `type` (an array when `multiple`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Allowed values. Required for `enum`; allowed for `string`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// A topic description for help.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct Topic {
    /// The topic: segments joined by `:`, such as `deploy` or `deploy:env`.
    pub name: String,
    /// One line shown in help.
    pub description: String,
}

/// A lifecycle event the plugin handles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct HookSubscription {
    /// `init`, `prerun`, `postrun`, `finally`, `command-not-found`, `update`, or `custom:<name>`.
    pub event: String,
    /// For `prerun`, `postrun` and `finally`: only these commands, such as `deploy:*`. Empty means every command, which loads the plugin on every run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

/// A permission the plugin asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct PermissionRequest {
    /// The permission, such as `net:api.example.com` (see the permission grammar in the spec).
    pub permission: String,
    /// Why the plugin needs it, shown at consent. At most 200 characters.
    pub reason: String,
    /// The plugin still works, with less functionality, if the user declines it.
    #[serde(default)]
    pub optional: bool,
}

/// Requested resource limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct Limits {
    /// Memory limit in MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// Time limit per command in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_ms: Option<u32>,
}
