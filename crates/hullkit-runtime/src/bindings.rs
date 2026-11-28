//! Host bindings generated from the `hullkit:plugin` WIT package in `hullkit-wit`.

#![allow(missing_docs, clippy::all, clippy::pedantic, reason = "generated code")]

wasmtime::component::bindgen!({
    world: "plugin",
    path: "../hullkit-wit/wit",
    imports: { default: trappable },
    additional_derives: [PartialEq],
    with: { "hullkit:plugin/output.spinner": crate::host::Spinner },
});
