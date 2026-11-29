//! An example plugin: greets people and keeps a count in its private config store.

use hullkit_sdk::bindings::hullkit::plugin::config;
use hullkit_sdk::prelude::*;

const MANIFEST: Manifest = Manifest {
    license: Some("MIT"),
    commands: &[
        Command::new("hello", "Say hello")
            .description("Greets someone. With --loud, shouts.")
            .args(&[Arg::string("name").summary("Who to greet")])
            .flags(&[
                Flag::boolean("loud", "Shout the greeting").short('l'),
                Flag::integer("times", "How many times to greet").short('n').default(DefaultValue::Int(1)),
            ])
            .examples(&[Example { command: "{bin} {command} Ada --loud", description: Some("Shout at Ada") }]),
        Command::new("hello:count", "Show how many greetings were given").json(),
    ],
    topics: &[Topic { name: "hello", description: "Greetings" }],
    ..Manifest::new("examples", "hello", env!("CARGO_PKG_VERSION"), "Says hello. An example Hullkit plugin.")
};

struct Hello;

impl Plugin for Hello {
    fn run(invocation: Invocation) -> Result<(), PluginError> {
        match invocation.command.as_str() {
            "hello" => {
                let name = invocation.arg_text("name").unwrap_or("world");
                let times = invocation.flag_integer("times").unwrap_or(1);
                if times < 1 {
                    return Err(PluginError {
                        suggestions: vec!["Use --times 1 or more.".to_owned()],
                        exit_code: 2,
                        ..error("--times must be at least 1")
                    });
                }
                let greeting = format!("Hello, {name}!");
                let greeting = if invocation.flag_bool("loud") { greeting.to_uppercase() } else { greeting };
                for _ in 0..times {
                    println(&greeting);
                }
                let count = greetings()? + u64::try_from(times).unwrap_or(0);
                config::set("greetings", &count.to_string()).map_err(|e| error(format!("{e:?}")))?;
                Ok(())
            }
            "hello:count" => {
                let count = greetings()?;
                println(&format!("{count} greetings so far"));
                let json = format!("{{\"greetings\":{count}}}");
                hullkit_sdk::bindings::hullkit::plugin::output::set_json_result(&json).map_err(error)
            }
            other => Err(error(format!("unknown command {other}"))),
        }
    }
}

fn greetings() -> Result<u64, PluginError> {
    let stored = config::get("greetings").map_err(|e| error(format!("{e:?}")))?;
    Ok(stored.and_then(|s| s.parse().ok()).unwrap_or(0))
}

hullkit_sdk::export_plugin!(Hello, MANIFEST);
