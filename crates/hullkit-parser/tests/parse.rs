//! The parser against a command that uses every kind of flag and argument.

use hullkit_manifest::Command;
use hullkit_parser::{MAX_ARGV, Parsed, Source, Target, USAGE_EXIT_CODE, UsageError, Value, parse};
use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn command(
    edit: impl FnOnce(&mut serde_json::Value),
) -> Result<Command, Box<dyn std::error::Error>> {
    let mut command = json!({
        "id": "deploy",
        "summary": "Deploy",
        "json": true,
        "flags": [
            { "name": "env", "char": "e", "type": "enum", "summary": "Target", "options": ["staging", "prod"], "env": "ACME_ENV" },
            { "name": "force", "char": "f", "type": "boolean", "summary": "Skip checks", "allow-no": true, "env": "ACME_FORCE" },
            { "name": "verbose", "char": "v", "type": "boolean", "summary": "Talk more" },
            { "name": "port", "char": "p", "type": "integer", "summary": "Port", "default": 8080 },
            { "name": "ratio", "type": "float", "summary": "Ratio" },
            { "name": "timeout", "type": "duration", "summary": "Timeout", "default": 30000 },
            { "name": "tag", "char": "t", "type": "string", "summary": "Tags", "multiple": true },
            { "name": "endpoint", "type": "url", "summary": "Endpoint" },
            { "name": "out", "type": "path", "summary": "Output file" },
            { "name": "dry-run", "type": "boolean", "summary": "Plan only", "exclusive": ["force"] },
            { "name": "token", "type": "string", "summary": "Token", "depends-on": ["endpoint"] }
        ],
        "args": [
            { "name": "service", "type": "string", "required": true },
            { "name": "region", "type": "string", "default": "eu" },
            { "name": "extra", "type": "string", "multiple": true }
        ]
    });
    edit(&mut command);
    let manifest = json!({
        "schema": 1, "name": "deploy", "publisher": "acme", "version": "1.0.0",
        "description": "Deploy.", "api": "^0.1", "commands": [command]
    });
    let mut manifest = hullkit_manifest::parse_json(&manifest.to_string())?;
    Ok(manifest.commands.remove(0))
}

fn run(argv: &[&str]) -> Result<Parsed, UsageError> {
    run_env(argv, &[])
}

fn run_env(argv: &[&str], vars: &[(&str, &str)]) -> Result<Parsed, UsageError> {
    let command = command(|_| {}).map_err(|_| UsageError::JsonNotSupported)?;
    parse(&command, argv, |name| {
        vars.iter()
            .find(|(var, _)| *var == name)
            .map(|(_, value)| (*value).to_owned())
    })
}

fn values(parsed: &Parsed, name: &str) -> Option<(Vec<Value>, Source)> {
    parsed
        .flag(name)
        .map(|f| (f.values.clone(), f.source))
        .or_else(|| parsed.arg(name).map(|a| (a.values.clone(), a.source)))
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn flag(name: &str) -> Target {
    Target::Flag(name.to_owned())
}

#[test]
fn every_flag_syntax() -> TestResult {
    let cases: &[(&[&str], &str, Value)] = &[
        (&["svc", "--env", "prod"], "env", text("prod")),
        (&["svc", "--env=prod"], "env", text("prod")),
        (&["svc", "-e", "prod"], "env", text("prod")),
        (&["svc", "-e=prod"], "env", text("prod")),
        (&["svc", "-eprod"], "env", text("prod")),
        (&["--env", "prod", "svc"], "env", text("prod")),
        (&["svc", "--force"], "force", Value::Boolean(true)),
        (&["svc", "--no-force"], "force", Value::Boolean(false)),
        (&["svc", "-f"], "force", Value::Boolean(true)),
        (&["svc", "-vp", "9"], "port", Value::Integer(9)),
        (&["svc", "-vp9"], "port", Value::Integer(9)),
        (&["svc", "--port", "-5"], "port", Value::Integer(-5)),
        (&["svc", "--port=-5"], "port", Value::Integer(-5)),
        (&["svc", "--ratio", "-.5"], "ratio", Value::Float(-0.5)),
        (&["svc", "--ratio", "1e3"], "ratio", Value::Float(1000.0)),
        (
            &["svc", "--timeout", "1h30m"],
            "timeout",
            Value::DurationMs(5_400_000),
        ),
        (
            &["svc", "--timeout", "250ms"],
            "timeout",
            Value::DurationMs(250),
        ),
        (
            &["svc", "--timeout", "2d"],
            "timeout",
            Value::DurationMs(172_800_000),
        ),
        (
            &["svc", "--endpoint", "https://api.acme.dev/v1"],
            "endpoint",
            text("https://api.acme.dev/v1"),
        ),
        (&["svc", "--out", "-"], "out", text("-")),
        (&["svc", "--out", "./a b.txt"], "out", text("./a b.txt")),
        (&["svc", "-t="], "tag", text("")),
    ];
    for (argv, name, expected) in cases {
        let parsed = run(argv).map_err(|e| format!("{argv:?}: {e}"))?;
        assert_eq!(
            values(&parsed, name),
            Some((vec![expected.clone()], Source::CommandLine)),
            "{argv:?}"
        );
    }
    Ok(())
}

#[test]
fn combined_short_booleans() -> TestResult {
    let parsed = run(&["svc", "-fv"])?;
    assert_eq!(
        values(&parsed, "force").map(|v| v.0),
        Some(vec![Value::Boolean(true)])
    );
    assert_eq!(
        values(&parsed, "verbose").map(|v| v.0),
        Some(vec![Value::Boolean(true)])
    );
    Ok(())
}

#[test]
fn multiple_flags_keep_command_line_order() -> TestResult {
    let parsed = run(&["svc", "-t", "b", "--tag=a", "-tc"])?;
    assert_eq!(
        values(&parsed, "tag").map(|v| v.0),
        Some(vec![text("b"), text("a"), text("c")])
    );
    Ok(())
}

#[test]
fn defaults_and_absent_values() -> TestResult {
    let parsed = run(&["svc"])?;
    assert_eq!(
        values(&parsed, "port"),
        Some((vec![Value::Integer(8080)], Source::Default))
    );
    assert_eq!(
        values(&parsed, "timeout"),
        Some((vec![Value::DurationMs(30_000)], Source::Default))
    );
    assert_eq!(
        values(&parsed, "force"),
        Some((vec![Value::Boolean(false)], Source::Default))
    );
    assert_eq!(
        values(&parsed, "region"),
        Some((vec![text("eu")], Source::Default))
    );
    assert_eq!(values(&parsed, "env"), None);
    assert_eq!(values(&parsed, "extra"), None);
    assert!(!parsed.json && !parsed.help && parsed.rest.is_empty());
    let names: Vec<_> = parsed.flags.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["force", "verbose", "port", "timeout", "dry-run"]);
    Ok(())
}

#[test]
fn environment_fallbacks() -> TestResult {
    let parsed = run_env(&["svc"], &[("ACME_ENV", "staging"), ("ACME_FORCE", "YES")])?;
    assert_eq!(
        values(&parsed, "env"),
        Some((vec![text("staging")], Source::Env))
    );
    assert_eq!(
        values(&parsed, "force"),
        Some((vec![Value::Boolean(true)], Source::Env))
    );

    let parsed = run_env(&["svc", "-e", "prod"], &[("ACME_ENV", "staging")])?;
    assert_eq!(
        values(&parsed, "env"),
        Some((vec![text("prod")], Source::CommandLine))
    );

    let parsed = run_env(&["svc"], &[("ACME_ENV", "")])?;
    assert_eq!(values(&parsed, "env"), None);

    for (var, value) in [
        ("ACME_FORCE", "0"),
        ("ACME_FORCE", "off"),
        ("ACME_FORCE", "False"),
    ] {
        let parsed = run_env(&["svc"], &[(var, value)])?;
        assert_eq!(
            values(&parsed, "force"),
            Some((vec![Value::Boolean(false)], Source::Env))
        );
    }

    assert_eq!(
        run_env(&["svc"], &[("ACME_ENV", "dev")]),
        Err(UsageError::InvalidValue {
            target: flag("env"),
            value: "dev".into(),
            expected: "one of: staging, prod".into(),
            env: Some("ACME_ENV".into()),
        })
    );
    Ok(())
}

#[test]
fn arguments() -> TestResult {
    let parsed = run(&["api", "us", "a", "b", "--", "--c", "-d"])?;
    assert_eq!(
        values(&parsed, "service"),
        Some((vec![text("api")], Source::CommandLine))
    );
    assert_eq!(
        values(&parsed, "region"),
        Some((vec![text("us")], Source::CommandLine))
    );
    assert_eq!(
        values(&parsed, "extra").map(|v| v.0),
        Some(vec![text("a"), text("b"), text("--c"), text("-d")])
    );
    Ok(())
}

#[test]
fn help_and_json() -> TestResult {
    for argv in [
        &["--help"][..],
        &["-h"],
        &["svc", "--bogus", "-h"],
        &["--port", "x", "--help"],
    ] {
        assert!(run(argv)?.help, "{argv:?}");
    }
    assert!(!run(&["svc", "--", "--help"])?.help);
    assert!(run(&["svc", "--json"])?.json);

    let no_json = command(|c| c["json"] = json!(false))?;
    assert_eq!(
        parse(&no_json, &["svc", "--json"], |_| None),
        Err(UsageError::JsonNotSupported)
    );
    Ok(())
}

#[test]
fn non_strict_commands_keep_extra_words() -> TestResult {
    let loose = command(|c| {
        c["strict"] = json!(false);
        c["args"] = json!([{ "name": "service", "type": "string" }]);
    })?;
    let parsed = parse(&loose, &["a", "b", "-v", "c"], |_| None)?;
    assert_eq!(parsed.rest, ["b", "c"]);
    Ok(())
}

#[test]
#[expect(clippy::too_many_lines, reason = "one table of cases")]
fn usage_errors() {
    let cases: &[(&[&str], UsageError, &str)] = &[
        (
            &["svc", "--enviroment", "prod"],
            UsageError::UnknownFlag {
                flag: "--enviroment".into(),
                suggestion: None,
            },
            "unknown flag --enviroment",
        ),
        (
            &["svc", "--forse"],
            UsageError::UnknownFlag {
                flag: "--forse".into(),
                suggestion: Some("--force".into()),
            },
            "unknown flag --forse; did you mean --force?",
        ),
        (
            &["svc", "--no-forse"],
            UsageError::UnknownFlag {
                flag: "--no-forse".into(),
                suggestion: Some("--no-force".into()),
            },
            "unknown flag --no-forse; did you mean --no-force?",
        ),
        (
            &["svc", "--no-verbose"],
            UsageError::UnknownFlag {
                flag: "--no-verbose".into(),
                suggestion: Some("--verbose".into()),
            },
            "unknown flag --no-verbose; did you mean --verbose?",
        ),
        (
            &["svc", "-x"],
            UsageError::UnknownFlag {
                flag: "-x".into(),
                suggestion: None,
            },
            "unknown flag -x",
        ),
        (
            &["svc", "--env"],
            UsageError::MissingValue {
                target: flag("env"),
            },
            "--env needs a value; use --env=<value> if the value starts with `-`",
        ),
        (
            &["svc", "--env", "--force"],
            UsageError::MissingValue {
                target: flag("env"),
            },
            "--env needs a value; use --env=<value> if the value starts with `-`",
        ),
        (
            &["svc", "--force=yes"],
            UsageError::UnexpectedValue {
                target: flag("force"),
            },
            "--force does not take a value",
        ),
        (
            &["svc", "-f=1"],
            UsageError::UnexpectedValue {
                target: flag("force"),
            },
            "--force does not take a value",
        ),
        (
            &["svc", "--json=1"],
            UsageError::UnexpectedValue {
                target: flag("json"),
            },
            "--json does not take a value",
        ),
        (
            &["svc", "--port", "80x"],
            UsageError::InvalidValue {
                target: flag("port"),
                value: "80x".into(),
                expected: "a whole number".into(),
                env: None,
            },
            "invalid value `80x` for --port: expected a whole number",
        ),
        (
            &["svc", "--port", "9223372036854775808"],
            UsageError::InvalidValue {
                target: flag("port"),
                value: "9223372036854775808".into(),
                expected: "a whole number".into(),
                env: None,
            },
            "invalid value `9223372036854775808` for --port: expected a whole number",
        ),
        (
            &["svc", "--ratio", "NaN"],
            UsageError::InvalidValue {
                target: flag("ratio"),
                value: "NaN".into(),
                expected: "a number".into(),
                env: None,
            },
            "invalid value `NaN` for --ratio: expected a number",
        ),
        (
            &["svc", "--endpoint", "api.acme.dev"],
            UsageError::InvalidValue {
                target: flag("endpoint"),
                value: "api.acme.dev".into(),
                expected: "a URL such as https://example.com".into(),
                env: None,
            },
            "invalid value `api.acme.dev` for --endpoint: expected a URL such as https://example.com",
        ),
        (
            &["svc", "--out="],
            UsageError::InvalidValue {
                target: flag("out"),
                value: String::new(),
                expected: "a non-empty path".into(),
                env: None,
            },
            "invalid value `` for --out: expected a non-empty path",
        ),
        (
            &["svc", "-e", "dev"],
            UsageError::InvalidValue {
                target: flag("env"),
                value: "dev".into(),
                expected: "one of: staging, prod".into(),
                env: None,
            },
            "invalid value `dev` for --env: expected one of: staging, prod",
        ),
        (
            &["svc", "-v", "--verbose"],
            UsageError::Repeated {
                target: flag("verbose"),
            },
            "--verbose was given more than once",
        ),
        (
            &["svc", "--force", "--no-force"],
            UsageError::Repeated {
                target: flag("force"),
            },
            "--force was given more than once",
        ),
        (
            &["svc", "--json", "--json"],
            UsageError::Repeated {
                target: flag("json"),
            },
            "--json was given more than once",
        ),
        (
            &[],
            UsageError::Missing {
                target: Target::Arg("service".into()),
            },
            "missing required argument <service>",
        ),
        (
            &["svc", "--dry-run", "--force"],
            UsageError::Exclusive {
                flag: "force".into(),
                other: "dry-run".into(),
            },
            "--force cannot be used with --dry-run",
        ),
        (
            &["svc", "--token", "t"],
            UsageError::DependsOn {
                flag: "token".into(),
                needs: "endpoint".into(),
            },
            "--token requires --endpoint",
        ),
    ];
    for (argv, error, message) in cases {
        let result = run(argv);
        assert_eq!(result.as_ref().err(), Some(error), "{argv:?}");
        if let Err(actual) = result {
            assert_eq!(actual.to_string(), *message, "{argv:?}");
            assert_eq!(actual.exit_code(), USAGE_EXIT_CODE);
        }
    }
}

#[test]
fn extra_positionals_in_strict_commands() -> TestResult {
    let one = command(|c| c["args"] = json!([{ "name": "service", "type": "string" }]))?;
    assert_eq!(
        parse(&one, &["a", "b"], |_| None),
        Err(UsageError::UnexpectedArg { value: "b".into() })
    );
    assert_eq!(
        parse(&one, &["a", "--", "--port"], |_| None).map_err(|e| e.to_string()),
        Err("unexpected argument `--port`".to_owned())
    );
    Ok(())
}

#[test]
fn negated_booleans_do_not_count_as_given() -> TestResult {
    let parsed = run(&["svc", "--dry-run", "--no-force"])?;
    assert_eq!(
        values(&parsed, "force"),
        Some((vec![Value::Boolean(false)], Source::CommandLine))
    );
    assert!(run(&["svc", "--token", "t", "--endpoint", "https://x"]).is_ok());
    Ok(())
}

#[test]
fn environment_values_count_as_given() {
    assert_eq!(
        run_env(&["svc", "--dry-run"], &[("ACME_FORCE", "1")]),
        Err(UsageError::Exclusive {
            flag: "force".into(),
            other: "dry-run".into()
        })
    );
}

#[test]
fn required_flags() -> TestResult {
    let required = command(|c| c["flags"][0]["required"] = json!(true))?;
    assert_eq!(
        parse(&required, &["svc"], |_| None),
        Err(UsageError::Missing {
            target: flag("env")
        })
    );
    assert_eq!(
        parse(&required, &["svc"], |_| None).map_err(|e| e.to_string()),
        Err("missing required flag --env".to_owned())
    );
    let parsed = parse(&required, &["svc"], |name| {
        (name == "ACME_ENV").then(|| "prod".to_owned())
    })?;
    assert_eq!(
        values(&parsed, "env"),
        Some((vec![text("prod")], Source::Env))
    );
    Ok(())
}

#[test]
fn negative_numbers_versus_digit_flags() -> TestResult {
    let numeric = command(|c| {
        c["flags"] = json!([{ "name": "one", "char": "1", "type": "boolean", "summary": "One" }]);
        c["args"] = json!([{ "name": "n", "type": "integer" }]);
    })?;
    let parsed = parse(&numeric, &["-1"], |_| None)?;
    assert_eq!(
        values(&parsed, "one").map(|v| v.0),
        Some(vec![Value::Boolean(true)])
    );
    assert_eq!(values(&parsed, "n"), None);
    let parsed = parse(&numeric, &["-2"], |_| None)?;
    assert_eq!(
        values(&parsed, "n").map(|v| v.0),
        Some(vec![Value::Integer(-2)])
    );
    Ok(())
}

#[test]
fn durations() {
    let good = [
        ("0s", 0),
        ("1ms", 1),
        ("1m1s", 61_000),
        ("90m", 5_400_000),
        ("1d1h", 90_000_000),
    ];
    for (input, ms) in good {
        let parsed = run(&["svc", "--timeout", input]);
        assert_eq!(
            parsed.ok().and_then(|p| values(&p, "timeout")).map(|v| v.0),
            Some(vec![Value::DurationMs(ms)]),
            "{input}"
        );
    }
    for bad in [
        "",
        "5",
        "s",
        "1x",
        "1h30",
        "1.5s",
        "-1s",
        "99999999999999999999d",
        "213503982335d",
    ] {
        assert!(
            matches!(
                run(&["svc", "--timeout", bad]),
                Err(UsageError::InvalidValue { .. } | UsageError::MissingValue { .. })
            ),
            "{bad}"
        );
    }
}

#[test]
fn hidden_flags_are_not_suggested() -> TestResult {
    let hidden = command(|c| c["flags"][1]["hidden"] = json!(true))?;
    assert_eq!(
        parse(&hidden, &["svc", "--forse"], |_| None),
        Err(UsageError::UnknownFlag {
            flag: "--forse".into(),
            suggestion: None
        })
    );
    Ok(())
}

#[test]
fn length_limits() -> TestResult {
    let command = command(|_| {})?;
    let many = vec!["x"; MAX_ARGV + 1];
    assert!(matches!(
        parse(&command, &many, |_| None),
        Err(UsageError::TooLong { .. })
    ));
    let long = "x".repeat(hullkit_parser::MAX_ARGV_BYTES + 1);
    assert!(matches!(
        parse(&command, &[long], |_| None),
        Err(UsageError::TooLong { .. })
    ));
    Ok(())
}

#[test]
fn unicode_values() -> TestResult {
    let unicode = command(|c| {
        c["flags"] = json!([{ "name": "name", "char": "n", "type": "string", "summary": "Name" }]);
    })?;
    let parsed = parse(&unicode, &["svc", "-nZoë"], |_| None)?;
    assert_eq!(
        values(&parsed, "name").map(|v| v.0),
        Some(vec![text("Zoë")])
    );
    Ok(())
}

/// Every sequence of up to three words from a pool of awkward ones parses or fails cleanly.
#[test]
fn never_panics() -> TestResult {
    let command = command(|_| {})?;
    let pool = [
        "",
        "-",
        "--",
        "---",
        "-=",
        "--=",
        "-e",
        "-e=",
        "--env",
        "--env=",
        "prod",
        "-fv",
        "-vf=",
        "-pe",
        "--no-",
        "--no-force=",
        "-1",
        "-.",
        "-.5",
        "--json",
        "-h=",
        "--timeout",
        "1h",
        "é",
        "-é",
        "--é",
        "svc",
    ];
    let mut checked = 0_usize;
    for a in pool {
        for b in pool {
            for c in pool {
                let _ = parse(&command, &[a, b, c], |_| Some("x".to_owned()));
                checked += 1;
            }
        }
    }
    assert_eq!(checked, pool.len().pow(3));
    Ok(())
}
