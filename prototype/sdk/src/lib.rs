//! Guest-side SDK for mycli WASM plugins.
//!
//! A plugin is a single `wasm32-wasip1` binary. It ships:
//! - a manifest (name, version, commands, requested permissions) embedded in the
//!   `mycli:manifest` custom section via [`manifest!`], so the host can read it
//!   at install time *without executing plugin code*;
//! - a `main` that dispatches on the command id (argv[1]) via [`run`].
//!
//! Capabilities come from two places:
//! - **WASI** (std APIs): files under granted `fs:` dirs, env vars granted with `env:`.
//! - **Host functions** (this module): `http_get` (needs `net:<host[:port]>`) and
//!   `exec` (needs `exec:<program>`). Without a grant they return [`Error::Denied`].

use serde::Deserialize;

/// Host ABI version this SDK speaks. The host refuses plugins with an unknown `api`.
pub const API_VERSION: u32 = 1;

#[link(wasm_import_module = "mycli")]
extern "C" {
    #[link_name = "log"]
    fn host_log(level: i32, ptr: *const u8, len: usize);
    #[link_name = "http_get"]
    fn host_http_get(url_ptr: *const u8, url_len: usize) -> i64;
    #[link_name = "exec"]
    fn host_exec(cmd_ptr: *const u8, cmd_len: usize, args_ptr: *const u8, args_len: usize) -> i64;
    #[link_name = "result_read"]
    fn host_result_read(ptr: *mut u8, cap: usize) -> i32;
    #[link_name = "error_read"]
    fn host_error_read(ptr: *mut u8, cap: usize) -> i32;
}

/// Error returned by host calls. Codes mirror the host ABI.
#[derive(Debug)]
pub enum Error {
    /// -1: the user did not grant the permission this call needs.
    Denied(String),
    /// -2: the call was allowed but failed (network error, program not found, ...).
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Denied(m) => write!(f, "permission denied: {m}"),
            Error::Failed(m) => write!(f, "failed: {m}"),
        }
    }
}

fn last_error() -> String {
    let mut buf = vec![0u8; 1024];
    let n = unsafe { host_error_read(buf.as_mut_ptr(), buf.len()) };
    buf.truncate(n.max(0) as usize);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Turn a host return code into the pending result bytes or an [`Error`].
fn take(code: i64) -> Result<Vec<u8>, Error> {
    match code {
        -1 => Err(Error::Denied(last_error())),
        c if c < 0 => Err(Error::Failed(last_error())),
        len => {
            let mut buf = vec![0u8; len as usize];
            let n = unsafe { host_result_read(buf.as_mut_ptr(), buf.len()) };
            buf.truncate(n.max(0) as usize);
            Ok(buf)
        }
    }
}

pub fn log_info(msg: &str) {
    unsafe { host_log(0, msg.as_ptr(), msg.len()) }
}
pub fn log_warn(msg: &str) {
    unsafe { host_log(1, msg.as_ptr(), msg.len()) }
}

/// HTTP GET through the host. Requires `net:<host>` or `net:<host>:<port>`.
/// The host does not follow redirects (a redirect could leave the allowed host).
pub fn http_get(url: &str) -> Result<String, Error> {
    let bytes = take(unsafe { host_http_get(url.as_ptr(), url.len()) })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(Debug, Deserialize)]
pub struct ExecOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Run a program on the user's machine. Requires `exec:<program>`.
pub fn exec(program: &str, args: &[&str]) -> Result<ExecOutput, Error> {
    let args_json = serde_json::to_string(args).expect("serialize args");
    let bytes = take(unsafe { host_exec(program.as_ptr(), program.len(), args_json.as_ptr(), args_json.len()) })?;
    serde_json::from_slice(&bytes).map_err(|e| Error::Failed(format!("bad exec result: {e}")))
}

/// Dispatch to a command handler by id (argv[1]). Exit code 0 on Ok, 1 on Err.
pub fn run(handlers: &[(&str, fn(&[String]) -> Result<(), String>)]) {
    let argv: Vec<String> = std::env::args().collect();
    let id = argv.get(1).map(String::as_str).unwrap_or("");
    let rest = if argv.len() > 2 { &argv[2..] } else { &[] };
    match handlers.iter().find(|(name, _)| *name == id) {
        Some((_, f)) => {
            if let Err(e) = f(rest) {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        None => {
            eprintln!("unknown command '{id}'");
            std::process::exit(2);
        }
    }
}

/// Embed the plugin manifest (JSON) into the `mycli:manifest` custom section.
///
/// ```ignore
/// mycli_plugin_sdk::manifest!(r#"{"api":1,"name":"demo",...}"#);
/// ```
#[macro_export]
macro_rules! manifest {
    ($json:expr) => {
        const __MYCLI_MANIFEST_STR: &str = $json;
        #[used]
        #[link_section = "mycli:manifest"]
        static __MYCLI_MANIFEST: [u8; __MYCLI_MANIFEST_STR.len()] = {
            let src = __MYCLI_MANIFEST_STR.as_bytes();
            let mut out = [0u8; __MYCLI_MANIFEST_STR.len()];
            let mut i = 0;
            while i < out.len() {
                out[i] = src[i];
                i += 1;
            }
            out
        };
    };
}
