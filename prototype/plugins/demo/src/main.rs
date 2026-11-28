//! Demo plugin: uses every capability it declared.
use mycli_plugin_sdk as sdk;

sdk::manifest!(r#"{
  "api": 1,
  "name": "demo",
  "version": "0.1.0",
  "description": "Demo plugin exercising each permission type",
  "commands": [
    {"id": "hello",   "summary": "Say hello (no permissions needed)"},
    {"id": "whoami",  "summary": "Print $USER (needs env:USER)"},
    {"id": "fetch",   "summary": "HTTP GET a URL (needs net:127.0.0.1:8765)"},
    {"id": "git-log", "summary": "Show last 3 commits (needs exec:git)"},
    {"id": "cat",     "summary": "Print a file from the current dir (needs fs:read:$CWD)"}
  ],
  "permissions": ["env:USER", "net:127.0.0.1:8765", "exec:git", "fs:read:$CWD"]
}"#);

fn hello(args: &[String]) -> Result<(), String> {
    sdk::log_info("hello command starting");
    println!("hello, {}!", args.first().map(String::as_str).unwrap_or("world"));
    Ok(())
}

fn whoami(_: &[String]) -> Result<(), String> {
    println!("USER={}", std::env::var("USER").map_err(|e| format!("USER not visible: {e}"))?);
    Ok(())
}

fn fetch(args: &[String]) -> Result<(), String> {
    let url = args.first().ok_or("usage: fetch <url>")?;
    let body = sdk::http_get(url).map_err(|e| e.to_string())?;
    println!("{}", body.trim_end());
    Ok(())
}

fn git_log(_: &[String]) -> Result<(), String> {
    let out = sdk::exec("git", &["log", "--oneline", "-3"]).map_err(|e| e.to_string())?;
    if out.status != 0 {
        return Err(format!("git exited {}: {}", out.status, out.stderr.trim()));
    }
    print!("{}", out.stdout);
    Ok(())
}

fn cat(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("usage: cat <file>")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    print!("{text}");
    Ok(())
}

fn main() {
    sdk::run(&[("hello", hello), ("whoami", whoami), ("fetch", fetch), ("git-log", git_log), ("cat", cat)]);
}
