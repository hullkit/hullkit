//! Outgoing HTTP through `wasi:http`, gated by `net:` grants, against a local server.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::OnceLock;
use std::time::Duration;

use hullkit_runtime::{Plugin, Runtime, Sandbox};
use support::{Dirs, Fake, TestResult, fixture, invocation};

fn shared() -> Result<&'static (Runtime, Plugin), String> {
    static SHARED: OnceLock<Result<(Runtime, Plugin), String>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            let runtime = Runtime::new().map_err(|e| e.to_string())?;
            let plugin = runtime.check(fixture()?).map_err(|e| e.to_string())?;
            Ok((runtime, plugin))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Serves every connection with `respond(path)` as `(status line, extra headers, body)`.
/// Returns the port.
fn serve(respond: fn(&str, u16) -> (String, String, String)) -> std::io::Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).is_err() {
                continue;
            }
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .to_owned();
            let (status, headers, body) = respond(&path, port);
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n{headers}\r\n{body}",
                body.len()
            );
            let _ = (&stream).write_all(response.as_bytes());
        }
    });
    Ok(port)
}

fn hello(path: &str, _port: u16) -> (String, String, String) {
    ("200 OK".into(), String::new(), format!("hello {path}"))
}

fn get(grants: &[String], command: &str, url: &str) -> Result<String, Box<dyn std::error::Error>> {
    let (runtime, plugin) = shared()?;
    let dirs = Dirs::new()?;
    let mut sandbox = Sandbox::new("acme/fixture", dirs.work(), dirs.state());
    sandbox.grants = grants.to_vec();
    sandbox.limits.time = Duration::from_secs(10);
    let fake = Fake::default();
    runtime.run_command(plugin, &sandbox, fake.boxed(), &invocation(command, &[url]))?;
    Ok(fake.stdout().trim_end().to_owned())
}

#[test]
fn granted_hosts_are_reachable() -> TestResult {
    let port = serve(hello)?;
    let grant = vec![format!("net:http://127.0.0.1:{port}")];
    assert_eq!(
        get(
            &grant,
            "http-get",
            &format!("http://127.0.0.1:{port}/v1?x=1")
        )?,
        "status=200 body=hello /v1?x=1"
    );
    Ok(())
}

#[test]
fn ungranted_requests_are_denied() -> TestResult {
    let port = serve(hello)?;
    let url = format!("http://127.0.0.1:{port}/");
    assert_eq!(
        get(&[], "http-get", &url)?,
        "error: ErrorCode::HttpRequestDenied"
    );
    // The wrong port, or HTTPS where plain HTTP was granted.
    let other_port = vec![format!("net:http://127.0.0.1:{}", port.wrapping_add(1))];
    assert_eq!(
        get(&other_port, "http-get", &url)?,
        "error: ErrorCode::HttpRequestDenied"
    );
    let https_only = vec![format!("net:127.0.0.1:{port}")];
    assert_eq!(
        get(&https_only, "http-get", &url)?,
        "error: ErrorCode::HttpRequestDenied"
    );
    Ok(())
}

#[test]
fn names_resolving_to_private_addresses_are_refused() -> TestResult {
    let port = serve(hello)?;
    // `localhost` is granted by name, but resolves only to loopback addresses.
    let grant = vec![format!("net:http://localhost:{port}")];
    assert_eq!(
        get(&grant, "http-get", &format!("http://localhost:{port}/"))?,
        "error: ErrorCode::DestinationIpProhibited"
    );
    Ok(())
}

#[test]
fn every_redirect_hop_is_checked() -> TestResult {
    fn redirect(path: &str, port: u16) -> (String, String, String) {
        if path == "/start" {
            let target = format!("http://127.0.0.1:{}/elsewhere", port.wrapping_add(1));
            (
                "302 Found".into(),
                format!("location: {target}\r\n"),
                String::new(),
            )
        } else {
            hello(path, port)
        }
    }
    let port = serve(redirect)?;
    let grant = vec![format!("net:http://127.0.0.1:{port}")];
    let url = format!("http://127.0.0.1:{port}/start");
    // The plugin sees the redirect itself; the host does not follow it.
    assert_eq!(get(&grant, "http-get", &url)?, "status=302 body=");
    // Following it to an ungranted port is a new request, and is denied.
    assert_eq!(
        get(&grant, "http-follow", &url)?,
        "error: ErrorCode::HttpRequestDenied"
    );
    Ok(())
}

#[test]
fn metadata_address_is_refused_without_an_exact_grant() -> TestResult {
    let grant = vec!["net:*.example.com".to_owned()];
    assert_eq!(
        get(
            &grant,
            "http-get",
            "http://169.254.169.254/latest/meta-data"
        )?,
        "error: ErrorCode::HttpRequestDenied"
    );
    Ok(())
}

#[test]
fn a_silent_server_cannot_outlast_the_time_limit() -> TestResult {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        // Accept and hold connections without ever answering.
        let held: Vec<_> = listener.incoming().take(4).flatten().collect();
        std::thread::sleep(Duration::from_secs(30));
        drop(held);
    });
    let (runtime, plugin) = shared()?;
    let dirs = Dirs::new()?;
    let mut sandbox = Sandbox::new("acme/fixture", dirs.work(), dirs.state());
    sandbox.grants = vec![format!("net:http://127.0.0.1:{port}")];
    sandbox.limits.time = Duration::from_millis(500);
    let fake = Fake::default();
    let start = std::time::Instant::now();
    let url = format!("http://127.0.0.1:{port}/");
    let result = runtime.run_command(
        plugin,
        &sandbox,
        fake.boxed(),
        &invocation("http-get", &[&url]),
    );
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "took {:?}",
        start.elapsed()
    );
    // Either the request times out inside the plugin, or the plugin is stopped at its limit.
    match result {
        Ok(_) => assert!(
            fake.stdout().starts_with("error: ErrorCode::Connection"),
            "{}",
            fake.stdout()
        ),
        Err(error) => assert_eq!(error.exit_code(), 124, "{error}"),
    }
    Ok(())
}
