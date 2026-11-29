//! The host side of the `hullkit:plugin` interfaces, with permission checks.

use std::path::PathBuf;
use std::time::Instant;

use wasmtime::component::{Resource, ResourceTable};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpView};

use crate::grants::Grants;
use crate::http::HttpHooks;
use crate::services::{Answer, Prompt, SecretOp, Services};
use crate::wit::config::ConfigError;
use crate::wit::log::Level;
use crate::wit::output::{Channel, Color, Style};
use crate::wit::process::{Command, Completed, ProcessError};
use crate::wit::prompt::PromptError;
use crate::wit::secrets::SecretError;
use crate::wit::{config, host, log, output, process, prompt, secrets, types};
use crate::{config_store, process as run_process};

/// Largest JSON result a plugin may set, in bytes.
pub const MAX_JSON_RESULT: usize = 16 * 1024 * 1024;

/// A spinner created by the plugin.
#[derive(Debug)]
pub struct Spinner {
    message: String,
}

/// The state of one plugin call.
pub(crate) struct State {
    pub(crate) wasi: WasiCtx,
    pub(crate) table: ResourceTable,
    pub(crate) http: WasiHttpCtx,
    pub(crate) http_hooks: HttpHooks,
    pub(crate) limiter: Limiter,
    pub(crate) services: Box<dyn Services>,
    pub(crate) grants: Grants,
    pub(crate) plugin: String,
    pub(crate) cwd: PathBuf,
    pub(crate) config_file: PathBuf,
    pub(crate) cli_name: String,
    pub(crate) cli_version: String,
    pub(crate) color: bool,
    pub(crate) interactive: bool,
    pub(crate) json: bool,
    pub(crate) log_level: Level,
    pub(crate) deadline: Instant,
    pub(crate) json_result: Option<String>,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl WasiHttpView for State {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.http,
            table: &mut self.table,
            hooks: &mut self.http_hooks,
        }
    }
}

/// Enforces the memory limit and records when it was hit.
pub(crate) struct Limiter {
    pub(crate) max_memory: usize,
    pub(crate) hit: bool,
}

/// Most tables and table elements a plugin may have; generous, but bounded.
const MAX_TABLE_ELEMENTS: usize = 1_000_000;

impl wasmtime::ResourceLimiter for Limiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.max_memory {
            self.hit = true;
            return Ok(false);
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(desired <= MAX_TABLE_ELEMENTS)
    }
}

impl State {
    fn write(&mut self, channel: Channel, text: &str) {
        if self.json && channel == Channel::Stdout {
            return;
        }
        self.services.write(channel, text.as_bytes());
    }
}

const fn level_rank(level: Level) -> u8 {
    match level {
        Level::Trace => 0,
        Level::Debug => 1,
        Level::Info => 2,
        Level::Warn => 3,
        Level::Error => 4,
    }
}

const fn level_name(level: Level) -> &'static str {
    match level {
        Level::Trace => "trace",
        Level::Debug => "debug",
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
    }
}

/// ANSI escapes for a style, or empty when nothing is set.
fn ansi(style: Style) -> String {
    let mut codes: Vec<&str> = Vec::new();
    if style.bold {
        codes.push("1");
    }
    if style.dim {
        codes.push("2");
    }
    if style.italic {
        codes.push("3");
    }
    if style.underline {
        codes.push("4");
    }
    if let Some(color) = style.color {
        codes.push(match color {
            Color::Black => "30",
            Color::Red => "31",
            Color::Green => "32",
            Color::Yellow => "33",
            Color::Blue => "34",
            Color::Magenta => "35",
            Color::Cyan => "36",
            Color::White => "37",
        });
    }
    if codes.is_empty() {
        String::new()
    } else {
        format!("\x1b[{}m", codes.join(";"))
    }
}

/// Aligns a table: columns padded to their widest cell, short rows padded with blanks.
fn render_table(headers: &[String], rows: &[Vec<String>], color: bool) -> String {
    let columns = rows
        .iter()
        .map(Vec::len)
        .chain([headers.len()])
        .max()
        .unwrap_or(0);
    let cell = |row: &[String], i: usize| row.get(i).map_or("", String::as_str).to_owned();
    let mut widths = vec![0; columns];
    for row in std::iter::once(headers).chain(rows.iter().map(Vec::as_slice)) {
        for (i, width) in widths.iter_mut().enumerate() {
            *width = (*width).max(cell(row, i).chars().count());
        }
    }
    let line = |row: &[String]| {
        let cells: Vec<String> = widths
            .iter()
            .enumerate()
            .map(|(i, width)| format!("{:width$}", cell(row, i)))
            .collect();
        let mut text = cells.join("  ").trim_end().to_owned();
        text.push('\n');
        text
    };
    let mut out = String::new();
    if !headers.is_empty() {
        let header = line(headers);
        if color {
            out.push_str("\x1b[1m");
            out.push_str(header.trim_end());
            out.push_str("\x1b[0m\n");
        } else {
            out.push_str(&header);
        }
    }
    for row in rows {
        out.push_str(&line(row));
    }
    out
}

impl types::Host for State {}

impl output::Host for State {
    fn write(&mut self, channel: Channel, text: String) -> wasmtime::Result<()> {
        State::write(self, channel, &text);
        Ok(())
    }

    fn write_styled(
        &mut self,
        channel: Channel,
        text: String,
        style: Style,
    ) -> wasmtime::Result<()> {
        let codes = if self.color {
            ansi(style)
        } else {
            String::new()
        };
        if codes.is_empty() {
            State::write(self, channel, &text);
        } else {
            State::write(self, channel, &format!("{codes}{text}\x1b[0m"));
        }
        Ok(())
    }

    fn table(&mut self, headers: Vec<String>, rows: Vec<Vec<String>>) -> wasmtime::Result<()> {
        let text = render_table(&headers, &rows, self.color);
        State::write(self, Channel::Stdout, &text);
        Ok(())
    }

    fn set_json_result(&mut self, json: String) -> wasmtime::Result<Result<(), String>> {
        if json.len() > MAX_JSON_RESULT {
            return Ok(Err(format!(
                "the JSON result is larger than {MAX_JSON_RESULT} bytes"
            )));
        }
        Ok(match serde_json::from_str::<serde_json::Value>(&json) {
            Ok(_) => {
                self.json_result = Some(json);
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        })
    }
}

impl output::HostSpinner for State {
    fn new(&mut self, message: String) -> wasmtime::Result<Resource<Spinner>> {
        if self.interactive {
            State::write(self, Channel::Stderr, &format!("{message}...\n"));
        }
        Ok(self.table.push(Spinner { message })?)
    }

    fn set_message(&mut self, spinner: Resource<Spinner>, message: String) -> wasmtime::Result<()> {
        let interactive = self.interactive;
        let spinner = self.table.get_mut(&spinner)?;
        if interactive && spinner.message != message {
            spinner.message.clone_from(&message);
            State::write(self, Channel::Stderr, &format!("{message}...\n"));
        }
        Ok(())
    }

    fn finish(
        &mut self,
        _spinner: Resource<Spinner>,
        message: Option<String>,
    ) -> wasmtime::Result<()> {
        if let Some(message) = message {
            State::write(self, Channel::Stderr, &format!("{message}\n"));
        }
        Ok(())
    }

    fn drop(&mut self, spinner: Resource<Spinner>) -> wasmtime::Result<()> {
        self.table.delete(spinner)?;
        Ok(())
    }
}

impl prompt::Host for State {
    fn text(
        &mut self,
        message: String,
        default_value: Option<String>,
    ) -> wasmtime::Result<Result<String, PromptError>> {
        Ok(self
            .ask(Prompt::Text {
                message,
                default: default_value,
            })
            .and_then(|a| match a {
                Answer::Text(text) => Ok(text),
                _ => Err(PromptError::Cancelled),
            }))
    }

    fn password(&mut self, message: String) -> wasmtime::Result<Result<String, PromptError>> {
        Ok(self
            .ask(Prompt::Password { message })
            .and_then(|a| match a {
                Answer::Text(text) => Ok(text),
                _ => Err(PromptError::Cancelled),
            }))
    }

    fn confirm(
        &mut self,
        message: String,
        default_value: bool,
    ) -> wasmtime::Result<Result<bool, PromptError>> {
        Ok(self
            .ask(Prompt::Confirm {
                message,
                default: default_value,
            })
            .and_then(|a| match a {
                Answer::Yes(yes) => Ok(yes),
                _ => Err(PromptError::Cancelled),
            }))
    }

    fn select(
        &mut self,
        message: String,
        choices: Vec<String>,
        default_index: Option<u32>,
    ) -> wasmtime::Result<Result<u32, PromptError>> {
        if choices.is_empty() {
            return Ok(Err(PromptError::Cancelled));
        }
        let count = choices.len();
        Ok(self
            .ask(Prompt::Select {
                message,
                choices,
                default: default_index,
            })
            .and_then(|a| match a {
                Answer::Index(i) if usize::try_from(i).is_ok_and(|i| i < count) => Ok(i),
                _ => Err(PromptError::Cancelled),
            }))
    }
}

impl State {
    fn ask(&mut self, prompt: Prompt) -> Result<Answer, PromptError> {
        if !self.interactive {
            return Err(PromptError::NonInteractive);
        }
        self.services.prompt(prompt)
    }
}

impl log::Host for State {
    fn log(&mut self, level: Level, message: String) -> wasmtime::Result<()> {
        if level_rank(level) >= level_rank(self.log_level) {
            let line = format!("{}: {}: {message}\n", level_name(level), self.plugin);
            State::write(self, Channel::Stderr, &line);
        }
        Ok(())
    }
}

impl config::Host for State {
    fn get(&mut self, key: String) -> wasmtime::Result<Result<Option<String>, ConfigError>> {
        Ok(config_store::get(&self.config_file, &key))
    }

    fn set(&mut self, key: String, value: String) -> wasmtime::Result<Result<(), ConfigError>> {
        Ok(config_store::set(&self.config_file, &key, &value))
    }

    fn delete(&mut self, key: String) -> wasmtime::Result<Result<(), ConfigError>> {
        Ok(config_store::delete(&self.config_file, &key))
    }

    fn cli_value(&mut self, key: String) -> wasmtime::Result<Result<Option<String>, ConfigError>> {
        if !self.grants.config(&key) {
            return Ok(Err(ConfigError::Denied(format!("config:{key}"))));
        }
        Ok(Ok(self.services.cli_value(&key)))
    }
}

impl State {
    fn secret(&mut self, name: &str, op: SecretOp<'_>) -> Result<Option<String>, SecretError> {
        if !self.grants.secret(name) {
            return Err(SecretError::Denied(format!("secret:{name}")));
        }
        self.services.secret(op)
    }
}

impl secrets::Host for State {
    fn get(&mut self, name: String) -> wasmtime::Result<Result<Option<String>, SecretError>> {
        Ok(self.secret(&name, SecretOp::Get(&name)))
    }

    fn set(&mut self, name: String, value: String) -> wasmtime::Result<Result<(), SecretError>> {
        Ok(self.secret(&name, SecretOp::Set(&name, &value)).map(|_| ()))
    }

    fn delete(&mut self, name: String) -> wasmtime::Result<Result<(), SecretError>> {
        Ok(self.secret(&name, SecretOp::Delete(&name)).map(|_| ()))
    }
}

impl process::Host for State {
    fn run(&mut self, command: Command) -> wasmtime::Result<Result<Completed, ProcessError>> {
        let first = command.args.first().map(String::as_str);
        if !self.grants.exec(&command.program, first) {
            let needed = match first {
                Some(first) => format!("exec:{}:{first}", command.program),
                None => format!("exec:{}", command.program),
            };
            return Ok(Err(ProcessError::Denied(needed)));
        }
        Ok(run_process::run(command, &self.cwd, self.deadline))
    }
}

impl host::Host for State {
    fn info(&mut self) -> wasmtime::Result<host::HostInfo> {
        Ok(host::HostInfo {
            cli_name: self.cli_name.clone(),
            cli_version: self.cli_version.clone(),
            contract_version: hullkit_wit::PACKAGE_VERSION.to_owned(),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ansi, render_table};
    use crate::wit::output::{Color, Style};

    #[test]
    fn tables_align_and_pad() {
        let table = render_table(
            &["name".into(), "status".into()],
            &[vec!["api".into(), "healthy".into()], vec!["worker".into()]],
            false,
        );
        assert_eq!(table, "name    status\napi     healthy\nworker\n");
    }

    #[test]
    fn styles() {
        let plain = Style {
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            color: None,
        };
        assert_eq!(ansi(plain), "");
        assert_eq!(
            ansi(Style {
                bold: true,
                color: Some(Color::Red),
                ..plain
            }),
            "\x1b[1;31m"
        );
    }
}
