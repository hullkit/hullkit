//! Behavior of the permission grammar: every accepted form, every refusal, risk, and round-trips.

use hullkit_permissions::{Dir, MAX_LEN, Permission, PermissionError, Risk, Scheme};

#[test]
fn parse_accepts_every_documented_form() {
    let cases = [
        ("env:USER", Permission::Env("USER")),
        ("env:_PRIVATE_1", Permission::Env("_PRIVATE_1")),
        (
            "config:telemetry.enabled",
            Permission::Config("telemetry.enabled"),
        ),
        ("fs:read:$CWD", Permission::FsRead(Dir::Cwd)),
        (
            "fs:read:$HOME/.config/acme",
            Permission::FsRead(Dir::Home(".config/acme")),
        ),
        (
            "fs:write:/tmp/build",
            Permission::FsWrite(Dir::Absolute("/tmp/build")),
        ),
        (
            "fs:read:C:\\Users\\ada",
            Permission::FsRead(Dir::Absolute("C:\\Users\\ada")),
        ),
        (
            "net:api.example.com",
            Permission::Net {
                scheme: Scheme::Https,
                host: "api.example.com",
                port: 443,
            },
        ),
        (
            "net:api.example.com:8443",
            Permission::Net {
                scheme: Scheme::Https,
                host: "api.example.com",
                port: 8443,
            },
        ),
        (
            "net:127.0.0.1:8765",
            Permission::Net {
                scheme: Scheme::Https,
                host: "127.0.0.1",
                port: 8765,
            },
        ),
        (
            "net:http://localhost:8080",
            Permission::Net {
                scheme: Scheme::Http,
                host: "localhost",
                port: 8080,
            },
        ),
        (
            "net:*.example.com",
            Permission::NetSubdomains("example.com"),
        ),
        ("secret:github-token", Permission::Secret("github-token")),
        (
            "exec:git",
            Permission::Exec {
                program: "git",
                subcommand: None,
            },
        ),
        (
            "exec:git:log",
            Permission::Exec {
                program: "git",
                subcommand: Some("log"),
            },
        ),
        ("host:acme:cli/auth@1", Permission::Host("acme:cli/auth@1")),
    ];
    for (input, expected) in cases {
        assert_eq!(Permission::parse(input), Ok(expected), "input: {input}");
    }
}

#[test]
fn parse_refuses_malformed_or_too_broad_permissions() {
    let cases = [
        ("", PermissionError::MissingKind),
        ("USER", PermissionError::MissingKind),
        ("env:", PermissionError::MissingValue),
        ("disk:/", PermissionError::UnknownKind),
        ("env:1ST", PermissionError::InvalidName),
        ("env:MY VAR", PermissionError::InvalidName),
        ("config:a b", PermissionError::InvalidName),
        ("host:acme cli", PermissionError::InvalidName),
        ("fs:$CWD", PermissionError::InvalidDir),
        ("fs:exec:/tmp", PermissionError::InvalidDir),
        ("fs:read:relative/path", PermissionError::InvalidDir),
        ("fs:read:/srv/../etc", PermissionError::InvalidDir),
        ("fs:read:$HOME/../root", PermissionError::InvalidDir),
        ("fs:read:/", PermissionError::NotGrantable),
        ("fs:write:$HOME", PermissionError::NotGrantable),
        ("fs:read:C:\\", PermissionError::NotGrantable),
        ("net:*", PermissionError::NotGrantable),
        ("net:*.com", PermissionError::NotGrantable),
        ("net:https://example.com", PermissionError::InvalidHost),
        ("net:exa_mple.com", PermissionError::InvalidHost),
        ("net:-bad.example.com", PermissionError::InvalidHost),
        ("net:a..b", PermissionError::InvalidHost),
        ("net:example.com:0", PermissionError::InvalidPort),
        ("net:example.com:65536", PermissionError::InvalidPort),
        ("net:example.com:http", PermissionError::InvalidPort),
        ("net:http://example.com", PermissionError::InvalidPort),
        ("exec:/bin/sh", PermissionError::InvalidProgram),
        ("exec:..\\sh", PermissionError::InvalidProgram),
        ("exec:-rf", PermissionError::InvalidProgram),
        ("exec:git:", PermissionError::InvalidProgram),
        ("exec:git:log:extra", PermissionError::InvalidProgram),
    ];
    for (input, expected) in cases {
        assert_eq!(Permission::parse(input), Err(expected), "input: {input}");
    }
}

#[test]
fn parse_refuses_input_longer_than_max_len() {
    let at_limit = format!("env:{}", "A".repeat(MAX_LEN - "env:".len()));
    assert!(Permission::parse(&at_limit).is_ok());

    let over_limit = format!("{at_limit}A");
    assert_eq!(
        Permission::parse(&over_limit),
        Err(PermissionError::TooLong {
            len: MAX_LEN + 1,
            max: MAX_LEN
        })
    );
}

#[test]
fn parse_refuses_host_label_longer_than_63_bytes() {
    let label_63 = format!("net:{}.example.com", "a".repeat(63));
    let label_64 = format!("net:{}.example.com", "a".repeat(64));
    assert!(Permission::parse(&label_63).is_ok());
    assert_eq!(
        Permission::parse(&label_64),
        Err(PermissionError::InvalidHost)
    );
}

#[test]
fn risk_matches_the_spec_table() {
    let cases = [
        ("env:USER", Risk::Low),
        ("config:theme", Risk::Low),
        ("fs:read:$CWD", Risk::Low),
        ("fs:read:/srv/data", Risk::Medium),
        ("fs:write:$CWD", Risk::Medium),
        ("net:api.example.com", Risk::Medium),
        ("net:http://localhost:8080", Risk::Medium),
        ("net:*.example.com", Risk::High),
        ("secret:token", Risk::Medium),
        ("exec:git:log", Risk::Medium),
        ("exec:git", Risk::High),
        ("host:acme:cli/auth@1", Risk::HostDefined),
    ];
    for (input, expected) in cases {
        assert_eq!(
            Permission::parse(input).map(Permission::risk),
            Ok(expected),
            "input: {input}"
        );
    }
}

#[test]
fn display_writes_a_canonical_form_that_parses_back_to_the_same_value() {
    let canonical = [
        "env:USER",
        "config:theme",
        "fs:read:$CWD",
        "fs:read:$HOME/projects",
        "fs:write:/tmp/build",
        "net:api.example.com",
        "net:api.example.com:8443",
        "net:http://localhost:8080",
        "net:*.example.com",
        "secret:token",
        "exec:git",
        "exec:git:log",
        "host:acme:cli/auth@1",
    ];
    for input in canonical {
        let parsed = Permission::parse(input);
        let written = parsed.map(|p| p.to_string());
        assert_eq!(written.as_deref(), Ok(input), "input: {input}");
    }
}

#[test]
fn display_omits_the_default_https_port() {
    let written = Permission::parse("net:example.com:443").map(|p| p.to_string());
    assert_eq!(written.as_deref(), Ok("net:example.com"));
}

#[test]
fn errors_display_a_message_for_every_variant() {
    let errors = [
        PermissionError::TooLong {
            len: 600,
            max: MAX_LEN,
        },
        PermissionError::MissingKind,
        PermissionError::UnknownKind,
        PermissionError::MissingValue,
        PermissionError::InvalidName,
        PermissionError::InvalidDir,
        PermissionError::NotGrantable,
        PermissionError::InvalidHost,
        PermissionError::InvalidPort,
        PermissionError::InvalidProgram,
    ];
    for error in errors {
        assert!(!error.to_string().is_empty(), "{error:?}");
    }
}
