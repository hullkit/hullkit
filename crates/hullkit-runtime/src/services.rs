//! What the embedding CLI provides to plugins: the terminal, environment, CLI settings, prompts
//! and the keychain.

use std::io::Write as _;

use crate::wit::output::Channel;
use crate::wit::prompt::PromptError;
use crate::wit::secrets::SecretError;

/// A question for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    /// A line of text, with an optional default.
    Text {
        /// The question.
        message: String,
        /// The answer when the user just presses Enter.
        default: Option<String>,
    },
    /// A secret, not echoed.
    Password {
        /// The question.
        message: String,
    },
    /// Yes or no.
    Confirm {
        /// The question.
        message: String,
        /// The answer when the user just presses Enter.
        default: bool,
    },
    /// One of several choices.
    Select {
        /// The question.
        message: String,
        /// The choices, never empty.
        choices: Vec<String>,
        /// The index chosen when the user just presses Enter.
        default: Option<u32>,
    },
}

/// The user's answer, matching the [`Prompt`] kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// For [`Prompt::Text`] and [`Prompt::Password`].
    Text(String),
    /// For [`Prompt::Confirm`].
    Yes(bool),
    /// For [`Prompt::Select`]: the chosen index.
    Index(u32),
}

/// A keychain operation, already permitted by the plugin's grants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretOp<'a> {
    /// Read a secret.
    Get(&'a str),
    /// Store a secret.
    Set(&'a str, &'a str),
    /// Remove a secret.
    Delete(&'a str),
}

/// What the embedding CLI provides. The runtime checks permissions before calling any of these,
/// so implementations only do the work.
pub trait Services: Send {
    /// Writes bytes to standard output or standard error.
    fn write(&mut self, channel: Channel, bytes: &[u8]);

    /// Reads an environment variable of the host process.
    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    /// Reads one of the CLI's settings.
    fn cli_value(&self, _key: &str) -> Option<String> {
        None
    }

    /// Asks the user a question. Only called when the run is interactive.
    ///
    /// # Errors
    ///
    /// Returns why there is no answer.
    fn prompt(&mut self, _prompt: Prompt) -> Result<Answer, PromptError> {
        Err(PromptError::NonInteractive)
    }

    /// Reads, stores or removes a keychain secret. `Get` returns the secret; the others return
    /// `None`.
    ///
    /// # Errors
    ///
    /// Returns why the keychain could not do it.
    fn secret(&mut self, _op: SecretOp<'_>) -> Result<Option<String>, SecretError> {
        Err(SecretError::Unavailable)
    }
}

/// The process's real standard output and standard error and environment, with no prompts and
/// no keychain.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdServices;

impl Services for StdServices {
    fn write(&mut self, channel: Channel, bytes: &[u8]) {
        // Output errors, such as a closed pipe, are not the plugin's to handle.
        let _ = match channel {
            Channel::Stdout => std::io::stdout().write_all(bytes),
            Channel::Stderr => std::io::stderr().write_all(bytes),
        };
    }
}
