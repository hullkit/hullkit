//! Usage errors.

use std::fmt;

/// Where a value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The command line.
    CommandLine,
    /// The flag's environment variable.
    Env,
    /// The manifest default, or `false` for an absent boolean flag.
    Default,
}

/// A flag (`--name`) or positional argument (`<name>`), for messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A flag, by long name.
    Flag(String),
    /// A positional argument, by name.
    Arg(String),
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Flag(name) => write!(f, "--{name}"),
            Self::Arg(name) => write!(f, "<{name}>"),
        }
    }
}

/// Why a command line was rejected. Every variant is a usage error: the host prints it and exits
/// with [`USAGE_EXIT_CODE`](crate::USAGE_EXIT_CODE) without loading the plugin, except
/// [`UsageError::InvalidDefault`], which is the plugin's fault.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UsageError {
    /// More argv entries or bytes than the parser accepts.
    #[error(
        "the command line is too long: {count} arguments and {bytes} bytes; the limits are {} and {}",
        crate::MAX_ARGV,
        crate::MAX_ARGV_BYTES
    )]
    TooLong {
        /// Number of entries.
        count: usize,
        /// Total bytes.
        bytes: usize,
    },
    /// A flag the command does not declare.
    #[error("unknown flag {flag}{}", did_you_mean(.suggestion.as_deref()))]
    UnknownFlag {
        /// The flag as written, such as `--enviroment` or `-x`.
        flag: String,
        /// The closest declared flag, as `--name`.
        suggestion: Option<String>,
    },
    /// `--json` on a command that does not support it.
    #[error("this command does not support --json")]
    JsonNotSupported,
    /// A flag that needs a value was given without one.
    #[error("{target} needs a value; use {target}=<value> if the value starts with `-`")]
    MissingValue {
        /// The flag.
        target: Target,
    },
    /// A value was attached to a boolean flag, such as `--force=yes`.
    #[error("{target} does not take a value")]
    UnexpectedValue {
        /// The flag.
        target: Target,
    },
    /// A value does not match its type or options.
    #[error("invalid value `{value}` for {target}{}: expected {expected}", from_env(.env.as_deref()))]
    InvalidValue {
        /// The flag or argument.
        target: Target,
        /// The value as given.
        value: String,
        /// What was expected.
        expected: String,
        /// The environment variable the value came from, if any.
        env: Option<String>,
    },
    /// A flag that is not `multiple` was given more than once.
    #[error("{target} was given more than once")]
    Repeated {
        /// The flag.
        target: Target,
    },
    /// A required flag or argument is missing.
    #[error("missing required {}{target}", if matches!(.target, Target::Flag(_)) { "flag " } else { "argument " })]
    Missing {
        /// The flag or argument.
        target: Target,
    },
    /// A positional value beyond the declared arguments of a strict command.
    #[error("unexpected argument `{value}`")]
    UnexpectedArg {
        /// The first extra value.
        value: String,
    },
    /// Two flags that exclude each other were both given.
    #[error("--{flag} cannot be used with --{other}")]
    Exclusive {
        /// The flag that declares the exclusion, or was given first.
        flag: String,
        /// The other flag.
        other: String,
    },
    /// A flag was given without a flag it depends on.
    #[error("--{flag} requires --{needs}")]
    DependsOn {
        /// The flag that was given.
        flag: String,
        /// The flag it needs.
        needs: String,
    },
    /// A manifest default does not match its type. Validated manifests never cause this.
    #[error("the plugin's default for {target} does not match its type")]
    InvalidDefault {
        /// The flag or argument.
        target: Target,
    },
}

impl UsageError {
    /// The exit code for this error: [`USAGE_EXIT_CODE`](crate::USAGE_EXIT_CODE), or 1 for
    /// [`UsageError::InvalidDefault`].
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::InvalidDefault { .. } => 1,
            _ => crate::USAGE_EXIT_CODE,
        }
    }
}

fn did_you_mean(suggestion: Option<&str>) -> String {
    suggestion.map_or_else(String::new, |s| format!("; did you mean {s}?"))
}

fn from_env(env: Option<&str>) -> String {
    env.map_or_else(String::new, |var| format!(" (from ${var})"))
}
