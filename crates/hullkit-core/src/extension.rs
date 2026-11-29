//! Host extensions: native commands, such as `plugins`, that use the host's public API.

use hullkit_manifest::Manifest;
use hullkit_parser::Parsed;
use hullkit_runtime::wit::output::Channel;
use hullkit_runtime::wit::prompt::PromptError;
use hullkit_runtime::{Answer, Prompt, Services};

use crate::Host;

/// A native extension of the host. Its commands are declared with a manifest, so they are
/// routed, parsed and shown in help like plugin commands, and they take precedence over every
/// plugin. They run in the host process with full access to the [`Host`].
pub trait Extension: Send + Sync + std::fmt::Debug {
    /// The extension's commands. The publisher, name and version identify the extension.
    fn manifest(&self) -> &Manifest;

    /// Runs one of the extension's commands, by id, with its parsed flags and arguments.
    /// Returns the exit code.
    fn run(&self, context: &mut ExtensionContext<'_>, command: &str, parsed: &Parsed) -> u8;
}

/// What an extension command can use: the host, the console and the environment.
pub struct ExtensionContext<'h> {
    pub(crate) host: &'h mut Host,
    pub(crate) out: Box<dyn Services>,
}

impl std::fmt::Debug for ExtensionContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtensionContext")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

impl ExtensionContext<'_> {
    /// The host, to install and remove plugins or change grants.
    pub fn host(&mut self) -> &mut Host {
        self.host
    }

    /// Writes to standard output.
    pub fn print(&mut self, text: &str) {
        self.out.write(Channel::Stdout, text.as_bytes());
    }

    /// Writes to standard error.
    pub fn eprint(&mut self, text: &str) {
        self.out.write(Channel::Stderr, text.as_bytes());
    }

    /// Whether a person can answer prompts.
    #[must_use]
    pub fn interactive(&self) -> bool {
        self.host.console.interactive
    }

    /// Reads an environment variable through the console. Empty counts as unset.
    #[must_use]
    pub fn env(&self, name: &str) -> Option<String> {
        self.out.env(name).filter(|v| !v.is_empty())
    }

    /// Asks the user a question.
    ///
    /// # Errors
    ///
    /// Returns `non-interactive` when no person can answer, or why there is no answer.
    pub fn prompt(&mut self, prompt: Prompt) -> Result<Answer, PromptError> {
        if !self.interactive() {
            return Err(PromptError::NonInteractive);
        }
        self.out.prompt(prompt)
    }
}
