//! Hullkit developer CLI.
//!
//! Developer CLI for Hullkit: scaffold, build, test, sign and publish CLIs and plugins.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Allocation is allowed at explicit, documented boundaries and must be
//! bounded where possible. See `docs/rust-guidelines.md`.
//!
//! # Status
//!
//! Not implemented yet. Planned for milestone 3; see `docs/spec.md`.

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    if std::env::args()
        .skip(1)
        .any(|arg| arg == "--version" || arg == "-V")
    {
        println!("hullkit {version}");
    } else {
        println!("Hullkit {version} is in development and has no commands yet.");
        println!("Follow progress at https://github.com/hullkit");
    }
}
