//! Permission grammar and matching.
//!
//! | Permission              | Mechanism       | Grants                                              |
//! |-------------------------|-----------------|-----------------------------------------------------|
//! | `env:<VAR>`             | WASI env        | read one host environment variable                   |
//! | `fs:read:<dir>`         | WASI preopen    | read-only access to `<dir>` (`$CWD` = current dir)   |
//! | `fs:write:<dir>`        | WASI preopen    | read-write access to `<dir>`                          |
//! | `net:<host>[:<port>]`   | host function   | HTTP GET to that host (no port = default 80/443)     |
//! | `exec:<program>`        | host function   | run `<program>` (looked up on PATH) with any args    |
//!
//! Anything not granted is unavailable: no ambient filesystem, env, network or processes.

use anyhow::{bail, Result};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Permission {
    Env(String),
    FsRead(String),
    FsWrite(String),
    Net { host: String, port: Option<u16> },
    Exec(String),
}

impl Permission {
    pub fn parse(s: &str) -> Result<Self> {
        let (kind, rest) = s.split_once(':').unwrap_or((s, ""));
        if rest.is_empty() {
            bail!("invalid permission '{s}': missing value");
        }
        Ok(match kind {
            "env" => {
                if !rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    bail!("invalid env var name in '{s}'");
                }
                Permission::Env(rest.to_string())
            }
            "fs" => {
                let (mode, dir) = rest.split_once(':').unwrap_or(("", ""));
                if dir != "$CWD" && !dir.starts_with('/') {
                    bail!("invalid permission '{s}': directory must be absolute or $CWD");
                }
                match mode {
                    "read" => Permission::FsRead(dir.to_string()),
                    "write" => Permission::FsWrite(dir.to_string()),
                    _ => bail!("invalid permission '{s}': expected fs:read:<dir> or fs:write:<dir>"),
                }
            }
            "net" => {
                let (host, port) = match rest.rsplit_once(':') {
                    Some((h, p)) => (h, Some(p.parse::<u16>().map_err(|_| anyhow::anyhow!("invalid port in '{s}'"))?)),
                    None => (rest, None),
                };
                if host.is_empty() || host.contains('/') || host.contains('*') {
                    bail!("invalid permission '{s}': expected net:<host>[:<port>] (no wildcards)");
                }
                Permission::Net { host: host.to_ascii_lowercase(), port }
            }
            "exec" => {
                if rest.contains('/') || rest.contains('\\') {
                    bail!("invalid permission '{s}': exec takes a bare program name, not a path");
                }
                Permission::Exec(rest.to_string())
            }
            _ => bail!("unknown permission kind in '{s}'"),
        })
    }

    /// Human-readable line for the install prompt, with a risk hint.
    pub fn describe(&self) -> String {
        match self {
            Permission::Env(v) => format!("read environment variable {v}"),
            Permission::FsRead(d) => format!("read files in {}", pretty_dir(d)),
            Permission::FsWrite(d) => format!("read AND WRITE files in {}", pretty_dir(d)),
            Permission::Net { host, port: Some(p) } => format!("make HTTP requests to {host}:{p}"),
            Permission::Net { host, port: None } => format!("make HTTP requests to {host} (ports 80/443)"),
            Permission::Exec(p) => format!(
                "run the program '{p}' with any arguments  [HIGH RISK: '{p}' runs outside the sandbox]"
            ),
        }
    }

    /// Does this grant allow an HTTP request to `url`?
    pub fn allows_url(&self, url: &url::Url) -> bool {
        let Permission::Net { host, port } = self else { return false };
        let (Some(h), Some(p)) = (url.host_str(), url.port_or_known_default()) else { return false };
        if !matches!(url.scheme(), "http" | "https") || !h.eq_ignore_ascii_case(host) {
            return false;
        }
        match port {
            Some(want) => p == *want,
            None => p == 80 || p == 443,
        }
    }
}

fn pretty_dir(d: &str) -> String {
    if d == "$CWD" { "the current directory (wherever you run the command)".into() } else { d.to_string() }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Permission::Env(v) => write!(f, "env:{v}"),
            Permission::FsRead(d) => write!(f, "fs:read:{d}"),
            Permission::FsWrite(d) => write!(f, "fs:write:{d}"),
            Permission::Net { host, port: Some(p) } => write!(f, "net:{host}:{p}"),
            Permission::Net { host, port: None } => write!(f, "net:{host}"),
            Permission::Exec(p) => write!(f, "exec:{p}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }

    #[test]
    fn parse_roundtrip() {
        for s in ["env:USER", "fs:read:$CWD", "fs:write:/tmp/x", "net:api.example.com", "net:127.0.0.1:8765", "exec:git"] {
            assert_eq!(Permission::parse(s).unwrap().to_string(), s);
        }
    }

    #[test]
    fn parse_rejects_bad_input() {
        for s in ["env:", "fs:read:relative", "fs:exec:/x", "net:*.example.com", "net:h:notaport", "exec:/bin/sh", "disk:/"] {
            assert!(Permission::parse(s).is_err(), "should reject {s}");
        }
    }

    #[test]
    fn net_matching() {
        let p = Permission::parse("net:127.0.0.1:8765").unwrap();
        assert!(p.allows_url(&url("http://127.0.0.1:8765/x")));
        assert!(!p.allows_url(&url("http://127.0.0.1:9999/x")));
        assert!(!p.allows_url(&url("http://localhost:8765/x")));
        assert!(!p.allows_url(&url("file:///etc/passwd")));
        let d = Permission::parse("net:example.com").unwrap();
        assert!(d.allows_url(&url("https://EXAMPLE.com/")));
        assert!(!d.allows_url(&url("https://example.com:8443/")));
        assert!(!d.allows_url(&url("https://evil.example.com/")));
        assert!(!d.allows_url(&url("https://example.com.evil.net/")));
    }
}
