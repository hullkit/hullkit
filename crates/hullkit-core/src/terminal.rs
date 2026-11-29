//! The real terminal: standard streams, the process environment, and line-based prompts.

use std::fmt::Write as _;
use std::io::{BufRead as _, IsTerminal as _, Write as _};

use hullkit_runtime::wit::output::Channel;
use hullkit_runtime::wit::prompt::PromptError;
use hullkit_runtime::{Answer, Prompt, Services};

/// Writes to the process's standard output and error, reads its environment, and asks prompts
/// on standard error with answers read from standard input. Password prompts are not supported
/// yet and report `non-interactive`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Terminal;

impl Terminal {
    /// Whether a person can answer prompts: standard input and error are terminals and `CI` is
    /// not set.
    #[must_use]
    pub fn interactive() -> bool {
        std::io::stdin().is_terminal()
            && std::io::stderr().is_terminal()
            && std::env::var_os("CI").is_none()
    }

    /// Whether output should be colored: standard output is a terminal and `NO_COLOR` is unset.
    #[must_use]
    pub fn color() -> bool {
        std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
    }

    fn ask(question: &str) -> Result<String, PromptError> {
        let mut stderr = std::io::stderr();
        let _ = stderr.write_all(question.as_bytes());
        let _ = stderr.flush();
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => Err(PromptError::Cancelled),
            Ok(_) => Ok(line.trim_end_matches(['\r', '\n']).to_owned()),
        }
    }
}

impl Services for Terminal {
    fn write(&mut self, channel: Channel, bytes: &[u8]) {
        let _ = match channel {
            Channel::Stdout => std::io::stdout().write_all(bytes),
            Channel::Stderr => std::io::stderr().write_all(bytes),
        };
    }

    fn prompt(&mut self, prompt: Prompt) -> Result<Answer, PromptError> {
        match prompt {
            Prompt::Text { message, default } => {
                let hint = default
                    .as_deref()
                    .map_or_else(String::new, |d| format!(" ({d})"));
                let line = Self::ask(&format!("{message}{hint}: "))?;
                Ok(Answer::Text(if line.is_empty() {
                    default.unwrap_or_default()
                } else {
                    line
                }))
            }
            Prompt::Password { .. } => Err(PromptError::NonInteractive),
            Prompt::Confirm { message, default } => loop {
                let hint = if default { "Y/n" } else { "y/N" };
                match Self::ask(&format!("{message} [{hint}] "))?
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "" => return Ok(Answer::Yes(default)),
                    "y" | "yes" => return Ok(Answer::Yes(true)),
                    "n" | "no" => return Ok(Answer::Yes(false)),
                    _ => {}
                }
            },
            Prompt::Select {
                message,
                choices,
                default,
            } => loop {
                let mut question = format!("{message}\n");
                for (i, choice) in choices.iter().enumerate() {
                    let _ = writeln!(question, "  {}) {choice}", i + 1);
                }
                question.push_str("Choose a number: ");
                let line = Self::ask(&question)?;
                if line.is_empty()
                    && let Some(default) = default
                {
                    return Ok(Answer::Index(default));
                }
                if let Ok(n) = line.parse::<u32>()
                    && n >= 1
                    && usize::try_from(n).is_ok_and(|n| n <= choices.len())
                {
                    return Ok(Answer::Index(n - 1));
                }
            },
        }
    }
}
