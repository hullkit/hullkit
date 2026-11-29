//! A test plugin. The command id picks a behavior; see `run`.

wit_bindgen::generate!({ path: "../../../../hullkit-wit/wit", world: "plugin" });

use exports::hullkit::plugin::commands::Guest as Commands;
use exports::hullkit::plugin::hooks::{Event, Guest as Hooks, HookFailure, Outcome};
use hullkit::plugin::types::{Invocation, PluginError, Value};
use hullkit::plugin::{config, host, log, output, process, prompt, secrets};

struct Plugin;

/// Counts calls in this instance, to show state carries across calls in one session.
static CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn arg(invocation: &Invocation, index: usize) -> String {
    invocation.argv.get(index).cloned().unwrap_or_default()
}

fn out(text: &str) {
    output::write(output::Channel::Stdout, text);
}

fn error(message: impl Into<String>, code: &str, exit: u8) -> PluginError {
    PluginError {
        message: message.into(),
        code: code.into(),
        exit_code: exit,
        suggestions: vec!["try again".into()],
    }
}

impl Commands for Plugin {
    fn run(invocation: Invocation) -> Result<(), PluginError> {
        match invocation.command.as_str() {
            "hello" => {
                let name = invocation
                    .args
                    .iter()
                    .find(|a| a.name == "name")
                    .and_then(|a| a.values.first())
                    .map_or("world".to_owned(), |v| match v {
                        Value::Text(t) => t.clone(),
                        other => format!("{other:?}"),
                    });
                out(&format!("hello {name} from {}\n", invocation.context.bin));
            }
            "greet:formal" => out("good day\n"),
            "context" => out(&format!("{:?}\n", invocation.context)),
            "wasi-print" => {
                println!("to wasi stdout");
                eprintln!("to wasi stderr");
            }
            "env" => out(&format!("{:?}\n", std::env::var(arg(&invocation, 0)).ok())),
            "read" => match std::fs::read_to_string(arg(&invocation, 0)) {
                Ok(text) => out(&text),
                Err(e) => out(&format!("error: {}\n", e.kind())),
            },
            "write" => match std::fs::write(arg(&invocation, 0), arg(&invocation, 1)) {
                Ok(()) => out("written\n"),
                Err(e) => out(&format!("error: {}\n", e.kind())),
            },
            "private" => {
                std::fs::write("/hullkit/data/note.txt", "kept").map_err(|e| error(e.to_string(), "io", 1))?;
                std::fs::write("/hullkit/cache/tmp.txt", "cached").map_err(|e| error(e.to_string(), "io", 1))?;
                out(&std::fs::read_to_string("/hullkit/data/note.txt").unwrap_or_default());
            }
            "spin" => {
                let mut n: u64 = 0;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            "alloc" => {
                let mut chunks = Vec::new();
                loop {
                    chunks.push(std::hint::black_box(vec![1_u8; 16 * 1024 * 1024]));
                }
            }
            "exec" => {
                let result = process::run(&process::Command {
                    program: arg(&invocation, 0),
                    args: invocation.argv.iter().skip(1).cloned().collect(),
                    stdin: Some(b"from stdin".to_vec()),
                });
                match result {
                    Ok(done) => out(&format!(
                        "status={:?} stdout={:?}\n",
                        done.status,
                        String::from_utf8_lossy(&done.stdout)
                    )),
                    Err(e) => out(&format!("{e:?}\n")),
                }
            }
            "config" => {
                out(&format!("{:?}\n", config::set("color", "blue")));
                out(&format!("{:?}\n", config::get("color")));
                out(&format!("{:?}\n", config::get("missing")));
                out(&format!("{:?}\n", config::set("bad key", "x")));
                out(&format!("{:?}\n", config::delete("color")));
                out(&format!("{:?}\n", config::get("color")));
                out(&format!("{:?}\n", config::cli_value("region")));
                out(&format!("{:?}\n", config::cli_value("token")));
                out(&format!("{:?}\n", config::set("big", &"x".repeat(2 * 1024 * 1024))));
            }
            "secret" => {
                out(&format!("{:?}\n", secrets::get("api-token")));
                out(&format!("{:?}\n", secrets::set("api-token", "s3cret")));
                out(&format!("{:?}\n", secrets::get("api-token")));
                out(&format!("{:?}\n", secrets::get("other")));
            }
            "json" => {
                out("hidden in json mode\n");
                output::write(output::Channel::Stderr, "stderr still shows\n");
                out(&format!("{:?}\n", output::set_json_result("not json")));
                output::set_json_result(r#"{"ok":true}"#).map_err(|e| error(e, "json", 1))?;
            }
            "styled" => {
                let style = output::Style {
                    bold: true,
                    dim: false,
                    italic: false,
                    underline: false,
                    color: Some(output::Color::Red),
                };
                output::write_styled(output::Channel::Stdout, "alert", style);
                out("\n");
            }
            "table" => output::table(
                &["name".into(), "status".into()],
                &[vec!["api".into(), "healthy".into()], vec!["worker".into()]],
            ),
            "spinner" => {
                let spinner = output::Spinner::new("working");
                spinner.set_message("still working");
                spinner.finish(Some("done"));
            }
            "log" => {
                log::log(log::Level::Debug, "debug detail");
                log::log(log::Level::Warn, "careful");
            }
            "prompt" => out(&format!("{:?}\n", prompt::confirm("Proceed?", false))),
            "info" => {
                let info = host::info();
                out(&format!("{} {} {}\n", info.cli_name, info.cli_version, info.contract_version));
            }
            "http-get" => out(&format!("{}\n", describe(http_get(&arg(&invocation, 0))))),
            "http-follow" => {
                let first = http_get(&arg(&invocation, 0));
                let next = match &first {
                    Ok((status, Some(location), _)) if (300..400).contains(status) => http_get(location),
                    _ => first,
                };
                out(&format!("{}\n", describe(next)));
            }
            "count" => {
                let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                println!("count={n}");
            }
            "fail" => return Err(error("it broke", "broken", 3)),
            "trap" => panic!("plugin panicked"),
            other => return Err(error(format!("unknown command {other}"), "unknown", 1)),
        }
        Ok(())
    }
}

type HttpResult = Result<(u16, Option<String>, String), String>;

fn describe(result: HttpResult) -> String {
    match result {
        Ok((status, _, body)) => format!("status={status} body={body}"),
        Err(e) => format!("error: {e}"),
    }
}

/// A GET through `wasi:http`: the status, the `location` header and the body.
fn http_get(url: &str) -> HttpResult {
    use wasi::http::outgoing_handler;
    use wasi::http::types::{Fields, IncomingBody, OutgoingRequest, Scheme};
    use wasi::io::streams::StreamError;

    let (scheme, rest) = url.split_once("://").ok_or("no scheme")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => (rest, "/"),
    };
    let request = OutgoingRequest::new(Fields::new());
    let scheme = if scheme == "https" { Scheme::Https } else { Scheme::Http };
    request.set_scheme(Some(&scheme)).map_err(|()| "bad scheme")?;
    request.set_authority(Some(authority)).map_err(|()| "bad authority")?;
    request.set_path_with_query(Some(path)).map_err(|()| "bad path")?;
    let future = outgoing_handler::handle(request, None).map_err(|e| format!("{e:?}"))?;
    future.subscribe().block();
    let response = future
        .get()
        .ok_or("no response")?
        .map_err(|()| "response taken")?
        .map_err(|e| format!("{e:?}"))?;
    let status = response.status();
    let location = response
        .headers()
        .get("location")
        .first()
        .map(|v| String::from_utf8_lossy(v).into_owned());
    let body = response.consume().map_err(|()| "no body")?;
    let stream = body.stream().map_err(|()| "no stream")?;
    let mut bytes = Vec::new();
    loop {
        match stream.blocking_read(64 * 1024) {
            Ok(chunk) => bytes.extend(chunk),
            Err(StreamError::Closed) => break,
            Err(e) => return Err(format!("{e:?}")),
        }
    }
    drop(stream);
    IncomingBody::finish(body);
    Ok((status, location, String::from_utf8_lossy(&bytes).into_owned()))
}

impl Hooks for Plugin {
    fn on_event(event: Event) -> Result<Outcome, HookFailure> {
        match event {
            Event::Init(argv) => {
                out(&format!("init {argv:?}\n"));
                Ok(Outcome::Proceed)
            }
            Event::Prerun(e) if e.command == "blocked" => Err(HookFailure {
                failure: error("blocked by policy", "blocked", 1),
                abort: true,
            }),
            Event::Prerun(e) if e.command == "count" => {
                CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(Outcome::Proceed)
            }
            Event::CommandNotFound(e) => {
                out(&format!("handled {}\n", e.attempted));
                Ok(Outcome::Handled(3))
            }
            _ => Ok(Outcome::Proceed),
        }
    }
}

export!(Plugin);
