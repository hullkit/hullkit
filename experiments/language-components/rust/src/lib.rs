//! The toy plugin in Rust, the baseline. `run.sh` copies the chosen WIT version into `rust/wit/`.

wit_bindgen::generate!({ path: "wit", world: "plugin" });

struct Plugin;

impl exports::exp::plugin::commands::Guest for Plugin {
    fn run() -> String {
        format!("{} (Rust guest)", exp::plugin::host::hello())
    }
}

export!(Plugin);
