//! A plugin component built against one version of `exp:plugin`. `run.sh` copies the chosen
//! version's WIT into `guest/wit/` before each build and sets `GUEST_WIT_VERSION`.

wit_bindgen::generate!({ path: "wit", world: "plugin" });

struct Plugin;

impl exports::exp::plugin::commands::Guest for Plugin {
    fn run() -> String {
        let hello = exp::plugin::host::hello();
        #[cfg(feature = "shout")]
        let hello = format!("{hello} / {}", exp::plugin::host::shout("loud"));
        format!("{hello} (guest built against {})", env!("GUEST_WIT_VERSION"))
    }
}

export!(Plugin);
