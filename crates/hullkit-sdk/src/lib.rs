//! Rust plugin SDK.
//!
//! Write a Hullkit plugin in Rust: declare its manifest as typed constants, implement
//! [`Plugin`], and call [`export_plugin!`]. Build with `hullkit build`, which compiles for
//! `wasm32-wasip2`, lifts the generated manifest to the component's `hullkit:manifest` section,
//! and checks the plugin against the contract.
//!
//! ```ignore
//! use hullkit_sdk::prelude::*;
//!
//! const MANIFEST: Manifest = Manifest {
//!     commands: &[Command::new("hello", "Say hello")
//!         .args(&[Arg::string("name").summary("Who to greet")])
//!         .flags(&[Flag::boolean("loud", "Shout").short('l')])],
//!     ..Manifest::new("acme", "hello", env!("CARGO_PKG_VERSION"), "Says hello.")
//! };
//!
//! struct Hello;
//!
//! impl Plugin for Hello {
//!     fn run(invocation: Invocation) -> Result<(), PluginError> {
//!         let name = invocation.arg_text("name").unwrap_or("world");
//!         println(&format!("hello {name}"));
//!         Ok(())
//!     }
//! }
//!
//! hullkit_sdk::export_plugin!(Hello, MANIFEST);
//! ```
//!
//! Flags and arguments arrive parsed and validated by the host, with types as declared. The
//! host interfaces are in [`bindings::hullkit::plugin`]: output, prompts, logs, config, secrets,
//! processes and host facts. HTTP goes through `wasi:http`, gated by `net:` permissions.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** The manifest is built at compile time into a static byte array;
//! the helpers allocate only the strings they return. See `docs/rust-guidelines.md`.

pub mod manifest;

/// Bindings generated from the `hullkit:plugin` WIT contract.
#[allow(
    missing_docs,
    unsafe_code,
    clippy::all,
    clippy::pedantic,
    reason = "generated code"
)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "plugin",
        path: "../hullkit-wit/wit",
        pub_export_macro: true,
        export_macro_name: "__export_bindings",
        default_bindings_module: "hullkit_sdk::bindings",
    });
}

pub use bindings::exports::hullkit::plugin::hooks::{Event, HookFailure, Outcome};
pub use bindings::hullkit::plugin::types::{
    Arg as ArgValue, Flag as FlagValue, Invocation, PluginError, Value,
};

/// What most plugins need.
pub mod prelude {
    pub use crate::manifest::{
        Arg, Command, DefaultValue, Example, Flag, Hook, Manifest, Permission, State, Topic,
        ValueType,
    };
    pub use crate::{
        Event, HookFailure, Invocation, InvocationExt, Outcome, Plugin, PluginError, Value,
        eprintln, error, println,
    };
}

/// A plugin's behavior.
pub trait Plugin {
    /// Runs a command. `invocation.command` is the command id.
    ///
    /// # Errors
    ///
    /// Returns the error the host shows the user; its `exit-code` becomes the process's.
    fn run(invocation: Invocation) -> Result<(), PluginError>;

    /// Handles a hook event the manifest subscribes to. The default carries on.
    ///
    /// # Errors
    ///
    /// Returns a failure, which stops the command only for `prerun` with `abort` set.
    fn on_event(_event: Event) -> Result<Outcome, HookFailure> {
        Ok(Outcome::Proceed)
    }
}

/// An error with exit code 1 and no suggestions.
#[must_use]
pub fn error(message: impl Into<String>) -> PluginError {
    PluginError {
        message: message.into(),
        code: "error".to_owned(),
        exit_code: 1,
        suggestions: Vec::new(),
    }
}

/// Writes a line to standard output through the host, which respects `--json` mode.
pub fn println(text: &str) {
    use bindings::hullkit::plugin::output::{Channel, write};
    write(Channel::Stdout, text);
    write(Channel::Stdout, "\n");
}

/// Writes a line to standard error through the host.
pub fn eprintln(text: &str) {
    use bindings::hullkit::plugin::output::{Channel, write};
    write(Channel::Stderr, text);
    write(Channel::Stderr, "\n");
}

/// Typed access to parsed flags and arguments.
pub trait InvocationExt {
    /// The values of a flag, in command-line order; empty if absent.
    fn flag_values(&self, name: &str) -> &[Value];
    /// The values of an argument; empty if absent.
    fn arg_values(&self, name: &str) -> &[Value];

    /// A boolean flag; false if absent.
    fn flag_bool(&self, name: &str) -> bool {
        matches!(self.flag_values(name).first(), Some(Value::Boolean(true)))
    }

    /// The first value of a text, enum, path or URL flag.
    fn flag_text(&self, name: &str) -> Option<&str> {
        match self.flag_values(name).first() {
            Some(Value::Text(text)) => Some(text),
            _ => None,
        }
    }

    /// The first value of an integer flag.
    fn flag_integer(&self, name: &str) -> Option<i64> {
        match self.flag_values(name).first() {
            Some(Value::Integer(n)) => Some(*n),
            _ => None,
        }
    }

    /// The first value of a duration flag, in milliseconds.
    fn flag_duration_ms(&self, name: &str) -> Option<u64> {
        match self.flag_values(name).first() {
            Some(Value::DurationMs(ms)) => Some(*ms),
            _ => None,
        }
    }

    /// The first value of a text, enum, path or URL argument.
    fn arg_text(&self, name: &str) -> Option<&str> {
        match self.arg_values(name).first() {
            Some(Value::Text(text)) => Some(text),
            _ => None,
        }
    }
}

impl InvocationExt for Invocation {
    fn flag_values(&self, name: &str) -> &[Value] {
        self.flags
            .iter()
            .find(|f| f.name == name)
            .map_or(&[], |f| f.values.as_slice())
    }

    fn arg_values(&self, name: &str) -> &[Value] {
        self.args
            .iter()
            .find(|a| a.name == name)
            .map_or(&[], |a| a.values.as_slice())
    }
}

/// Exports a [`Plugin`] and embeds its [`manifest::Manifest`].
///
/// `$plugin` implements [`Plugin`]; `$manifest` is a constant [`manifest::Manifest`]. The
/// manifest's JSON is built at compile time and stored in a `hullkit:manifest` custom section,
/// which `hullkit build` moves to the top level of the component.
// rustfmt mis-indents this body (it cannot parse `with_types_in`) and is not stable on it.
#[rustfmt::skip]
#[macro_export]
macro_rules! export_plugin {
    ($plugin:ty, $manifest:expr) => {
        const _: () = {
            struct HullkitExports;

            impl $crate::bindings::exports::hullkit::plugin::commands::Guest for HullkitExports {
                fn run(
                    invocation: $crate::Invocation,
                ) -> ::core::result::Result<(), $crate::PluginError> {
                    <$plugin as $crate::Plugin>::run(invocation)
                }
            }

            impl $crate::bindings::exports::hullkit::plugin::hooks::Guest for HullkitExports {
                fn on_event(
                    event: $crate::Event,
                ) -> ::core::result::Result<$crate::Outcome, $crate::HookFailure> {
                    <$plugin as $crate::Plugin>::on_event(event)
                }
            }

            $crate::bindings::__export_bindings!(HullkitExports with_types_in $crate::bindings);

            const LEN: usize = $crate::manifest::json_len(&$manifest);

            #[cfg(target_arch = "wasm32")]
            #[unsafe(link_section = "hullkit:manifest")]
            #[used]
            static MANIFEST_SECTION: [u8; LEN] = $crate::manifest::json::<LEN>(&$manifest);
        };
    };
}
