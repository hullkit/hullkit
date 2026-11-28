//! Running a plugin command: engine config, sandbox setup, limits, and the
//! permission-gated `mycli` host functions.
//!
//! Host ABI (module `mycli`), all pointers are offsets into the plugin's memory:
//! - `log(level: i32, ptr, len)`                          always allowed
//! - `http_get(url_ptr, url_len) -> i64`                  needs `net:<host>[:<port>]`
//! - `exec(cmd_ptr, cmd_len, args_json_ptr, len) -> i64`  needs `exec:<program>`
//! - `result_read(ptr, cap) -> i32` / `error_read(ptr, cap) -> i32`
//!
//! A call returns the byte length of a result the host holds (>= 0), `-1` for
//! permission denied, or `-2` for any other failure. The plugin then copies the
//! result (or the error message) out with `result_read` / `error_read`.

use crate::permissions::Permission;
use crate::registry::{plugin_dir, Installed};
use anyhow::{bail, Context, Result};
use std::io::Read;
use std::time::{Duration, Instant};
use wasmtime::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, Trap};
use wasmtime_wasi::p1::{self, WasiP1Ctx};
use wasmtime_wasi::{FsPerms, I32Exit, WasiCtxBuilder};

const DENIED: i64 = -1;
const FAILED: i64 = -2;
const MAX_HTTP_BODY: u64 = 10 * 1024 * 1024;

pub struct Limits {
    pub timeout: Duration,
    pub max_memory_bytes: usize,
}

impl Limits {
    pub fn from_env() -> Self {
        let num = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        Limits {
            timeout: Duration::from_millis(num("MYCLI_PLUGIN_TIMEOUT_MS", 30_000)),
            max_memory_bytes: num("MYCLI_PLUGIN_MAX_MEMORY_MB", 256) as usize * 1024 * 1024,
        }
    }
}

/// One engine config for both precompiling (install) and loading (run); a cache
/// built with different settings is rejected by wasmtime and rebuilt.
pub fn engine() -> Result<Engine> {
    let mut c = Config::new();
    c.epoch_interruption(true); // lets a watchdog thread stop runaway plugins
    Ok(Engine::new(&c)?)
}

pub fn precompile(engine: &Engine, wasm: &[u8]) -> Result<Vec<u8>> {
    engine.precompile_module(wasm).map_err(anyhow::Error::from).context("plugin failed to compile")
}

fn debug(msg: impl AsRef<str>) {
    if std::env::var_os("MYCLI_DEBUG").is_some() {
        eprintln!("[mycli debug] {}", msg.as_ref());
    }
}

/// Load the locally precompiled module; if wasmtime rejects it (host upgraded,
/// different CPU) or it is missing, recompile from plugin.wasm and rewrite the cache.
fn load_module(engine: &Engine, name: &str, sha256: &str) -> Result<Module> {
    let dir = plugin_dir(name);
    let cwasm = dir.join("plugin.cwasm");
    let t = Instant::now();
    // SAFETY: plugin.cwasm is only ever produced by this host's `precompile` at
    // install time and lives in the user's data dir; it is never downloaded.
    match unsafe { Module::deserialize_file(engine, &cwasm) } {
        Ok(m) => {
            debug(format!("loaded precompiled cache in {:?}", t.elapsed()));
            return Ok(m);
        }
        Err(e) => debug(format!("cache unusable ({e:#}); recompiling")),
    }
    let wasm = std::fs::read(dir.join("plugin.wasm")).context("plugin.wasm missing; reinstall the plugin")?;
    if crate::sha256_hex(&wasm) != sha256 {
        bail!("plugin.wasm for '{name}' does not match the hash recorded at install; reinstall it");
    }
    let bytes = precompile(engine, &wasm)?;
    std::fs::write(&cwasm, &bytes)?;
    debug(format!("recompiled in {:?}", t.elapsed()));
    Ok(unsafe { Module::deserialize(engine, &bytes) }?)
}

struct HostState {
    wasi: WasiP1Ctx,
    limits: StoreLimits,
    plugin: String,
    grants: Vec<Permission>,
    result: Vec<u8>,
    error: String,
    http: ureq::Agent,
}

impl HostState {
    fn fail(&mut self, code: i64, msg: String) -> i64 {
        self.error = msg;
        code
    }
}

fn read_bytes(caller: &mut Caller<'_, HostState>, ptr: i32, len: i32) -> wasmtime::Result<Vec<u8>> {
    let mem = caller
        .get_export("memory")
        .and_then(|e| e.into_memory())
        .ok_or_else(|| wasmtime::format_err!("plugin exports no memory"))?;
    let mut buf = vec![0u8; len as u32 as usize];
    mem.read(&caller, ptr as u32 as usize, &mut buf).map_err(|_| wasmtime::format_err!("pointer out of bounds"))?;
    Ok(buf)
}

fn read_str(caller: &mut Caller<'_, HostState>, ptr: i32, len: i32) -> wasmtime::Result<String> {
    String::from_utf8(read_bytes(caller, ptr, len)?).map_err(|_| wasmtime::format_err!("string is not UTF-8"))
}

/// Copy `data` into plugin memory at `ptr`, at most `cap` bytes. Returns bytes copied.
fn write_out(caller: &mut Caller<'_, HostState>, ptr: i32, cap: i32, data: &[u8]) -> wasmtime::Result<i32> {
    let mem = caller.get_export("memory").and_then(|e| e.into_memory()).ok_or_else(|| wasmtime::format_err!("no memory"))?;
    let n = data.len().min(cap.max(0) as usize);
    mem.write(caller, ptr as u32 as usize, &data[..n]).map_err(|_| wasmtime::format_err!("pointer out of bounds"))?;
    Ok(n as i32)
}

fn http_get(st: &mut HostState, raw_url: &str) -> i64 {
    let url = match url::Url::parse(raw_url) {
        Ok(u) => u,
        Err(e) => return st.fail(FAILED, format!("bad URL '{raw_url}': {e}")),
    };
    if !st.grants.iter().any(|g| g.allows_url(&url)) {
        let target = format!("{}:{}", url.host_str().unwrap_or("?"), url.port_or_known_default().unwrap_or(0));
        return st.fail(DENIED, format!("plugin '{}' has no net permission for {target}", st.plugin));
    }
    match st.http.get(url.as_str()).call() {
        Ok(resp) if (300..400).contains(&resp.status()) => {
            let to = resp.header("location").unwrap_or("?").to_string();
            st.fail(FAILED, format!("HTTP {} redirect to {to} not followed (redirects could leave the granted host)", resp.status()))
        }
        Ok(resp) => {
            let mut body = Vec::new();
            match resp.into_reader().take(MAX_HTTP_BODY).read_to_end(&mut body) {
                Ok(_) => {
                    st.result = body;
                    st.result.len() as i64
                }
                Err(e) => st.fail(FAILED, format!("reading response: {e}")),
            }
        }
        Err(ureq::Error::Status(code, _)) => st.fail(FAILED, format!("HTTP {code}")),
        Err(e) => st.fail(FAILED, format!("request failed: {e}")),
    }
}

fn exec(st: &mut HostState, program: &str, args_json: &[u8]) -> i64 {
    if !st.grants.iter().any(|g| matches!(g, Permission::Exec(p) if p == program)) {
        return st.fail(DENIED, format!("plugin '{}' has no exec permission for '{program}'", st.plugin));
    }
    let args: Vec<String> = match serde_json::from_slice(args_json) {
        Ok(a) => a,
        Err(e) => return st.fail(FAILED, format!("bad args JSON: {e}")),
    };
    match std::process::Command::new(program).args(&args).stdin(std::process::Stdio::null()).output() {
        Ok(out) => {
            st.result = serde_json::to_vec(&serde_json::json!({
                "status": out.status.code().unwrap_or(-1),
                "stdout": String::from_utf8_lossy(&out.stdout),
                "stderr": String::from_utf8_lossy(&out.stderr),
            }))
            .expect("serialize");
            st.result.len() as i64
        }
        Err(e) => st.fail(FAILED, format!("could not run '{program}': {e}")),
    }
}

fn linker(engine: &Engine) -> Result<Linker<HostState>> {
    let mut l: Linker<HostState> = Linker::new(engine);
    p1::add_to_linker_sync(&mut l, |s| &mut s.wasi)?;
    l.func_wrap("mycli", "log", |mut c: Caller<'_, HostState>, level: i32, ptr: i32, len: i32| -> wasmtime::Result<()> {
        let msg = read_str(&mut c, ptr, len)?;
        let lvl = if level == 0 { "info" } else { "warn" };
        eprintln!("[plugin {}] {lvl}: {msg}", c.data().plugin);
        Ok(())
    })?;
    l.func_wrap("mycli", "http_get", |mut c: Caller<'_, HostState>, ptr: i32, len: i32| -> wasmtime::Result<i64> {
        let url = read_str(&mut c, ptr, len)?;
        Ok(http_get(c.data_mut(), &url))
    })?;
    l.func_wrap(
        "mycli",
        "exec",
        |mut c: Caller<'_, HostState>, cp: i32, cl: i32, ap: i32, al: i32| -> wasmtime::Result<i64> {
            let program = read_str(&mut c, cp, cl)?;
            let args = read_bytes(&mut c, ap, al)?;
            Ok(exec(c.data_mut(), &program, &args))
        },
    )?;
    l.func_wrap("mycli", "result_read", |mut c: Caller<'_, HostState>, ptr: i32, cap: i32| -> wasmtime::Result<i32> {
        let data = std::mem::take(&mut c.data_mut().result);
        write_out(&mut c, ptr, cap, &data)
    })?;
    l.func_wrap("mycli", "error_read", |mut c: Caller<'_, HostState>, ptr: i32, cap: i32| -> wasmtime::Result<i32> {
        let msg = std::mem::take(&mut c.data_mut().error);
        write_out(&mut c, ptr, cap, msg.as_bytes())
    })?;
    Ok(l)
}

/// Build the WASI context from grants only: no ambient env, files, or network.
fn wasi_ctx(name: &str, argv: &[String], grants: &[Permission]) -> Result<WasiP1Ctx> {
    let mut b = WasiCtxBuilder::new();
    b.inherit_stdio().args(argv);
    for g in grants {
        match g {
            Permission::Env(var) => {
                if let Ok(v) = std::env::var(var) {
                    b.env(var, v);
                }
            }
            Permission::FsRead(dir) | Permission::FsWrite(dir) => {
                let perms = if matches!(g, Permission::FsWrite(_)) { FsPerms::ReadWrite } else { FsPerms::ReadOnly };
                let (host, guest) = if dir == "$CWD" {
                    (std::env::current_dir()?, ".".to_string())
                } else {
                    (dir.into(), dir.clone())
                };
                b.preopened_dir(&host, &guest, perms)
                    .map_err(anyhow::Error::from)
                    .with_context(|| format!("plugin '{name}': cannot open granted dir {}", host.display()))?;
            }
            Permission::Net { .. } | Permission::Exec(_) => {} // enforced in host functions
        }
    }
    Ok(b.build_p1())
}

/// Run `command` from plugin `name`. Returns the process exit code.
pub fn run(name: &str, plugin: &Installed, command: &str, args: &[String], limits: &Limits) -> Result<i32> {
    let engine = engine()?;
    let module = load_module(&engine, name, &plugin.sha256)?;
    let grants: Vec<Permission> = plugin.granted.iter().map(|g| Permission::parse(g)).collect::<Result<_>>()?;

    let mut argv = vec![name.to_string(), command.to_string()];
    argv.extend_from_slice(args);
    let state = HostState {
        wasi: wasi_ctx(name, &argv, &grants)?,
        limits: StoreLimitsBuilder::new().memory_size(limits.max_memory_bytes).trap_on_grow_failure(true).build(),
        plugin: name.to_string(),
        grants,
        result: Vec::new(),
        error: String::new(),
        http: ureq::AgentBuilder::new().redirects(0).timeout(Duration::from_secs(30)).build(),
    };
    let mut store = Store::new(&engine, state);
    store.limiter(|s| &mut s.limits);

    // Watchdog: after the timeout, bump the epoch so the plugin traps at its next check.
    store.set_epoch_deadline(1);
    store.epoch_deadline_trap();
    let watchdog_engine = engine.clone();
    let timeout = limits.timeout;
    std::thread::spawn(move || {
        std::thread::sleep(timeout);
        watchdog_engine.increment_epoch();
    });

    let instance = linker(&engine)?.instantiate(&mut store, &module)?;
    let start = instance.get_typed_func::<(), ()>(&mut store, "_start")?;
    match start.call(&mut store, ()) {
        Ok(()) => Ok(0),
        Err(e) => {
            if let Some(exit) = e.downcast_ref::<I32Exit>() {
                return Ok(exit.0);
            }
            if e.downcast_ref::<Trap>() == Some(&Trap::Interrupt) {
                bail!("plugin '{name}' exceeded the time limit of {:?} and was stopped", limits.timeout);
            }
            if format!("{e:?}").contains("forcing trap when growing memory") {
                bail!("plugin '{name}' exceeded the memory limit of {} MiB", limits.max_memory_bytes / (1024 * 1024));
            }
            Err(anyhow::Error::from(e).context(format!("plugin '{name}' crashed")))
        }
    }
}
