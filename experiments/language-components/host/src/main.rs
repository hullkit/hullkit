//! Measures plugin components in a wasmtime 51 host with WASI and WASI HTTP.
//!
//! host precompile <plugin.wasm> <out.cwasm>  -> compile_ms=.. cwasm_bytes=..
//! host run <plugin.cwasm> <provided>         -> output=.. load_ms=.. instantiate_ms=.. call_ms=.. peak_rss_kb=..
//! host check <plugin.wasm> <provided>        -> install check only: OK or INSTALL-CHECK FAILED
//!
//! <provided> is a comma-separated list of exp:plugin/host versions; `+shout` adds the 1.1.0 function.

use std::time::Instant;

use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::error::Context;
use wasmtime::{Engine, Result, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpView};

struct State {
    wasi: WasiCtx,
    http: WasiHttpCtx,
    table: ResourceTable,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView { ctx: &mut self.wasi, table: &mut self.table }
    }
}

impl WasiHttpView for State {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView { ctx: &mut self.http, table: &mut self.table, hooks: Default::default() }
    }
}

fn linker(engine: &Engine, provided: &str) -> Result<Linker<State>> {
    let mut linker = Linker::<State>::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    wasmtime_wasi_http::p2::add_only_http_to_linker_sync(&mut linker)?;
    for spec in provided.split(',') {
        let (version, shout) = match spec.strip_suffix("+shout") {
            Some(version) => (version, true),
            None => (spec, false),
        };
        let mut instance = linker.instance(&format!("exp:plugin/host@{version}"))?;
        instance.func_wrap("hello", |_, (): ()| Ok(("hello from host".to_string(),)))?;
        if shout {
            instance.func_wrap("shout", |_, (text,): (String,)| Ok((text.to_uppercase(),)))?;
        }
    }
    Ok(linker)
}

fn peak_rss_kb() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("VmHWM")).map(|l| l.split_whitespace().nth(1).unwrap_or("?").to_string()))
        .unwrap_or_else(|| "?".into())
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let engine = Engine::default();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["precompile", input, output] => {
            let bytes = std::fs::read(input).context("reading plugin")?;
            let start = Instant::now();
            let compiled = engine.precompile_component(&bytes)?;
            let compile_ms = ms(start);
            std::fs::write(output, &compiled)?;
            println!("compile_ms={compile_ms:.0} cwasm_bytes={}", compiled.len());
        }
        ["run", cwasm, provided] => {
            let start = Instant::now();
            // SAFETY: the .cwasm was produced by `precompile` above with the same engine settings.
            let component = unsafe { Component::deserialize_file(&engine, cwasm)? };
            let load_ms = ms(start);
            let start = Instant::now();
            let pre = linker(&engine, provided)?.instantiate_pre(&component)?;
            let mut store = Store::new(
                &engine,
                State { wasi: WasiCtxBuilder::new().build(), http: WasiHttpCtx::new(), table: ResourceTable::new() },
            );
            let instance = pre.instantiate(&mut store)?;
            let instantiate_ms = ms(start);
            let start = Instant::now();
            let commands = instance
                .get_export_index(&mut store, None, "exp:plugin/commands@1.0.0")
                .context("no commands export")?;
            let run = instance.get_export_index(&mut store, Some(&commands), "run").context("no run")?;
            let run = instance.get_typed_func::<(), (String,)>(&mut store, &run)?;
            let (output,) = run.call(&mut store, ())?;
            let call_ms = ms(start);
            println!(
                "output={output:?} load_ms={load_ms:.2} instantiate_ms={instantiate_ms:.2} call_ms={call_ms:.2} peak_rss_kb={}",
                peak_rss_kb()
            );
        }
        ["check", wasm, provided] => {
            let component = Component::from_file(&engine, wasm)?;
            match linker(&engine, provided)?.instantiate_pre(&component) {
                Ok(_) => println!("OK"),
                Err(error) => println!("INSTALL-CHECK FAILED: {error:#}"),
            }
        }
        _ => wasmtime::bail!("usage: see the module docs"),
    }
    Ok(())
}
