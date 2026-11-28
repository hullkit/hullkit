//! The manifest rules from "Plugin package format and manifest" in `docs/spec.md`.
//!
//! Validation collects every violation instead of stopping at the first, so a plugin author sees
//! all problems in one build.

use std::collections::BTreeSet;
use std::fmt;

use hullkit_permissions::Permission;
use serde_json::Value;

use crate::model::{Arg, Command, CommandState, Flag, HookSubscription, Manifest, ValueType};

/// The only manifest schema version this crate reads.
pub const SUPPORTED_SCHEMA: u32 = 1;

/// Longest name, id segment, alias segment or topic segment, in bytes.
pub const MAX_SEGMENT_LEN: usize = 64;

/// Longest permission reason, in characters.
pub const MAX_REASON_CHARS: usize = 200;

/// Longest license expression, in bytes.
const MAX_LICENSE_LEN: usize = 128;

/// Flag names the host provides on every command.
const RESERVED_FLAG_NAMES: &[&str] = &["help", "json", "version"];

/// Short flags the host provides on every command.
const RESERVED_FLAG_CHARS: &[char] = &['h'];

/// Events that may be scoped to commands.
const COMMAND_EVENTS: &[&str] = &["prerun", "postrun", "finally"];

/// Events that apply to the whole run.
const RUN_EVENTS: &[&str] = &["init", "command-not-found", "update"];

/// One broken rule, with the JSON path of the value that broke it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// Where the problem is, such as `commands[2].flags[0].name`.
    pub path: String,
    /// What is wrong, in a sentence.
    pub message: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

#[derive(Default)]
struct Check {
    violations: Vec<Violation>,
}

impl Check {
    fn fail(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.violations.push(Violation {
            path: path.into(),
            message: message.into(),
        });
    }

    fn non_empty(&mut self, path: &str, value: &str) {
        if value.trim().is_empty() {
            self.fail(path, "must not be empty");
        }
    }

    fn ident(&mut self, path: &str, value: &str) {
        if !is_ident(value) {
            self.fail(path, format!("`{value}` must be 1 to {MAX_SEGMENT_LEN} lowercase letters, digits or `-`, not starting or ending with `-`"));
        }
    }

    fn command_id(&mut self, path: &str, value: &str) {
        if !value.split(':').all(is_ident) {
            self.fail(
                path,
                format!(
                    "`{value}` must be segments of lowercase letters, digits or `-`, joined by `:`"
                ),
            );
        }
    }

    fn unique<'a>(&mut self, seen: &mut BTreeSet<&'a str>, path: &str, value: &'a str, what: &str) {
        if !seen.insert(value) {
            self.fail(path, format!("{what} `{value}` is declared more than once"));
        }
    }
}

fn is_ident(value: &str) -> bool {
    (1..=MAX_SEGMENT_LEN).contains(&value.len())
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Applies every rule to `manifest` and returns the violations, in document order.
pub(crate) fn validate(manifest: &Manifest) -> Vec<Violation> {
    let mut check = Check::default();
    check_identity(&mut check, manifest);
    check_requirements(&mut check, manifest);
    check_commands(&mut check, &manifest.commands);
    check_topics(&mut check, manifest);
    check_hooks(&mut check, &manifest.hooks);
    check_permissions(&mut check, manifest);
    if let Some(limits) = manifest.limits {
        if limits.memory_mb == Some(0) {
            check.fail("limits.memory-mb", "must be greater than 0");
        }
        if limits.time_ms == Some(0) {
            check.fail("limits.time-ms", "must be greater than 0");
        }
    }
    check.violations
}

fn check_identity(check: &mut Check, manifest: &Manifest) {
    if manifest.schema != SUPPORTED_SCHEMA {
        check.fail(
            "schema",
            format!(
                "schema {} is not supported; this host reads schema {SUPPORTED_SCHEMA}",
                manifest.schema
            ),
        );
    }
    check.ident("name", &manifest.name);
    check.ident("publisher", &manifest.publisher);
    if let Err(error) = semver::Version::parse(&manifest.version) {
        check.fail(
            "version",
            format!("`{}` is not a semver version: {error}", manifest.version),
        );
    }
    check.non_empty("description", &manifest.description);
    if let Some(license) = &manifest.license {
        let valid_chars = license
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" .+-()".contains(&b));
        if license.trim().is_empty() || license.len() > MAX_LICENSE_LEN || !valid_chars {
            check.fail(
                "license",
                format!("`{license}` is not an SPDX license expression"),
            );
        }
    }
    for (path, url) in [
        ("repository", &manifest.repository),
        ("homepage", &manifest.homepage),
    ] {
        if let Some(url) = url
            && !url.starts_with("https://")
        {
            check.fail(path, format!("`{url}` must be an https:// URL"));
        }
    }
}

fn check_requirements(check: &mut Check, manifest: &Manifest) {
    if let Err(error) = semver::VersionReq::parse(&manifest.api) {
        check.fail(
            "api",
            format!("`{}` is not a semver requirement: {error}", manifest.api),
        );
    }
    let mut seen = BTreeSet::new();
    for (i, requirement) in manifest.requires.iter().enumerate() {
        let path = format!("requires[{i}]");
        check.unique(&mut seen, &path, requirement, "requirement");
        let Some((interface, version)) = requirement.split_once('@') else {
            check.fail(
                &path,
                format!(
                    "`{requirement}` must be `<namespace>:<package>/<interface>@<requirement>`"
                ),
            );
            continue;
        };
        let parts = interface
            .split_once(':')
            .and_then(|(ns, rest)| rest.split_once('/').map(|(pkg, name)| (ns, pkg, name)));
        match parts {
            Some((namespace, package, name))
                if is_ident(namespace) && is_ident(package) && is_ident(name) =>
            {
                if namespace == "hullkit" && package == "plugin" {
                    check.fail(
                        &path,
                        "the hullkit:plugin contract is declared with `api`, not `requires`",
                    );
                }
            }
            _ => check.fail(
                &path,
                format!("`{interface}` must be `<namespace>:<package>/<interface>`"),
            ),
        }
        if let Err(error) = semver::VersionReq::parse(version) {
            check.fail(
                &path,
                format!("`{version}` is not a semver requirement: {error}"),
            );
        }
    }
    let mut seen = BTreeSet::new();
    for (i, target) in manifest.targets.iter().enumerate() {
        let path = format!("targets[{i}]");
        check.ident(&path, target);
        check.unique(&mut seen, &path, target, "target");
    }
}

fn check_commands(check: &mut Check, commands: &[Command]) {
    if commands.is_empty() {
        check.fail("commands", "must declare at least one command");
    }
    // Ids and aliases share one namespace: each must resolve to exactly one command.
    let mut names = BTreeSet::new();
    for (i, command) in commands.iter().enumerate() {
        let path = format!("commands[{i}]");
        check.command_id(&format!("{path}.id"), &command.id);
        check.unique(
            &mut names,
            &format!("{path}.id"),
            &command.id,
            "command id or alias",
        );
        for (j, alias) in command.aliases.iter().enumerate() {
            let alias_path = format!("{path}.aliases[{j}]");
            check.command_id(&alias_path, alias);
            check.unique(&mut names, &alias_path, alias, "command id or alias");
        }
        check.non_empty(&format!("{path}.summary"), &command.summary);
        match (command.state, &command.deprecation_message) {
            (CommandState::Deprecated, None) => {
                check.fail(
                    format!("{path}.deprecation-message"),
                    "is required when state is `deprecated`",
                );
            }
            (CommandState::Deprecated, Some(message)) => {
                check.non_empty(&format!("{path}.deprecation-message"), message);
            }
            (_, Some(_)) => check.fail(
                format!("{path}.deprecation-message"),
                "is only allowed when state is `deprecated`",
            ),
            (_, None) => {}
        }
        for (j, example) in command.examples.iter().enumerate() {
            check.non_empty(&format!("{path}.examples[{j}].command"), &example.command);
        }
        check_flags(check, &path, &command.flags);
        check_args(check, &path, &command.args);
    }
}

fn check_flags(check: &mut Check, command_path: &str, flags: &[Flag]) {
    let declared: BTreeSet<&str> = flags.iter().map(|flag| flag.name.as_str()).collect();
    let mut names = BTreeSet::new();
    let mut chars = BTreeSet::new();
    for (i, flag) in flags.iter().enumerate() {
        let path = format!("{command_path}.flags[{i}]");
        check.ident(&format!("{path}.name"), &flag.name);
        check.unique(&mut names, &format!("{path}.name"), &flag.name, "flag");
        if RESERVED_FLAG_NAMES.contains(&flag.name.as_str()) {
            check.fail(
                format!("{path}.name"),
                format!("`--{}` is provided by the host on every command", flag.name),
            );
        }
        if let Some(short) = flag.char {
            if !short.is_ascii_alphanumeric() {
                check.fail(
                    format!("{path}.char"),
                    format!("`{short}` must be one ASCII letter or digit"),
                );
            } else if RESERVED_FLAG_CHARS.contains(&short) {
                check.fail(
                    format!("{path}.char"),
                    format!("`-{short}` is provided by the host on every command"),
                );
            } else if !chars.insert(short) {
                check.fail(
                    format!("{path}.char"),
                    format!("short flag `-{short}` is declared more than once"),
                );
            }
        }
        check.non_empty(&format!("{path}.summary"), &flag.summary);
        if flag.value_type == ValueType::Boolean {
            if flag.required {
                check.fail(
                    format!("{path}.required"),
                    "a boolean flag cannot be required",
                );
            }
            if flag.multiple {
                check.fail(
                    format!("{path}.multiple"),
                    "a boolean flag cannot be given more than once",
                );
            }
        } else if flag.allow_no {
            check.fail(
                format!("{path}.allow-no"),
                "is only allowed on boolean flags",
            );
        }
        if flag.required && flag.default.is_some() {
            check.fail(
                format!("{path}.default"),
                "a required flag cannot have a default",
            );
        }
        if let Some(env) = &flag.env
            && !is_env_name(env)
        {
            check.fail(
                format!("{path}.env"),
                format!("`{env}` is not a valid environment variable name"),
            );
        }
        check_values(
            check,
            &path,
            flag.value_type,
            flag.multiple,
            &flag.options,
            flag.default.as_ref(),
        );
        for (field, references) in [
            ("exclusive", &flag.exclusive),
            ("depends-on", &flag.depends_on),
        ] {
            for (j, other) in references.iter().enumerate() {
                let ref_path = format!("{path}.{field}[{j}]");
                if other == &flag.name {
                    check.fail(&ref_path, "a flag cannot refer to itself");
                } else if !declared.contains(other.as_str()) {
                    check.fail(
                        &ref_path,
                        format!("`{other}` is not a flag of this command"),
                    );
                }
            }
        }
    }
}

fn check_args(check: &mut Check, command_path: &str, args: &[Arg]) {
    let mut names = BTreeSet::new();
    let mut seen_optional = false;
    for (i, arg) in args.iter().enumerate() {
        let path = format!("{command_path}.args[{i}]");
        check.ident(&format!("{path}.name"), &arg.name);
        check.unique(&mut names, &format!("{path}.name"), &arg.name, "argument");
        if arg.value_type == ValueType::Boolean {
            check.fail(
                format!("{path}.type"),
                "an argument cannot be boolean; use a flag",
            );
        }
        if arg.required && seen_optional {
            check.fail(
                format!("{path}.required"),
                "a required argument cannot follow an optional one",
            );
        }
        seen_optional |= !arg.required;
        if arg.multiple && i + 1 != args.len() {
            check.fail(
                format!("{path}.multiple"),
                "only the last argument can take multiple values",
            );
        }
        if arg.required && arg.default.is_some() {
            check.fail(
                format!("{path}.default"),
                "a required argument cannot have a default",
            );
        }
        if let Some(summary) = &arg.summary {
            check.non_empty(&format!("{path}.summary"), summary);
        }
        check_values(
            check,
            &path,
            arg.value_type,
            arg.multiple,
            &arg.options,
            arg.default.as_ref(),
        );
    }
}

/// Checks `options` and `default` against the declared type.
fn check_values(
    check: &mut Check,
    path: &str,
    value_type: ValueType,
    multiple: bool,
    options: &[String],
    default: Option<&Value>,
) {
    match value_type {
        ValueType::Enum if options.is_empty() => {
            check.fail(format!("{path}.options"), "an enum must list its options");
        }
        ValueType::Enum | ValueType::String => {}
        _ if !options.is_empty() => {
            check.fail(
                format!("{path}.options"),
                "options are only allowed for `enum` and `string` values",
            );
        }
        _ => {}
    }
    let mut seen = BTreeSet::new();
    for (i, option) in options.iter().enumerate() {
        let option_path = format!("{path}.options[{i}]");
        check.non_empty(&option_path, option);
        check.unique(&mut seen, &option_path, option, "option");
    }
    let Some(default) = default else { return };
    let default_path = format!("{path}.default");
    if multiple {
        match default {
            Value::Array(values) => {
                for (i, value) in values.iter().enumerate() {
                    check_value(
                        check,
                        &format!("{default_path}[{i}]"),
                        value_type,
                        options,
                        value,
                    );
                }
            }
            _ => check.fail(
                &default_path,
                "must be an array because the value can be given more than once",
            ),
        }
    } else {
        check_value(check, &default_path, value_type, options, default);
    }
}

fn check_value(
    check: &mut Check,
    path: &str,
    value_type: ValueType,
    options: &[String],
    value: &Value,
) {
    let matches = match value_type {
        ValueType::Boolean => value.is_boolean(),
        ValueType::Integer => value.is_i64(),
        ValueType::Float => value.is_number(),
        ValueType::Duration => value.is_u64(),
        ValueType::String | ValueType::Enum | ValueType::Path | ValueType::Url => value.is_string(),
    };
    if !matches {
        let expected = match value_type {
            ValueType::Boolean => "true or false",
            ValueType::Integer => "an integer",
            ValueType::Float => "a number",
            ValueType::Duration => "a whole number of milliseconds",
            ValueType::String | ValueType::Enum | ValueType::Path | ValueType::Url => "a string",
        };
        check.fail(path, format!("must be {expected}"));
        return;
    }
    if let Value::String(text) = value
        && !options.is_empty()
        && !options.contains(text)
    {
        check.fail(path, format!("`{text}` is not one of the options"));
    }
}

fn is_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn check_topics(check: &mut Check, manifest: &Manifest) {
    let mut seen = BTreeSet::new();
    for (i, topic) in manifest.topics.iter().enumerate() {
        let path = format!("topics[{i}]");
        check.command_id(&format!("{path}.name"), &topic.name);
        check.unique(&mut seen, &format!("{path}.name"), &topic.name, "topic");
        check.non_empty(&format!("{path}.description"), &topic.description);
    }
}

fn check_hooks(check: &mut Check, hooks: &[HookSubscription]) {
    let mut seen = BTreeSet::new();
    for (i, hook) in hooks.iter().enumerate() {
        let path = format!("hooks[{i}]");
        check.unique(
            &mut seen,
            &format!("{path}.event"),
            &hook.event,
            "hook event",
        );
        let event = hook.event.as_str();
        let scoped = COMMAND_EVENTS.contains(&event);
        let custom = event.strip_prefix("custom:").is_some_and(is_ident);
        if !scoped && !custom && !RUN_EVENTS.contains(&event) {
            check.fail(format!("{path}.event"), format!("`{event}` is not a hook event; expected one of init, prerun, postrun, finally, command-not-found, update, or custom:<name>"));
        }
        if !scoped && !hook.commands.is_empty() {
            check.fail(format!("{path}.commands"), format!("only prerun, postrun and finally hooks can be limited to commands, not `{event}`"));
        }
        for (j, pattern) in hook.commands.iter().enumerate() {
            if !is_command_pattern(pattern) {
                check.fail(
                    format!("{path}.commands[{j}]"),
                    format!("`{pattern}` must be a command id, optionally ending in `:*`, or `*`"),
                );
            }
        }
    }
}

/// `*`, a command id, or a command id prefix followed by `:*`.
fn is_command_pattern(pattern: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let prefix = pattern.strip_suffix(":*").unwrap_or(pattern);
    prefix.split(':').all(is_ident)
}

fn check_permissions(check: &mut Check, manifest: &Manifest) {
    let mut seen = BTreeSet::new();
    for (i, request) in manifest.permissions.iter().enumerate() {
        let path = format!("permissions[{i}]");
        match Permission::parse(&request.permission) {
            // Compare canonical forms so `net:a.com` and `net:a.com:443` count as the same.
            Ok(permission) => {
                if !seen.insert(permission.to_string()) {
                    check.fail(
                        format!("{path}.permission"),
                        format!("`{}` is requested more than once", request.permission),
                    );
                }
            }
            Err(error) => check.fail(
                format!("{path}.permission"),
                format!("`{}`: {error}", request.permission),
            ),
        }
        check.non_empty(&format!("{path}.reason"), &request.reason);
        let length = request.reason.chars().count();
        if length > MAX_REASON_CHARS {
            check.fail(
                format!("{path}.reason"),
                format!("is {length} characters; the limit is {MAX_REASON_CHARS}"),
            );
        }
    }
}
