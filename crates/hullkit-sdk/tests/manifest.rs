//! The compile-time manifest JSON is valid and round-trips through `hullkit-manifest`.

use hullkit_sdk::manifest::{json, json_len};
use hullkit_sdk::prelude::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const FULL: Manifest = Manifest {
    license: Some("MIT"),
    repository: Some("https://github.com/acme/deploy"),
    commands: &[
        Command::new("deploy", "Deploy a service")
            .description("Builds and deploys.\nWaits for \"healthy\".")
            .aliases(&["ship"])
            .json()
            .examples(&[Example {
                command: "{bin} {command} api --env prod",
                description: Some("To prod"),
            }])
            .args(&[
                Arg::string("service").summary("The service").required(),
                Arg::string("region").default(DefaultValue::Text("eu")),
                Arg::string("extra").multiple(),
            ])
            .flags(&[
                Flag::one_of("env", "Target", &["staging", "prod"])
                    .short('e')
                    .required()
                    .env("ACME_ENV"),
                Flag::boolean("force", "Skip checks").short('f').allow_no(),
                Flag::string("tag", "Tags").multiple(),
                Flag::integer("port", "Port").default(DefaultValue::Int(-8080)),
                Flag::new("timeout", ValueType::Duration, "Timeout")
                    .default(DefaultValue::Int(30_000)),
            ]),
        Command {
            state: State::Deprecated("Use `deploy`."),
            strict: false,
            hidden: true,
            ..Command::new("deploy:legacy", "Old deploy")
        },
        Command {
            state: State::Beta,
            ..Command::new("deploy:status", "Status")
        },
    ],
    topics: &[Topic {
        name: "deploy",
        description: "Deploy things",
    }],
    hooks: &[Hook {
        event: "prerun",
        commands: &["deploy:*"],
    }],
    permissions: &[Permission {
        permission: "net:api.acme.dev",
        reason: "Calls the API",
        optional: false,
    }],
    memory_mb: Some(64),
    time_ms: Some(10_000),
    ..Manifest::new("acme", "deploy", "1.2.3", "Deploy Acme services.")
};

const FULL_LEN: usize = json_len(&FULL);
static FULL_JSON: [u8; FULL_LEN] = json::<FULL_LEN>(&FULL);

#[test]
fn full_manifest_is_valid() -> TestResult {
    let text = std::str::from_utf8(&FULL_JSON)?;
    let manifest = hullkit_manifest::parse_json(text)?;
    assert_eq!(manifest.full_name(), "acme/deploy");
    assert_eq!(manifest.api, hullkit_sdk::manifest::API);
    let deploy = &manifest.commands[0];
    assert_eq!(
        deploy.description.as_deref(),
        Some("Builds and deploys.\nWaits for \"healthy\".")
    );
    assert_eq!(deploy.flags[0].char, Some('e'));
    assert_eq!(deploy.flags[3].default, Some(serde_json::json!(-8080)));
    assert_eq!(deploy.args[1].default, Some(serde_json::json!("eu")));
    assert!(deploy.json && deploy.flags[1].allow_no && deploy.args[2].multiple);
    assert_eq!(
        manifest.commands[1].deprecation_message.as_deref(),
        Some("Use `deploy`.")
    );
    assert!(!manifest.commands[1].strict && manifest.commands[1].hidden);
    assert_eq!(manifest.limits.and_then(|l| l.time_ms), Some(10_000));
    assert_eq!(manifest.hooks[0].commands, ["deploy:*"]);
    Ok(())
}

#[test]
fn minimal_manifest_and_escaping() -> TestResult {
    const M: Manifest = Manifest {
        commands: &[Command::new("x", "tab\there \u{1} back\\slash é")],
        ..Manifest::new("a", "b", "0.1.0", "D.")
    };
    const LEN: usize = json_len(&M);
    let bytes = json::<LEN>(&M);
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(
        value["commands"][0]["summary"],
        "tab\there \u{1} back\\slash é"
    );
    assert_eq!(value["schema"], 1);
    hullkit_manifest::parse_json(std::str::from_utf8(&bytes)?)?;
    Ok(())
}
