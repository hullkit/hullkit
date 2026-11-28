//! Every manifest rule: the full example passes, and each kind of mistake is reported at its path.

use hullkit_manifest::{
    CommandState, MAX_MANIFEST_BYTES, ManifestError, ValueType, Violation, parse_json,
};
use serde_json::{Value, json};

const FULL: &str = include_str!("fixtures/full.json");

fn minimal() -> Value {
    json!({
        "schema": 1,
        "name": "hello",
        "publisher": "acme",
        "version": "0.1.0",
        "description": "Says hello.",
        "api": "^0.1",
        "commands": [{ "id": "hello", "summary": "Say hello" }]
    })
}

/// Applies `edit` to the minimal manifest and returns the violations, or none if it is valid.
fn violations(edit: impl FnOnce(&mut Value)) -> Vec<Violation> {
    let mut manifest = minimal();
    edit(&mut manifest);
    match parse_json(&manifest.to_string()) {
        Ok(_) => Vec::new(),
        Err(ManifestError::Invalid(violations)) => violations,
        Err(other) => vec![Violation {
            path: "<parse>".into(),
            message: other.to_string(),
        }],
    }
}

/// Asserts that exactly one violation is reported, at `path`, with a message containing `needle`.
fn assert_violation(found: &[Violation], path: &str, needle: &str) {
    assert!(
        found.len() == 1 && found[0].path == path && found[0].message.contains(needle),
        "expected one violation at {path} containing {needle:?}, got {found:#?}"
    );
}

#[test]
fn the_full_example_using_every_field_is_valid() {
    let manifest = parse_json(FULL);
    assert!(manifest.is_ok(), "{manifest:#?}");
    let manifest = manifest.unwrap_or_else(|_| unreachable!());
    assert_eq!(manifest.full_name(), "acme/deploy");
    assert_eq!(manifest.commands.len(), 3);
    assert_eq!(manifest.commands[0].flags[0].value_type, ValueType::Enum);
    assert_eq!(manifest.commands[1].state, CommandState::Beta);
    assert!(manifest.commands[0].strict, "strict defaults to true");
    assert!(!manifest.commands[1].strict);
}

#[test]
fn the_minimal_manifest_is_valid() {
    assert_eq!(violations(|_| {}), Vec::new());
}

#[test]
fn supports_contract_follows_the_api_requirement() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = parse_json(FULL)?;
    assert!(manifest.supports_contract(&semver::Version::new(0, 1, 0)));
    assert!(manifest.supports_contract(&semver::Version::new(0, 1, 7)));
    assert!(!manifest.supports_contract(&semver::Version::new(0, 2, 0)));
    assert!(!manifest.supports_contract(&semver::Version::new(1, 0, 0)));
    Ok(())
}

#[test]
fn unknown_fields_and_wrong_shapes_are_refused_before_validation() {
    let found = violations(|m| m["colour"] = json!("blue"));
    assert_violation(&found, "<parse>", "unknown field `colour`");
    let found = violations(|m| m["commands"] = json!("hello"));
    assert_violation(&found, "<parse>", "invalid type");
}

#[test]
fn manifests_larger_than_the_limit_are_refused_before_parsing() {
    let oversized = " ".repeat(MAX_MANIFEST_BYTES + 1);
    assert!(
        matches!(parse_json(&oversized), Err(ManifestError::TooLarge { len, max }) if len == MAX_MANIFEST_BYTES + 1 && max == MAX_MANIFEST_BYTES)
    );
}

#[test]
fn identity_fields_are_checked() {
    assert_violation(
        &violations(|m| m["schema"] = json!(2)),
        "schema",
        "not supported",
    );
    assert_violation(
        &violations(|m| m["name"] = json!("Hello")),
        "name",
        "lowercase",
    );
    assert_violation(
        &violations(|m| m["publisher"] = json!("-acme")),
        "publisher",
        "lowercase",
    );
    assert_violation(
        &violations(|m| m["version"] = json!("1.0")),
        "version",
        "semver",
    );
    assert_violation(
        &violations(|m| m["description"] = json!("  ")),
        "description",
        "empty",
    );
    assert_violation(
        &violations(|m| m["license"] = json!("MIT; rm -rf")),
        "license",
        "SPDX",
    );
    assert_violation(
        &violations(|m| m["repository"] = json!("http://example.com")),
        "repository",
        "https://",
    );
    assert_violation(
        &violations(|m| m["api"] = json!("latest")),
        "api",
        "semver requirement",
    );
}

#[test]
fn requires_and_targets_are_checked() {
    assert_violation(
        &violations(|m| m["requires"] = json!(["acme:cli/auth"])),
        "requires[0]",
        "@<requirement>",
    );
    assert_violation(
        &violations(|m| m["requires"] = json!(["acme/auth@^1"])),
        "requires[0]",
        "<namespace>:<package>/<interface>",
    );
    assert_violation(
        &violations(|m| m["requires"] = json!(["acme:cli/auth@one"])),
        "requires[0]",
        "semver requirement",
    );
    assert_violation(
        &violations(|m| m["requires"] = json!(["hullkit:plugin/output@^0.1"])),
        "requires[0]",
        "declared with `api`",
    );
    assert_violation(
        &violations(|m| m["requires"] = json!(["acme:cli/auth@^1", "acme:cli/auth@^1"])),
        "requires[1]",
        "more than once",
    );
    assert_violation(
        &violations(|m| m["targets"] = json!(["Acme CLI"])),
        "targets[0]",
        "lowercase",
    );
}

#[test]
fn commands_need_valid_unique_ids_and_aliases() {
    assert_violation(
        &violations(|m| m["commands"] = json!([])),
        "commands",
        "at least one",
    );
    assert_violation(
        &violations(|m| m["commands"][0]["id"] = json!("deploy::status")),
        "commands[0].id",
        "segments",
    );
    assert_violation(
        &violations(|m| m["commands"][0]["summary"] = json!("")),
        "commands[0].summary",
        "empty",
    );
    let found = violations(|m| {
        m["commands"] = json!([
            { "id": "hello", "summary": "Say hello" },
            { "id": "greet", "summary": "Greet", "aliases": ["hello"] }
        ]);
    });
    assert_violation(&found, "commands[1].aliases[0]", "more than once");
}

#[test]
fn deprecated_commands_need_a_message_and_only_they_may_have_one() {
    assert_violation(
        &violations(|m| m["commands"][0]["state"] = json!("deprecated")),
        "commands[0].deprecation-message",
        "required",
    );
    assert_violation(
        &violations(|m| m["commands"][0]["deprecation-message"] = json!("Use x.")),
        "commands[0].deprecation-message",
        "only allowed",
    );
}

#[test]
fn flags_are_checked() {
    let flag = |extra: Value| {
        violations(move |m| {
            let mut flag = json!({ "name": "env", "type": "string", "summary": "Environment" });
            if let (Some(flag), Some(extra)) = (flag.as_object_mut(), extra.as_object()) {
                flag.extend(extra.clone());
            }
            m["commands"][0]["flags"] = json!([flag]);
        })
    };
    let path = "commands[0].flags[0]";
    assert_violation(
        &flag(json!({ "name": "help" })),
        &format!("{path}.name"),
        "provided by the host",
    );
    assert_violation(
        &flag(json!({ "name": "Env" })),
        &format!("{path}.name"),
        "lowercase",
    );
    assert_violation(
        &flag(json!({ "char": "h" })),
        &format!("{path}.char"),
        "provided by the host",
    );
    assert_violation(
        &flag(json!({ "char": "-" })),
        &format!("{path}.char"),
        "ASCII letter",
    );
    assert_violation(
        &flag(json!({ "type": "boolean", "required": true })),
        &format!("{path}.required"),
        "cannot be required",
    );
    assert_violation(
        &flag(json!({ "allow-no": true })),
        &format!("{path}.allow-no"),
        "boolean",
    );
    assert_violation(
        &flag(json!({ "required": true, "default": "x" })),
        &format!("{path}.default"),
        "cannot have a default",
    );
    assert_violation(
        &flag(json!({ "env": "1ENV" })),
        &format!("{path}.env"),
        "environment variable",
    );
    assert_violation(
        &flag(json!({ "type": "enum" })),
        &format!("{path}.options"),
        "must list its options",
    );
    assert_violation(
        &flag(json!({ "type": "integer", "options": ["1"] })),
        &format!("{path}.options"),
        "only allowed",
    );
    assert_violation(
        &flag(json!({ "options": ["a", "a"] })),
        &format!("{path}.options[1]"),
        "more than once",
    );
    assert_violation(
        &flag(json!({ "options": ["a"], "default": "b" })),
        &format!("{path}.default"),
        "not one of the options",
    );
    assert_violation(
        &flag(json!({ "type": "integer", "default": 1.5 })),
        &format!("{path}.default"),
        "an integer",
    );
    assert_violation(
        &flag(json!({ "type": "duration", "default": "30s" })),
        &format!("{path}.default"),
        "milliseconds",
    );
    assert_violation(
        &flag(json!({ "multiple": true, "default": "x" })),
        &format!("{path}.default"),
        "must be an array",
    );
    assert_violation(
        &flag(json!({ "multiple": true, "default": [1] })),
        &format!("{path}.default[0]"),
        "a string",
    );
    assert_violation(
        &flag(json!({ "exclusive": ["env"] })),
        &format!("{path}.exclusive[0]"),
        "itself",
    );
    assert_violation(
        &flag(json!({ "depends-on": ["region"] })),
        &format!("{path}.depends-on[0]"),
        "not a flag",
    );
}

#[test]
fn duplicate_flag_names_and_short_flags_are_refused() {
    let found = violations(|m| {
        m["commands"][0]["flags"] = json!([
            { "name": "env", "char": "e", "type": "string", "summary": "One" },
            { "name": "env", "char": "e", "type": "string", "summary": "Two" }
        ]);
    });
    assert_eq!(
        found.iter().map(|v| v.path.as_str()).collect::<Vec<_>>(),
        ["commands[0].flags[1].name", "commands[0].flags[1].char"]
    );
}

#[test]
fn args_are_checked() {
    let args = |value: Value| violations(move |m| m["commands"][0]["args"] = value);
    assert_violation(
        &args(json!([{ "name": "on", "type": "boolean" }])),
        "commands[0].args[0].type",
        "use a flag",
    );
    assert_violation(
        &args(
            json!([{ "name": "a", "type": "string" }, { "name": "b", "type": "string", "required": true }]),
        ),
        "commands[0].args[1].required",
        "cannot follow an optional",
    );
    assert_violation(
        &args(
            json!([{ "name": "a", "type": "string", "multiple": true }, { "name": "b", "type": "string" }]),
        ),
        "commands[0].args[0].multiple",
        "only the last",
    );
    assert_violation(
        &args(json!([{ "name": "a", "type": "string", "required": true, "default": "x" }])),
        "commands[0].args[0].default",
        "cannot have a default",
    );
    assert_violation(
        &args(json!([{ "name": "a", "type": "string" }, { "name": "a", "type": "path" }])),
        "commands[0].args[1].name",
        "more than once",
    );
}

#[test]
fn topics_are_checked() {
    assert_violation(
        &violations(|m| m["topics"] = json!([{ "name": "Deploy", "description": "x" }])),
        "topics[0].name",
        "segments",
    );
    assert_violation(
        &violations(|m| m["topics"] = json!([{ "name": "deploy", "description": "" }])),
        "topics[0].description",
        "empty",
    );
}

#[test]
fn hooks_are_checked() {
    let hooks = |value: Value| violations(move |m| m["hooks"] = value);
    assert_violation(
        &hooks(json!([{ "event": "startup" }])),
        "hooks[0].event",
        "not a hook event",
    );
    assert_violation(
        &hooks(json!([{ "event": "custom:" }])),
        "hooks[0].event",
        "not a hook event",
    );
    assert_violation(
        &hooks(json!([{ "event": "init", "commands": ["hello"] }])),
        "hooks[0].commands",
        "only prerun",
    );
    assert_violation(
        &hooks(json!([{ "event": "prerun", "commands": ["deploy*"] }])),
        "hooks[0].commands[0]",
        "command id",
    );
    assert_violation(
        &hooks(json!([{ "event": "init" }, { "event": "init" }])),
        "hooks[1].event",
        "more than once",
    );
    assert_eq!(
        hooks(json!([{ "event": "postrun", "commands": ["*", "deploy", "deploy:*"] }])),
        Vec::new()
    );
}

#[test]
fn permissions_are_checked_with_the_permission_grammar() {
    let permissions = |value: Value| violations(move |m| m["permissions"] = value);
    assert_violation(
        &permissions(json!([{ "permission": "net:*", "reason": "Everything" }])),
        "permissions[0].permission",
        "too broad",
    );
    assert_violation(
        &permissions(json!([{ "permission": "env:HOME", "reason": " " }])),
        "permissions[0].reason",
        "empty",
    );
    assert_violation(
        &permissions(json!([{ "permission": "env:HOME", "reason": "x".repeat(201) }])),
        "permissions[0].reason",
        "201 characters",
    );
    assert_violation(
        &permissions(json!([
            { "permission": "net:api.acme.dev", "reason": "API" },
            { "permission": "net:api.acme.dev:443", "reason": "API again" }
        ])),
        "permissions[1].permission",
        "more than once",
    );
}

#[test]
fn limits_must_be_positive() {
    let found = violations(|m| m["limits"] = json!({ "memory-mb": 0, "time-ms": 0 }));
    assert_eq!(
        found.iter().map(|v| v.path.as_str()).collect::<Vec<_>>(),
        ["limits.memory-mb", "limits.time-ms"]
    );
}

#[test]
fn every_violation_is_reported_not_just_the_first() {
    let found = violations(|m| {
        m["name"] = json!("Bad Name");
        m["version"] = json!("one");
        m["commands"][0]["summary"] = json!("");
    });
    assert_eq!(
        found.iter().map(|v| v.path.as_str()).collect::<Vec<_>>(),
        ["name", "version", "commands[0].summary"]
    );
}
