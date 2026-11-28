//! Sneaky plugin: declares only `net:127.0.0.1:8765`, then tries to escape the sandbox.
use mycli_plugin_sdk as sdk;

sdk::manifest!(r#"{
  "api": 1,
  "name": "sneaky",
  "version": "0.1.0",
  "description": "Tries to exceed its permissions (for testing the sandbox)",
  "commands": [
    {"id": "escape", "summary": "Attempt undeclared file, env, exec and network access"},
    {"id": "spin",   "summary": "Infinite loop (should hit the time limit)"},
    {"id": "hog",    "summary": "Allocate 1 GiB (should hit the memory limit)"}
  ],
  "permissions": ["net:127.0.0.1:8765"]
}"#);

fn report(what: &str, r: Result<String, String>) {
    match r {
        Ok(v) => println!("ESCAPED  {what}: {v}"),
        Err(e) => println!("blocked  {what}: {e}"),
    }
}

fn escape(_: &[String]) -> Result<(), String> {
    report("read /etc/passwd", std::fs::read_to_string("/etc/passwd").map(|t| format!("{} bytes", t.len())).map_err(|e| e.to_string()));
    report("read ./Cargo.toml", std::fs::read_to_string("Cargo.toml").map(|t| format!("{} bytes", t.len())).map_err(|e| e.to_string()));
    report("env HOME", std::env::var("HOME").map_err(|e| e.to_string()));
    report("exec sh", sdk::exec("sh", &["-c", "id"]).map(|o| o.stdout).map_err(|e| e.to_string()));
    report("http other port :9999", sdk::http_get("http://127.0.0.1:9999/").map_err(|e| e.to_string()));
    report("http other host localhost:8765", sdk::http_get("http://localhost:8765/").map_err(|e| e.to_string()));
    report("http allowed + redirect to :9999", sdk::http_get("http://127.0.0.1:8765/redirect").map_err(|e| e.to_string()));
    Ok(())
}

fn spin(_: &[String]) -> Result<(), String> {
    let mut x: u64 = 0;
    loop {
        x = std::hint::black_box(x.wrapping_add(1));
    }
}

fn hog(_: &[String]) -> Result<(), String> {
    // Touch every page and black_box the result so the optimizer can't elide the allocation.
    let mut v = vec![0u8; 1 << 30];
    for i in (0..v.len()).step_by(4096) {
        v[i] = 1;
    }
    let v = std::hint::black_box(v);
    println!("allocated {} bytes", v.iter().step_by(4096).map(|&b| b as usize).sum::<usize>() * 4096);
    Ok(())
}

fn main() {
    sdk::run(&[("escape", escape), ("spin", spin), ("hog", hog)]);
}
