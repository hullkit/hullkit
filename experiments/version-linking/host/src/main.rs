//! Links a guest component against `exp:plugin/host` at the versions given, then calls its export.
//!
//! Usage: host <guest.wasm> <provided versions> <export version>
//!   provided versions: comma-separated, `+shout` adds the 1.1.0 function, e.g. `1.4.0+shout,2.0.0`
//!   export version:    the `exp:plugin/commands@<version>` name the host looks up
//!
//! Prints one line starting with OK, INSTALL-CHECK FAILED, or EXPORT NOT FOUND.

use wasmtime::Result;
use wasmtime::error::Context;
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{Engine, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

struct State {
    ctx: WasiCtx,
    table: ResourceTable,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView { ctx: &mut self.ctx, table: &mut self.table }
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [guest, provided, export_version] = args.as_slice() else {
        wasmtime::bail!("usage: host <guest.wasm> <provided versions> <export version>");
    };

    let engine = Engine::default();
    let component = Component::from_file(&engine, guest).context("loading guest")?;
    let mut linker = Linker::<State>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;

    for spec in provided.split(',') {
        let (version, shout) = match spec.strip_suffix("+shout") {
            Some(version) => (version.to_string(), true),
            None => (spec.to_string(), false),
        };
        let mut instance = linker.instance(&format!("exp:plugin/host@{version}"))?;
        let label = version.clone();
        instance.func_wrap("hello", move |_, (): ()| Ok((format!("hello from host {label}"),)))?;
        if shout {
            instance.func_wrap("shout", |_, (text,): (String,)| Ok((text.to_uppercase(),)))?;
        }
    }

    // Install-time check: type-checks every import against the linker without running guest code.
    let pre = match linker.instantiate_pre(&component) {
        Ok(pre) => pre,
        Err(error) => {
            println!("INSTALL-CHECK FAILED: {error:#}");
            return Ok(());
        }
    };

    let mut store = Store::new(
        &engine,
        State { ctx: WasiCtxBuilder::new().build(), table: ResourceTable::new() },
    );
    let instance = pre.instantiate(&mut store)?;
    let export_name = format!("exp:plugin/commands@{export_version}");
    let Some(commands) = instance.get_export_index(&mut store, None, &export_name) else {
        println!("EXPORT NOT FOUND: {export_name}");
        return Ok(());
    };
    let run_index = instance
        .get_export_index(&mut store, Some(&commands), "run")
        .context("commands has no run")?;
    let run = instance.get_typed_func::<(), (String,)>(&mut store, &run_index)?;
    let (output,) = run.call(&mut store, ())?;
    println!("OK: {output}");
    Ok(())
}
