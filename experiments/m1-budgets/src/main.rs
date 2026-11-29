//! bench-host install <plugin.wasm> [count]   install the plugin, plus `count - 1` renamed copies; prints install_ms
//! bench-host <argv...>                       run like a CLI named `acme`
//!
//! Directories come from ACME_DATA_DIR, ACME_CONFIG_DIR and ACME_CACHE_DIR. With BENCH_RSS=1,
//! prints the process's peak resident memory (VmHWM, Linux) to stderr on exit.

use std::time::Instant;

use hullkit_core::{CliConfig, Host};

fn peak_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("Error: {error}");
            1
        }
    };
    if std::env::var_os("BENCH_RSS").is_some() {
        eprintln!("peak_rss_kb={}", peak_rss_kb().unwrap_or(0));
    }
    std::process::exit(i32::from(code));
}

fn run(args: &[String]) -> Result<u8, Box<dyn std::error::Error>> {
    let mut host = Host::new(CliConfig::new("acme", "1.0.0"))?;
    if args.first().map(String::as_str) == Some("install") {
        let wasm = std::fs::read(args.get(1).ok_or("usage: bench-host install <plugin.wasm> [count]")?)?;
        let count: usize = args.get(2).map_or(Ok(1), |n| n.parse())?;
        if count == 1 {
            let start = Instant::now();
            host.install(&wasm, Vec::new())?;
            println!("install_ms={:.1}", start.elapsed().as_secs_f64() * 1000.0);
            return Ok(0);
        }
        host.install(&wasm, Vec::new())?;
        let manifest = hullkit_manifest::from_component(&wasm)?;
        for i in 1..count {
            let mut variant = manifest.clone();
            variant.name = format!("hello{i}");
            for command in &mut variant.commands {
                command.id = command.id.replacen("hello", &format!("hello{i}"), 1);
            }
            variant.topics.clear();
            let json = serde_json::to_string(&variant)?;
            host.install(&hullkit::replace_manifest(&wasm, &json)?, Vec::new())?;
        }
        return Ok(0);
    }
    Ok(host.run(args))
}
