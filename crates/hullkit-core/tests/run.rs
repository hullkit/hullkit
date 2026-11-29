//! Running commands end to end with a real plugin.

mod support;

use hullkit_core::{CoreError, CorePlugin, TopicSeparator};
use serde_json::json;
use support::{Cli, TestResult, config, main_manifest, manifest, plugin};

fn installed(
    extra_env: &[(&str, &str)],
) -> Result<(Cli, hullkit_core::Host), Box<dyn std::error::Error>> {
    let cli = Cli::new(extra_env)?;
    let mut host = cli.host(config())?;
    host.install(&plugin(&main_manifest())?, vec!["config:region".into()])?;
    Ok((cli, host))
}

#[test]
fn runs_commands() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    assert_eq!(
        cli.run(&mut host, "hello Ada --loud"),
        (0, "hello Ada from acme\n".into(), String::new())
    );
    assert_eq!(
        cli.run(&mut host, "greet formal"),
        (0, "good day\n".into(), String::new())
    );
    assert_eq!(cli.run(&mut host, "greet:formal").1, "good day\n");
    Ok(())
}

#[test]
fn colon_separated_cli() -> TestResult {
    let cli = Cli::new(&[])?;
    let mut config = config();
    config.topic_separator = TopicSeparator::Colon;
    let mut host = cli.host(config)?;
    host.install(&plugin(&main_manifest())?, Vec::new())?;
    assert_eq!(cli.run(&mut host, "greet:formal").1, "good day\n");
    // Colon-separated CLIs do not join words with spaces.
    assert_eq!(cli.run(&mut host, "greet formal").0, 127);
    Ok(())
}

#[test]
fn help_never_needs_the_plugin() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    let (code, root, _) = cli.run(&mut host, "");
    assert_eq!(code, 0);
    assert!(
        root.starts_with("The Acme command line.\n")
            && root.contains("  hello ")
            && root.contains("TOPICS"),
        "{root}"
    );
    let (_, command, _) = cli.run(&mut host, "hello --help");
    assert!(command.contains("$ acme hello [NAME] [FLAGS]"), "{command}");
    assert_eq!(cli.run(&mut host, "help hello").1, command);
    assert_eq!(cli.run(&mut host, "hello -h").1, command);
    let (_, topic, _) = cli.run(&mut host, "greet");
    assert!(
        topic.contains("$ acme greet COMMAND") && topic.contains("greet formal"),
        "{topic}"
    );
    assert_eq!(cli.run(&mut host, "help greet").1, topic);
    let (_, json, _) = cli.run(&mut host, "help --json");
    let json: serde_json::Value = serde_json::from_str(&json)?;
    assert_eq!(json["bin"], "acme");
    assert_eq!(
        cli.run(&mut host, "--version").1,
        format!(
            "acme/2.1.0 {}-{}\n",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    );

    // Help works even when the plugin file is gone, because it reads only manifests.
    for entry in walk(&host.dirs().data) {
        if entry.extension().is_some_and(|e| e == "wasm") {
            std::fs::remove_file(entry)?;
        }
    }
    assert_eq!(cli.run(&mut host, "help hello").1, command);
    Ok(())
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

#[test]
fn usage_errors_exit_2_before_the_plugin_loads() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    let (code, stdout, stderr) = cli.run(&mut host, "hello --lowd");
    assert_eq!(code, 2);
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "Error: unknown flag --lowd; did you mean --loud?\nSee `acme hello --help`.\n"
    );
    assert_eq!(cli.run(&mut host, "hello a b").0, 2);
    Ok(())
}

#[test]
fn unknown_commands_exit_127_with_a_suggestion() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    let (code, _, stderr) = cli.run(&mut host, "helo");
    assert_eq!(code, 127);
    assert_eq!(
        stderr,
        "Error: command `helo` not found.\nDid you mean `acme hello`?\nRun `acme --help` to see every command.\n"
    );
    Ok(())
}

#[test]
fn plugin_failures_map_to_exit_codes() -> TestResult {
    let (cli, mut host) = installed(&[("ACME_PLUGIN_TIMEOUT_MS", "200")])?;
    assert_eq!(
        cli.run(&mut host, "fail"),
        (
            3,
            String::new(),
            "Error: it broke\nTry this: try again\n".into()
        )
    );
    let (code, _, stderr) = cli.run(&mut host, "trap");
    assert_eq!(code, 126);
    assert!(stderr.starts_with("Error: the plugin crashed"), "{stderr}");
    let (code, _, stderr) = cli.run(&mut host, "spin");
    assert_eq!(code, 124);
    assert_eq!(
        stderr,
        "Error: the plugin ran longer than its 200 ms time limit\n"
    );
    Ok(())
}

#[test]
fn json_mode_prints_only_the_result() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    let (code, stdout, stderr) = cli.run(&mut host, "json --json");
    assert_eq!(code, 0);
    assert_eq!(stdout, "{\"ok\":true}\n");
    assert_eq!(stderr, "stderr still shows\n");
    let (_, stdout, _) = cli.run(&mut host, "json");
    assert!(stdout.starts_with("hidden in json mode\n"), "{stdout}");
    Ok(())
}

#[test]
fn hooks_share_the_command_instance() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    // The prerun hook counts once, then the command counts again in the same instance.
    assert_eq!(cli.run(&mut host, "count").1, "count=2\n");
    let (code, _, stderr) = cli.run(&mut host, "blocked");
    assert_eq!(code, 1);
    assert_eq!(stderr, "Error: blocked by policy\nTry this: try again\n");
    Ok(())
}

#[test]
fn hook_plugins_and_not_found_handlers() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    let mut hooks = manifest("hooks", &json!([{ "id": "hooked", "summary": "Unused" }]));
    hooks["hooks"] = json!([{ "event": "init" }, { "event": "command-not-found" }]);
    host.install(&plugin(&hooks)?, Vec::new())?;
    let (code, stdout, _) = cli.run(&mut host, "hello Bo");
    assert_eq!(code, 0);
    assert_eq!(stdout, "init [\"hello\", \"Bo\"]\nhello Bo from acme\n");
    let (code, stdout, _) = cli.run(&mut host, "nothing-here");
    assert_eq!(code, 3);
    assert_eq!(stdout, "init [\"nothing-here\"]\nhandled nothing-here\n");
    Ok(())
}

#[test]
fn deprecated_commands_warn() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    let (_, _, stderr) = cli.run(&mut host, "old");
    assert!(
        stderr.starts_with("Warning: `old` is deprecated. Use `hello` instead.\n"),
        "{stderr}"
    );
    Ok(())
}

#[test]
fn cli_settings_need_a_grant() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    std::fs::create_dir_all(&host.dirs().config)?;
    std::fs::write(host.dirs().settings(), r#"{"region":"eu","token":"x"}"#)?;
    let (_, stdout, _) = cli.run(&mut host, "config");
    assert!(
        stdout.contains("Ok(Some(\"eu\"))\nErr(ConfigError::Denied(\"config:token\"))"),
        "{stdout}"
    );
    Ok(())
}

#[test]
fn debug_prints_phase_timings() -> TestResult {
    let (cli, mut host) = installed(&[("ACME_DEBUG", "1")])?;
    let (_, _, stderr) = cli.run(&mut host, "hello");
    for phase in ["route", "parse", "run", "postrun and finally hooks"] {
        assert!(stderr.contains(&format!("debug: {phase} ")), "{stderr}");
    }
    Ok(())
}

#[test]
fn installs_are_checked_and_persisted() -> TestResult {
    let (cli, mut host) = installed(&[])?;
    let taken = manifest("other", &json!([{ "id": "hello", "summary": "Mine" }]));
    let error = host
        .install(&plugin(&taken)?, Vec::new())
        .err()
        .ok_or("collision expected")?;
    assert_eq!(
        error.to_string(),
        "the command `hello` is already provided by acme/fixture"
    );

    let alias = manifest(
        "other",
        &json!([{ "id": "hi", "summary": "Mine", "aliases": ["help"] }]),
    );
    let error = host
        .install(&plugin(&alias)?, Vec::new())
        .err()
        .ok_or("built-in expected")?;
    assert!(
        matches!(error, CoreError::CommandTaken { ref owner, .. } if owner == "the CLI"),
        "{error}"
    );

    let error = host
        .install(&plugin(&main_manifest())?, vec!["exec:sh".into()])
        .err()
        .ok_or("grant expected")?;
    assert_eq!(
        error.to_string(),
        "cannot grant `exec:sh`: the plugin does not request it"
    );

    // A new host reads the same registry.
    let mut again = cli.host(config())?;
    assert_eq!(again.registry().plugins.len(), 1);
    assert_eq!(cli.run(&mut again, "hello").0, 0);

    // Upgrading replaces the plugin; uninstalling removes its commands.
    let mut upgraded = main_manifest();
    upgraded["version"] = json!("1.1.0");
    host.install(&plugin(&upgraded)?, Vec::new())?;
    assert_eq!(host.registry().plugins.len(), 1);
    assert_eq!(host.registry().plugins[0].manifest.version, "1.1.0");
    host.uninstall("acme/fixture")?;
    assert_eq!(cli.run(&mut host, "hello").0, 127);
    assert!(matches!(
        host.uninstall("acme/fixture"),
        Err(CoreError::NotInstalled(_))
    ));
    Ok(())
}

#[test]
fn core_plugins_come_first() -> TestResult {
    let cli = Cli::new(&[])?;
    let mut config = config();
    config.core_plugins.push(CorePlugin {
        wasm: plugin(&main_manifest())?.into(),
        grants: Vec::new(),
    });
    let mut host = cli.host(config)?;
    assert_eq!(cli.run(&mut host, "hello Core").1, "hello Core from acme\n");
    let user = manifest("user", &json!([{ "id": "hello", "summary": "Mine" }]));
    let error = host
        .install(&plugin(&user)?, Vec::new())
        .err()
        .ok_or("core collision expected")?;
    assert_eq!(
        error.to_string(),
        "the command `hello` is already provided by acme/fixture"
    );
    let error = host
        .install(&plugin(&main_manifest())?, Vec::new())
        .err()
        .ok_or("core name expected")?;
    assert!(matches!(error, CoreError::CommandTaken { .. }), "{error}");
    Ok(())
}

#[test]
fn json_mode_holds_when_an_init_hook_started_the_plugin() -> TestResult {
    // The init hook starts the plugin's session before flags are parsed; --json must still
    // apply to the command that runs in that session.
    let cli = Cli::new(&[])?;
    let mut host = cli.host(config())?;
    let mut both = manifest(
        "both",
        &json!([{ "id": "json", "summary": "Set a JSON result", "json": true }]),
    );
    both["hooks"] = json!([{ "event": "init" }]);
    host.install(&plugin(&both)?, Vec::new())?;
    let (code, stdout, _) = cli.run(&mut host, "json --json");
    assert_eq!(code, 0);
    assert!(!stdout.contains("hidden in json mode"), "{stdout}");
    assert!(stdout.ends_with("{\"ok\":true}\n"), "{stdout}");
    Ok(())
}
