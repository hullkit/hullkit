//! The host conformance fixture. Each command exercises one part of the contract and prints the
//! results as plain lines, which the suite compares with expected output.

use hullkit_sdk::bindings::hullkit::plugin::{config, host, log, output, process, prompt, secrets};
use hullkit_sdk::prelude::*;

const VALUES: &[Flag] = &[
    Flag::boolean("bool", "A boolean").short('b'),
    Flag::string("text", "Text"),
    Flag::integer("int", "An integer"),
    Flag::new("float", ValueType::Float, "A float"),
    Flag::new("dur", ValueType::Duration, "A duration"),
    Flag::one_of("pick", "An option", &["a", "b"]),
    Flag::new("file", ValueType::Path, "A path"),
    Flag::new("link", ValueType::Url, "A URL"),
    Flag::string("many", "Repeated").multiple(),
    Flag::string("fallback", "From the environment").env("CONFORMANCE_FALLBACK"),
    Flag::integer("dflt", "Has a default").default(DefaultValue::Int(7)),
];

const MANIFEST: Manifest = Manifest {
    commands: &[
        Command::new("values", "Echo parsed flags and arguments")
            .flags(VALUES)
            .args(&[Arg::string("first").required(), Arg::string("rest").multiple()]),
        Command::new("context", "Echo the invocation context").json(),
        Command::new("output", "Call every output function"),
        Command::new("json", "Set a JSON result").json(),
        Command::new("prompts", "Call every prompt function"),
        Command::new("log", "Log at every level"),
        Command::new("config", "Call every config function"),
        Command::new("secrets", "Call every secrets function"),
        Command::new("process", "Call process.run"),
        Command::new("info", "Call host.info"),
        Command::new("wasi", "Use WASI streams, environment, files, clocks and random"),
        Command::new("fail", "Return a structured error"),
        Command::new("state", "Show state carried from the prerun hook"),
        Command::new("topic:nested", "A command in a topic").aliases(&["nested"]),
    ],
    hooks: &[
        Hook { event: "init", commands: &[] },
        Hook { event: "prerun", commands: &["state"] },
        Hook { event: "postrun", commands: &["state"] },
        Hook { event: "finally", commands: &["state", "fail"] },
        Hook { event: "command-not-found", commands: &[] },
    ],
    permissions: &[
        Permission { permission: "env:CONFORMANCE_GRANTED", reason: "WASI environment check", optional: false },
        Permission { permission: "config:region", reason: "CLI setting check", optional: false },
        Permission { permission: "secret:token", reason: "Keychain check", optional: false },
        Permission { permission: "exec:git:version", reason: "Process check", optional: false },
        Permission { permission: "exec:hullkit-conformance-missing", reason: "Process check", optional: false },
        Permission { permission: "fs:read:$CWD", reason: "File check", optional: false },
    ],
    ..Manifest::new("hullkit", "conformance", env!("CARGO_PKG_VERSION"), "The host conformance fixture.")
};

static PRERUN_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn show(value: &Value) -> String {
    match value {
        Value::Boolean(b) => format!("bool:{b}"),
        Value::Text(t) => format!("text:{t}"),
        Value::Integer(i) => format!("int:{i}"),
        Value::Float(f) => format!("float:{f}"),
        Value::DurationMs(ms) => format!("ms:{ms}"),
    }
}

fn line(text: impl AsRef<str>) {
    println(text.as_ref());
}

struct Conformance;

impl Plugin for Conformance {
    #[allow(clippy::too_many_lines, reason = "one arm per contract area")]
    fn run(invocation: Invocation) -> Result<(), PluginError> {
        match invocation.command.as_str() {
            "values" => {
                for flag in &invocation.flags {
                    let values: Vec<String> = flag.values.iter().map(show).collect();
                    line(format!("flag {}={}", flag.name, values.join(",")));
                }
                for arg in &invocation.args {
                    let values: Vec<String> = arg.values.iter().map(show).collect();
                    line(format!("arg {}={}", arg.name, values.join(",")));
                }
                line(format!("argv={}", invocation.argv.join(" ")));
            }
            "context" => {
                let c = &invocation.context;
                line(format!(
                    "bin={} version={} separator={:?} interactive={} color={} json={} cwd-set={}",
                    c.bin, c.cli_version, c.topic_separator, c.interactive, c.color, c.json, !c.cwd.is_empty()
                ));
            }
            "output" => {
                output::write(output::Channel::Stdout, "to stdout\n");
                output::write(output::Channel::Stderr, "to stderr\n");
                let style = output::Style { bold: true, dim: false, italic: false, underline: true, color: Some(output::Color::Green) };
                output::write_styled(output::Channel::Stdout, "styled", style);
                output::write(output::Channel::Stdout, "\n");
                output::table(&["a".into(), "bb".into()], &[vec!["1".into(), "2".into()], vec!["333".into()]]);
                let spinner = output::Spinner::new("working");
                spinner.set_message("still working");
                spinner.finish(Some("spun"));
                drop(spinner);
                line(format!("bad json: {}", output::set_json_result("{").is_err()));
            }
            "json" => {
                line("text is hidden with --json");
                output::set_json_result(r#"{"ok":true,"n":1}"#).map_err(error)?;
            }
            "prompts" => {
                // Print the error's name only: its Debug form includes the WIT doc comment.
                let name = |e: prompt::PromptError| e.name();
                line(format!("text={:?}", prompt::text("Name?", Some("x")).map_err(name)));
                line(format!("password={:?}", prompt::password("Secret?").map_err(name)));
                line(format!("confirm={:?}", prompt::confirm("Sure?", true).map_err(name)));
                line(format!("select={:?}", prompt::select("Pick", &["a".into()], None).map_err(name)));
            }
            "log" => {
                for (level, name) in [
                    (log::Level::Trace, "trace"),
                    (log::Level::Debug, "debug"),
                    (log::Level::Info, "info"),
                    (log::Level::Warn, "warn"),
                    (log::Level::Error, "error"),
                ] {
                    log::log(level, &format!("{name} message"));
                }
            }
            "config" => {
                line(format!("get-missing={:?}", config::get("color")));
                line(format!("set={:?}", config::set("color", "blue")));
                line(format!("get={:?}", config::get("color")));
                line(format!("delete={:?}", config::delete("color")));
                line(format!("get-deleted={:?}", config::get("color")));
                line(format!("invalid-key={:?}", config::set("no spaces", "x")));
                line(format!("cli-granted={:?}", config::cli_value("region")));
                line(format!("cli-denied={:?}", config::cli_value("secret-setting")));
            }
            "secrets" => {
                line(format!("get={:?}", secrets::get("token")));
                line(format!("set={:?}", secrets::set("token", "v")));
                line(format!("delete={:?}", secrets::delete("token")));
                line(format!("denied={:?}", secrets::get("other")));
            }
            "process" => {
                let run = |program: &str, args: &[&str]| {
                    process::run(&process::Command {
                        program: program.into(),
                        args: args.iter().map(|a| (*a).to_owned()).collect(),
                        stdin: None,
                    })
                };
                match run("git", &["version"]) {
                    Ok(done) => line(format!(
                        "granted: status={:?} stdout-starts-with-git={}",
                        done.status,
                        done.stdout.starts_with(b"git version")
                    )),
                    Err(e) => line(format!("granted: {e:?}")),
                }
                line(format!("other-subcommand: {:?}", run("git", &["status"]).err()));
                line(format!("ungranted: {:?}", run("sh", &["-c", "true"]).err()));
                line(format!("missing: {:?}", run("hullkit-conformance-missing", &[]).err()));
                line(format!("path: {:?}", run("/bin/git", &["version"]).err()));
            }
            "info" => {
                let info = host::info();
                line(format!(
                    "cli={} version={} contract={} os={} arch={}",
                    info.cli_name, info.cli_version, info.contract_version, info.os, info.arch
                ));
            }
            "wasi" => {
                println!("wasi stdout");
                eprintln!("wasi stderr");
                line(format!("env-granted={:?}", std::env::var("CONFORMANCE_GRANTED").ok()));
                line(format!("env-ungranted={:?}", std::env::var("CONFORMANCE_UNGRANTED").ok()));
                let read = std::fs::read_to_string("conformance-input.txt");
                line(format!("read-cwd={:?}", read.map_err(|e| e.kind().to_string())));
                line(format!("write-cwd-denied={}", std::fs::write("conformance-written.txt", "x").is_err()));
                line(format!("private-data={:?}", std::fs::write("/hullkit/data/x", "kept").map_err(|e| e.to_string())));
                line(format!("private-cache={:?}", std::fs::write("/hullkit/cache/x", "kept").map_err(|e| e.to_string())));
                let start = std::time::Instant::now();
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() > 1_700_000_000);
                line(format!("clocks={:?} monotonic={}", now, start.elapsed().as_secs() < 60));
                // Hasher seeds come from wasi:random; two independent seeds differ.
                let a = std::collections::hash_map::RandomState::new().build_hasher_value();
                let b = std::collections::hash_map::RandomState::new().build_hasher_value();
                line(format!("random-seeds-differ={}", a != b));
            }
            "fail" => {
                return Err(PluginError {
                    message: "conformance failure".into(),
                    code: "conformance".into(),
                    exit_code: 42,
                    suggestions: vec!["first".into(), "second".into()],
                });
            }
            "state" => line(format!("prerun-seen={}", PRERUN_SEEN.load(std::sync::atomic::Ordering::SeqCst))),
            "topic:nested" => line("nested ran"),
            other => return Err(error(format!("unknown command {other}"))),
        }
        Ok(())
    }

    fn on_event(event: Event) -> Result<Outcome, HookFailure> {
        match event {
            Event::Init(argv) => eprintln(&format!("hook init argv={}", argv.join(" "))),
            Event::Prerun(e) => {
                PRERUN_SEEN.store(true, std::sync::atomic::Ordering::SeqCst);
                eprintln(&format!("hook prerun command={} flags={} args={}", e.command, e.flags.len(), e.args.len()));
            }
            Event::Postrun(e) => eprintln(&format!("hook postrun command={} json={:?}", e.command, e.json_result)),
            Event::Finally(e) => eprintln(&format!(
                "hook finally command={:?} failure={:?}",
                e.command,
                e.failure.map(|f| f.code)
            )),
            Event::CommandNotFound(e) => {
                eprintln(&format!("hook command-not-found attempted={}", e.attempted));
                if e.attempted == "handled-by-hook" {
                    return Ok(Outcome::Handled(9));
                }
            }
            Event::Update(_) | Event::Custom(_) => {}
        }
        Ok(Outcome::Proceed)
    }
}

trait BuildHasherValue {
    fn build_hasher_value(&self) -> u64;
}

impl BuildHasherValue for std::collections::hash_map::RandomState {
    fn build_hasher_value(&self) -> u64 {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = self.build_hasher();
        hasher.write_u8(1);
        hasher.finish()
    }
}

hullkit_sdk::export_plugin!(Conformance, MANIFEST);
