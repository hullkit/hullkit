//! Permission grammar.
//!
//! Parses and classifies Hullkit permission strings, the values plugins declare in their manifest
//! and users approve at install (see "Permissions and security" in `docs/spec.md`):
//!
//! | Permission | Grants | Risk |
//! | --- | --- | --- |
//! | `env:<VAR>` | Read one environment variable | low |
//! | `config:<key>` | Read one key of the CLI's config | low |
//! | `fs:read:<dir>` | Read files under `<dir>` | low for `$CWD`, otherwise medium |
//! | `fs:write:<dir>` | Read and write files under `<dir>` | medium |
//! | `net:<host>[:<port>]` | HTTPS to that host (port 443 unless given) | medium |
//! | `net:http://<host>:<port>` | Plain HTTP to that host and port | medium |
//! | `net:*.<domain>` | HTTPS to any subdomain of `<domain>` | high |
//! | `secret:<name>` | Read and write one named keychain secret | medium |
//! | `exec:<program>:<subcommand>` | Run `<program>` only with that first argument | medium |
//! | `exec:<program>` | Run `<program>` with any arguments | high |
//! | `host:<interface>` | Use a CLI-specific host interface | set by the CLI author |
//!
//! `<dir>` is `$CWD`, `$HOME/<sub>` or an absolute path. A bare `*` host, `/`, the whole of
//! `$HOME`, and `*.<tld>` wildcards are refused as too broad.
//!
//! ```
//! use hullkit_permissions::{Permission, Risk, Scheme};
//!
//! let permission = Permission::parse("net:api.example.com");
//! assert_eq!(
//!     permission,
//!     Ok(Permission::Net { scheme: Scheme::Https, host: "api.example.com", port: 443 })
//! );
//! assert_eq!(permission.map(Permission::risk), Ok(Risk::Medium));
//! ```
//!
//! # Memory profile
//!
//! **Strict heapless.** This crate is `no_std`, does not link `alloc`, and denies the heap types and
//! macros listed in `clippy.toml`. Parsed values borrow from the input string. See
//! `docs/rust-guidelines.md`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::disallowed_macros, clippy::disallowed_types)]

use core::fmt;

/// Longest permission string accepted, in bytes. Longer input is refused, not truncated.
pub const MAX_LEN: usize = 512;

/// Longest DNS host name, in bytes.
const MAX_HOST_LEN: usize = 253;

/// Longest DNS label, in bytes.
const MAX_LABEL_LEN: usize = 63;

/// A parsed permission. String fields borrow from the input passed to [`Permission::parse`].
///
/// Host names keep the case they were written in; compare them case-insensitively.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Permission<'a> {
    /// `env:<VAR>`: read one environment variable.
    Env(&'a str),
    /// `config:<key>`: read one key of the CLI's config.
    Config(&'a str),
    /// `fs:read:<dir>`: read files under a directory.
    FsRead(Dir<'a>),
    /// `fs:write:<dir>`: read and write files under a directory.
    FsWrite(Dir<'a>),
    /// `net:<host>[:<port>]` or `net:http://<host>:<port>`: requests to one host and port.
    Net {
        /// HTTPS unless the permission names `http://`.
        scheme: Scheme,
        /// The host name or IPv4 address.
        host: &'a str,
        /// The port; 443 when an HTTPS permission names none.
        port: u16,
    },
    /// `net:*.<domain>`: HTTPS to any subdomain of a domain.
    NetSubdomains(&'a str),
    /// `secret:<name>`: read and write one named keychain secret.
    Secret(&'a str),
    /// `exec:<program>` or `exec:<program>:<subcommand>`: run a program found on `PATH`.
    Exec {
        /// A bare program name, never a path.
        program: &'a str,
        /// When present, the only first argument the program may be run with.
        subcommand: Option<&'a str>,
    },
    /// `host:<interface>`: use a CLI-specific host interface.
    Host(&'a str),
}

/// The directory a filesystem permission grants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dir<'a> {
    /// `$CWD`: the directory the command runs in.
    Cwd,
    /// `$HOME/<sub>`: a subdirectory of the user's home directory (the part after `$HOME/`).
    Home(&'a str),
    /// An absolute path: `/...`, or `C:\...` / `C:/...` on Windows.
    Absolute(&'a str),
}

/// The protocol a network permission allows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scheme {
    /// HTTPS, the default.
    Https,
    /// Plain HTTP, only when written as `net:http://<host>:<port>`.
    Http,
}

/// How much a permission exposes, shown to the user at consent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Risk {
    /// Narrow, read-only access.
    Low,
    /// Access to user data, the network, or one program subcommand.
    Medium,
    /// Broad access: any arguments to a program, or a whole domain's subdomains.
    High,
    /// A CLI-specific interface whose risk the CLI author defines.
    HostDefined,
}

/// Why a permission string was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionError {
    /// The string is longer than [`MAX_LEN`].
    TooLong {
        /// Length of the input in bytes.
        len: usize,
        /// The maximum allowed, [`MAX_LEN`].
        max: usize,
    },
    /// The string has no `kind:` prefix.
    MissingKind,
    /// The kind is not one of `env`, `config`, `fs`, `net`, `secret`, `exec` or `host`.
    UnknownKind,
    /// The kind has no value after it.
    MissingValue,
    /// An environment variable, config key, secret or interface name has invalid characters.
    InvalidName,
    /// An `fs` permission is not `fs:read:<dir>` or `fs:write:<dir>` with a valid directory.
    InvalidDir,
    /// The permission is well formed but too broad to grant.
    NotGrantable,
    /// A network host is not a valid host name or IPv4 address.
    InvalidHost,
    /// A port is missing where required, not a number, or zero.
    InvalidPort,
    /// An `exec` program or subcommand is empty, a path, or has invalid characters.
    InvalidProgram,
}

impl fmt::Display for PermissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooLong { len, max } => {
                write!(
                    f,
                    "permission is {len} bytes, longer than the maximum of {max}"
                )
            }
            Self::MissingKind => f.write_str("permission has no `kind:` prefix"),
            Self::UnknownKind => f.write_str("unknown permission kind"),
            Self::MissingValue => f.write_str("permission has no value after its kind"),
            Self::InvalidName => f.write_str("invalid name in permission"),
            Self::InvalidDir => f.write_str("invalid directory in fs permission"),
            Self::NotGrantable => f.write_str("permission is too broad to grant"),
            Self::InvalidHost => f.write_str("invalid host in net permission"),
            Self::InvalidPort => f.write_str("invalid or missing port in net permission"),
            Self::InvalidProgram => f.write_str("invalid program or subcommand in exec permission"),
        }
    }
}

impl core::error::Error for PermissionError {}

impl<'a> Permission<'a> {
    /// Parses a permission string.
    ///
    /// # Errors
    ///
    /// Returns a [`PermissionError`] describing the first problem found. Input longer than
    /// [`MAX_LEN`] is refused with [`PermissionError::TooLong`] before any other check.
    pub fn parse(input: &'a str) -> Result<Self, PermissionError> {
        if input.len() > MAX_LEN {
            return Err(PermissionError::TooLong {
                len: input.len(),
                max: MAX_LEN,
            });
        }
        let (kind, value) = input.split_once(':').ok_or(PermissionError::MissingKind)?;
        if value.is_empty() {
            return Err(PermissionError::MissingValue);
        }
        match kind {
            "env" => Ok(Self::Env(env_name(value)?)),
            "config" => Ok(Self::Config(key_name(value)?)),
            "secret" => Ok(Self::Secret(key_name(value)?)),
            "host" => Ok(Self::Host(interface_name(value)?)),
            "fs" => parse_fs(value),
            "net" => parse_net(value),
            "exec" => parse_exec(value),
            _ => Err(PermissionError::UnknownKind),
        }
    }

    /// How much this permission exposes, as shown to the user at consent.
    #[must_use]
    pub fn risk(self) -> Risk {
        match self {
            Self::Env(_) | Self::Config(_) | Self::FsRead(Dir::Cwd) => Risk::Low,
            Self::FsRead(_)
            | Self::FsWrite(_)
            | Self::Net { .. }
            | Self::Secret(_)
            | Self::Exec {
                subcommand: Some(_),
                ..
            } => Risk::Medium,
            Self::NetSubdomains(_)
            | Self::Exec {
                subcommand: None, ..
            } => Risk::High,
            Self::Host(_) => Risk::HostDefined,
        }
    }
}

/// Writes the canonical form, which [`Permission::parse`] reads back to an equal value.
impl fmt::Display for Permission<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Env(name) => write!(f, "env:{name}"),
            Self::Config(key) => write!(f, "config:{key}"),
            Self::FsRead(dir) => write!(f, "fs:read:{dir}"),
            Self::FsWrite(dir) => write!(f, "fs:write:{dir}"),
            Self::Net {
                scheme: Scheme::Https,
                host,
                port: 443,
            } => write!(f, "net:{host}"),
            Self::Net {
                scheme: Scheme::Https,
                host,
                port,
            } => write!(f, "net:{host}:{port}"),
            Self::Net {
                scheme: Scheme::Http,
                host,
                port,
            } => write!(f, "net:http://{host}:{port}"),
            Self::NetSubdomains(domain) => write!(f, "net:*.{domain}"),
            Self::Secret(name) => write!(f, "secret:{name}"),
            Self::Exec {
                program,
                subcommand: None,
            } => write!(f, "exec:{program}"),
            Self::Exec {
                program,
                subcommand: Some(sub),
            } => write!(f, "exec:{program}:{sub}"),
            Self::Host(interface) => write!(f, "host:{interface}"),
        }
    }
}

impl fmt::Display for Dir<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Cwd => f.write_str("$CWD"),
            Self::Home(sub) => write!(f, "$HOME/{sub}"),
            Self::Absolute(path) => f.write_str(path),
        }
    }
}

/// `[A-Za-z_][A-Za-z0-9_]*`
fn env_name(value: &str) -> Result<&str, PermissionError> {
    let mut bytes = value.bytes();
    let first_ok = bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
    if first_ok && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        Ok(value)
    } else {
        Err(PermissionError::InvalidName)
    }
}

/// Config keys and secret names: `[A-Za-z0-9._-]+`.
fn key_name(value: &str) -> Result<&str, PermissionError> {
    if value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        Ok(value)
    } else {
        Err(PermissionError::InvalidName)
    }
}

/// WIT interface names such as `acme:cli/auth@1`: printable ASCII without spaces.
fn interface_name(value: &str) -> Result<&str, PermissionError> {
    if value.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(value)
    } else {
        Err(PermissionError::InvalidName)
    }
}

fn parse_fs(value: &str) -> Result<Permission<'_>, PermissionError> {
    let (mode, dir) = value.split_once(':').ok_or(PermissionError::InvalidDir)?;
    let dir = parse_dir(dir)?;
    match mode {
        "read" => Ok(Permission::FsRead(dir)),
        "write" => Ok(Permission::FsWrite(dir)),
        _ => Err(PermissionError::InvalidDir),
    }
}

fn parse_dir(dir: &str) -> Result<Dir<'_>, PermissionError> {
    if has_parent_segment(dir) {
        return Err(PermissionError::InvalidDir);
    }
    if dir == "$CWD" {
        return Ok(Dir::Cwd);
    }
    if dir == "$HOME" || dir == "$HOME/" {
        return Err(PermissionError::NotGrantable);
    }
    if let Some(sub) = dir.strip_prefix("$HOME/") {
        return Ok(Dir::Home(sub));
    }
    if is_filesystem_root(dir) {
        return Err(PermissionError::NotGrantable);
    }
    if dir.starts_with('/') || is_windows_absolute(dir) {
        return Ok(Dir::Absolute(dir));
    }
    Err(PermissionError::InvalidDir)
}

/// A `..` segment could climb out of the granted directory.
fn has_parent_segment(dir: &str) -> bool {
    dir.split(['/', '\\']).any(|segment| segment == "..")
}

/// `/`, `C:\` or `C:/`.
fn is_filesystem_root(dir: &str) -> bool {
    dir == "/" || (dir.len() == 3 && is_windows_absolute(dir))
}

/// `C:\...` or `C:/...`.
fn is_windows_absolute(dir: &str) -> bool {
    let bytes = dir.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn parse_net(value: &str) -> Result<Permission<'_>, PermissionError> {
    if value == "*" {
        return Err(PermissionError::NotGrantable);
    }
    if let Some(domain) = value.strip_prefix("*.") {
        let domain = host(domain)?;
        // `*.com` would cover a whole top-level domain.
        if !domain.contains('.') {
            return Err(PermissionError::NotGrantable);
        }
        return Ok(Permission::NetSubdomains(domain));
    }
    if let Some(rest) = value.strip_prefix("http://") {
        let (name, port_text) = rest.rsplit_once(':').ok_or(PermissionError::InvalidPort)?;
        return Ok(Permission::Net {
            scheme: Scheme::Http,
            host: host(name)?,
            port: port(port_text)?,
        });
    }
    if value.contains("://") {
        return Err(PermissionError::InvalidHost);
    }
    match value.rsplit_once(':') {
        Some((name, port_text)) => Ok(Permission::Net {
            scheme: Scheme::Https,
            host: host(name)?,
            port: port(port_text)?,
        }),
        None => Ok(Permission::Net {
            scheme: Scheme::Https,
            host: host(value)?,
            port: 443,
        }),
    }
}

/// A DNS host name or IPv4 address: dot-separated labels of `[A-Za-z0-9-]`, 1 to 63 bytes each,
/// not starting or ending with `-`, at most 253 bytes in total.
fn host(name: &str) -> Result<&str, PermissionError> {
    let valid_label = |label: &str| {
        (1..=MAX_LABEL_LEN).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if (1..=MAX_HOST_LEN).contains(&name.len()) && name.split('.').all(valid_label) {
        Ok(name)
    } else {
        Err(PermissionError::InvalidHost)
    }
}

fn port(text: &str) -> Result<u16, PermissionError> {
    match text.parse::<u16>() {
        Ok(0) | Err(_) => Err(PermissionError::InvalidPort),
        Ok(port) => Ok(port),
    }
}

fn parse_exec(value: &str) -> Result<Permission<'_>, PermissionError> {
    let (program, subcommand) = match value.split_once(':') {
        Some((program, sub)) => (program, Some(program_name(sub)?)),
        None => (value, None),
    };
    Ok(Permission::Exec {
        program: program_name(program)?,
        subcommand,
    })
}

/// Bare program names and subcommands: `[A-Za-z0-9._-]+`, not starting with `-` or `.`.
fn program_name(name: &str) -> Result<&str, PermissionError> {
    let valid = !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if valid {
        Ok(name)
    } else {
        Err(PermissionError::InvalidProgram)
    }
}
