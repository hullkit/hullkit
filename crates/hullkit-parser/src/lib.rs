//! Flag and argument parser.
//!
//! Parses a command line against a command's declarations in its plugin manifest, before any
//! plugin code loads: flag syntax, value types and options, environment fallbacks, defaults,
//! required flags and arguments, `exclusive` and `depends-on`, and `--help` and `--json`. The
//! result maps directly onto the `invocation` record of the `hullkit:plugin` contract.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use hullkit_parser::{Value, parse};
//!
//! let manifest = hullkit_manifest::parse_json(r#"{
//!     "schema": 1, "name": "deploy", "publisher": "acme", "version": "1.0.0",
//!     "description": "Deploy Acme services.", "api": "^0.1",
//!     "commands": [{
//!         "id": "deploy", "summary": "Deploy",
//!         "flags": [{ "name": "env", "char": "e", "type": "enum", "summary": "Target",
//!                     "options": ["staging", "prod"], "required": true }],
//!         "args": [{ "name": "service", "type": "string" }]
//!     }]
//! }"#)?;
//! let command = &manifest.commands[0];
//!
//! let parsed = parse(command, &["-e", "prod", "api"], |_| None)?;
//! assert_eq!(parsed.flag("env").map(|f| &f.values[..]), Some(&[Value::Text("prod".into())][..]));
//! assert_eq!(parsed.arg("service").map(|a| &a.values[..]), Some(&[Value::Text("api".into())][..]));
//!
//! let error = parse(command, &["--envv", "prod"], |_| None).unwrap_err();
//! assert_eq!(error.to_string(), "unknown flag --envv; did you mean --env?");
//! # Ok(())
//! # }
//! ```
//!
//! # Syntax
//!
//! - Long flags: `--name value` or `--name=value`. Short flags: `-n value`, `-n=value` or
//!   `-nvalue`. Short booleans combine: `-abc`.
//! - A separate value may not start with `-` unless it is a negative number or a lone `-`; write
//!   `--name=-x` instead. This stops `--env --force` from silently taking `--force` as the value.
//! - Boolean flags take no value. `--no-<name>` sets `false` when the flag has `allow-no`.
//! - `--` ends flags; everything after it is positional.
//! - `--help` or `-h` anywhere before `--` returns [`Parsed::help`] without checking anything
//!   else. `--json` is accepted only when the command declares `json`.
//!
//! # Values
//!
//! Precedence is command line, then the flag's `env` variable (unset or empty means absent),
//! then the manifest default. Absent boolean flags are `false`. Durations are `<number><unit>`
//! parts with units `ms`, `s`, `m`, `h` and `d`, such as `1h30m`, delivered in milliseconds.
//!
//! A flag counts as given for `required`, `exclusive` and `depends-on` when it came from the
//! command line or the environment, except a boolean set to `false`.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** The result owns its strings and lists. Input is capped at
//! [`MAX_ARGV`] entries and [`MAX_ARGV_BYTES`] bytes before anything is parsed. See
//! `docs/rust-guidelines.md`.

mod error;
mod suggest;
mod value;

pub use error::{Source, Target, UsageError};
pub use value::Value;

use hullkit_manifest::{Command, Flag, ValueType};

/// Exit code for usage errors.
pub const USAGE_EXIT_CODE: u8 = 2;

/// Most argv entries accepted after the command id.
pub const MAX_ARGV: usize = 4096;

/// Most argv bytes accepted after the command id.
pub const MAX_ARGV_BYTES: usize = 1024 * 1024;

/// A parsed command line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    /// Flags with a value, in declaration order. Boolean flags are always present.
    pub flags: Vec<FlagValue>,
    /// Arguments with a value, in declaration order.
    pub args: Vec<ArgValue>,
    /// Positional values beyond the declared arguments of a non-strict command, unparsed.
    pub rest: Vec<String>,
    /// `--help` or `-h` was given. Nothing else was parsed or checked.
    pub help: bool,
    /// `--json` was given.
    pub json: bool,
}

impl Parsed {
    /// The flag named `name`, if it has a value.
    #[must_use]
    pub fn flag(&self, name: &str) -> Option<&FlagValue> {
        self.flags.iter().find(|flag| flag.name == name)
    }

    /// The argument named `name`, if it has a value.
    #[must_use]
    pub fn arg(&self, name: &str) -> Option<&ArgValue> {
        self.args.iter().find(|arg| arg.name == name)
    }
}

/// A flag's values.
#[derive(Clone, Debug, PartialEq)]
pub struct FlagValue {
    /// The flag's long name.
    pub name: String,
    /// The values, in command-line order. One unless the flag is `multiple`.
    pub values: Vec<Value>,
    /// Where the values came from.
    pub source: Source,
}

/// An argument's values.
#[derive(Clone, Debug, PartialEq)]
pub struct ArgValue {
    /// The argument's name.
    pub name: String,
    /// The values. One unless the argument is `multiple`.
    pub values: Vec<Value>,
    /// Where the values came from: the command line or the default.
    pub source: Source,
}

/// Parses `argv`, the words after the command id, against `command`. `env` looks up
/// environment variables for flags that declare one.
///
/// `command` should come from a validated manifest.
///
/// # Errors
///
/// Returns the first [`UsageError`] found. Syntax and value errors come in command-line order,
/// then missing flags, then argument errors, then `exclusive` and `depends-on`.
pub fn parse<S: AsRef<str>>(
    command: &Command,
    argv: &[S],
    env: impl Fn(&str) -> Option<String>,
) -> Result<Parsed, UsageError> {
    let bytes = argv.iter().map(|word| word.as_ref().len()).sum::<usize>();
    if argv.len() > MAX_ARGV || bytes > MAX_ARGV_BYTES {
        return Err(UsageError::TooLong {
            count: argv.len(),
            bytes,
        });
    }
    let words = || argv.iter().map(AsRef::as_ref);
    if words()
        .take_while(|&word| word != "--")
        .any(|word| word == "--help" || word == "-h")
    {
        return Ok(Parsed {
            help: true,
            ..Parsed::default()
        });
    }

    let mut scan = Scan::new(command);
    let mut words = words().peekable();
    while let Some(word) = words.next() {
        if scan.after_separator {
            scan.positionals.push(word);
        } else if word == "--" {
            scan.after_separator = true;
        } else if let Some(body) = word.strip_prefix("--") {
            scan.long(body, &mut words)?;
        } else if word.starts_with('-') && word.len() > 1 && !scan.is_negative_number(word) {
            scan.short(word, &mut words)?;
        } else {
            scan.positionals.push(word);
        }
    }

    let flags = resolve_flags(command, scan.given, &env)?;
    let (arg_values, rest) = assign_args(command, &scan.positionals)?;
    check_relations(command, &flags)?;
    Ok(Parsed {
        flags,
        args: arg_values,
        rest,
        help: false,
        json: scan.json,
    })
}

/// Command-line state while scanning words.
struct Scan<'c, 'w> {
    command: &'c Command,
    /// Command-line values per declared flag, by index.
    given: Vec<Option<Vec<Value>>>,
    positionals: Vec<&'w str>,
    json: bool,
    after_separator: bool,
}

impl<'c, 'w> Scan<'c, 'w> {
    fn new(command: &'c Command) -> Self {
        Self {
            command,
            given: vec![None; command.flags.len()],
            positionals: Vec::new(),
            json: false,
            after_separator: false,
        }
    }

    /// `-5` or `-.5` is a value, not a flag, unless a flag uses that character.
    fn is_negative_number(&self, word: &str) -> bool {
        let mut chars = word.chars().skip(1);
        let first = chars.next();
        let numeric = match first {
            Some(c) if c.is_ascii_digit() => true,
            Some('.') => chars.next().is_some_and(|c| c.is_ascii_digit()),
            _ => false,
        };
        numeric && !self.command.flags.iter().any(|flag| flag.char == first)
    }

    fn long(
        &mut self,
        body: &str,
        words: &mut std::iter::Peekable<impl Iterator<Item = &'w str>>,
    ) -> Result<(), UsageError> {
        let (name, inline) = match body.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (body, None),
        };
        if name == "json" {
            return self.json(inline);
        }
        if let Some(index) = self.command.flags.iter().position(|f| f.name == name) {
            return self.flag_value(index, inline, words);
        }
        if let Some(index) = name.strip_prefix("no-").and_then(|base| {
            self.command
                .flags
                .iter()
                .position(|f| f.name == base && f.allow_no && f.value_type == ValueType::Boolean)
        }) {
            if inline.is_some() {
                return Err(UsageError::UnexpectedValue {
                    target: Target::Flag(name.to_owned()),
                });
            }
            return self.record(index, Value::Boolean(false));
        }
        Err(UsageError::UnknownFlag {
            flag: format!("--{name}"),
            suggestion: self.suggest(name),
        })
    }

    fn short(
        &mut self,
        word: &str,
        words: &mut std::iter::Peekable<impl Iterator<Item = &'w str>>,
    ) -> Result<(), UsageError> {
        let cluster = word.get(1..).unwrap_or_default();
        for (offset, c) in cluster.char_indices() {
            let Some(index) = self.command.flags.iter().position(|f| f.char == Some(c)) else {
                return Err(UsageError::UnknownFlag {
                    flag: format!("-{c}"),
                    suggestion: None,
                });
            };
            let rest = cluster.get(offset + c.len_utf8()..).unwrap_or_default();
            if self.flag(index).value_type == ValueType::Boolean {
                if rest.starts_with('=') {
                    return Err(self.unexpected_value(index));
                }
                self.record(index, Value::Boolean(true))?;
                continue;
            }
            let rest = rest.strip_prefix('=').unwrap_or(rest);
            let inline = (!rest.is_empty() || cluster.contains('=')).then_some(rest);
            return self.flag_value(index, inline, words);
        }
        Ok(())
    }

    fn json(&mut self, inline: Option<&str>) -> Result<(), UsageError> {
        let target = Target::Flag("json".to_owned());
        if inline.is_some() {
            return Err(UsageError::UnexpectedValue { target });
        }
        if !self.command.json {
            return Err(UsageError::JsonNotSupported);
        }
        if self.json {
            return Err(UsageError::Repeated { target });
        }
        self.json = true;
        Ok(())
    }

    /// Reads the value of flag `index`, from `inline` or the next word.
    fn flag_value(
        &mut self,
        index: usize,
        inline: Option<&str>,
        words: &mut std::iter::Peekable<impl Iterator<Item = &'w str>>,
    ) -> Result<(), UsageError> {
        let flag = self.flag(index);
        if flag.value_type == ValueType::Boolean {
            if inline.is_some() {
                return Err(self.unexpected_value(index));
            }
            return self.record(index, Value::Boolean(true));
        }
        let text = match inline {
            Some(text) => text,
            None => match words.peek() {
                Some(&next)
                    if next == "-" || !next.starts_with('-') || self.is_negative_number(next) =>
                {
                    words.next();
                    next
                }
                _ => {
                    return Err(UsageError::MissingValue {
                        target: Target::Flag(flag.name.clone()),
                    });
                }
            },
        };
        let value = value::parse(flag.value_type, &flag.options, text).map_err(|expected| {
            UsageError::InvalidValue {
                target: Target::Flag(flag.name.clone()),
                value: text.to_owned(),
                expected,
                env: None,
            }
        })?;
        self.record(index, value)
    }

    fn record(&mut self, index: usize, value: Value) -> Result<(), UsageError> {
        let multiple = self.flag(index).multiple;
        let target = Target::Flag(self.flag(index).name.clone());
        match self.given.get_mut(index) {
            Some(Some(values)) if multiple => values.push(value),
            Some(Some(_)) => return Err(UsageError::Repeated { target }),
            Some(slot) => *slot = Some(vec![value]),
            None => {}
        }
        Ok(())
    }

    fn flag(&self, index: usize) -> &'c Flag {
        let flags: &'c [Flag] = &self.command.flags;
        // `index` always comes from a position in `flags`.
        &flags[index]
    }

    fn unexpected_value(&self, index: usize) -> UsageError {
        UsageError::UnexpectedValue {
            target: Target::Flag(self.flag(index).name.clone()),
        }
    }

    fn suggest(&self, name: &str) -> Option<String> {
        // `--no-x` where `x` exists but has no `allow-no`: point at `--x`.
        if let Some(base) = name.strip_prefix("no-")
            && self
                .command
                .flags
                .iter()
                .any(|f| f.name == base && !f.hidden)
        {
            return Some(format!("--{base}"));
        }
        let negations: Vec<String> = self
            .command
            .flags
            .iter()
            .filter(|f| f.allow_no)
            .map(|f| format!("no-{}", f.name))
            .collect();
        let candidates = self
            .command
            .flags
            .iter()
            .filter(|f| !f.hidden)
            .map(|f| f.name.as_str())
            .chain(negations.iter().map(String::as_str))
            .chain(["help"])
            .chain(self.command.json.then_some("json"));
        suggest::closest(name, candidates).map(|s| format!("--{s}"))
    }
}

/// Fills in environment values, defaults and absent booleans, then checks required flags.
fn resolve_flags(
    command: &Command,
    given: Vec<Option<Vec<Value>>>,
    env: &impl Fn(&str) -> Option<String>,
) -> Result<Vec<FlagValue>, UsageError> {
    let mut flags = Vec::with_capacity(command.flags.len());
    for (flag, given) in command.flags.iter().zip(given) {
        let target = || Target::Flag(flag.name.clone());
        let resolved = if let Some(values) = given {
            Some((values, Source::CommandLine))
        } else if let Some((var, text)) = flag.env.as_deref().and_then(|var| {
            env(var)
                .filter(|text| !text.is_empty())
                .map(|text| (var, text))
        }) {
            let value =
                value::parse(flag.value_type, &flag.options, &text).map_err(|expected| {
                    UsageError::InvalidValue {
                        target: target(),
                        value: text.clone(),
                        expected,
                        env: Some(var.to_owned()),
                    }
                })?;
            Some((vec![value], Source::Env))
        } else if let Some(default) = &flag.default {
            let values = value::from_default(flag.value_type, default)
                .ok_or_else(|| UsageError::InvalidDefault { target: target() })?;
            Some((values, Source::Default))
        } else if flag.value_type == ValueType::Boolean {
            Some((vec![Value::Boolean(false)], Source::Default))
        } else {
            None
        };
        if flag.required
            && !resolved
                .as_ref()
                .is_some_and(|(_, source)| *source != Source::Default)
        {
            return Err(UsageError::Missing { target: target() });
        }
        if let Some((values, source)) = resolved {
            flags.push(FlagValue {
                name: flag.name.clone(),
                values,
                source,
            });
        }
    }
    Ok(flags)
}

/// Assigns positional words to declared arguments. Returns the arguments and the extra words.
fn assign_args(
    command: &Command,
    words: &[&str],
) -> Result<(Vec<ArgValue>, Vec<String>), UsageError> {
    let mut args = Vec::with_capacity(command.args.len());
    let mut remaining = words;
    for arg in &command.args {
        let target = || Target::Arg(arg.name.clone());
        let take = if arg.multiple {
            remaining.len()
        } else {
            remaining.len().min(1)
        };
        let (taken, rest) = remaining.split_at(take);
        remaining = rest;
        if taken.is_empty() {
            if arg.required {
                return Err(UsageError::Missing { target: target() });
            }
            if let Some(default) = &arg.default {
                let values = value::from_default(arg.value_type, default)
                    .ok_or_else(|| UsageError::InvalidDefault { target: target() })?;
                args.push(ArgValue {
                    name: arg.name.clone(),
                    values,
                    source: Source::Default,
                });
            }
            continue;
        }
        let values = taken
            .iter()
            .map(|&text| {
                value::parse(arg.value_type, &arg.options, text).map_err(|expected| {
                    UsageError::InvalidValue {
                        target: target(),
                        value: text.to_owned(),
                        expected,
                        env: None,
                    }
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        args.push(ArgValue {
            name: arg.name.clone(),
            values,
            source: Source::CommandLine,
        });
    }
    if command.strict
        && let Some(&extra) = remaining.first()
    {
        return Err(UsageError::UnexpectedArg {
            value: extra.to_owned(),
        });
    }
    Ok((
        args,
        remaining.iter().map(|&word| word.to_owned()).collect(),
    ))
}

/// Checks `exclusive` and `depends-on` among the flags that were given.
fn check_relations(command: &Command, flags: &[FlagValue]) -> Result<(), UsageError> {
    let given = |name: &str| {
        flags.iter().any(|f| {
            f.name == name && f.source != Source::Default && f.values != [Value::Boolean(false)]
        })
    };
    for flag in command.flags.iter().filter(|f| given(&f.name)) {
        let excluded = command
            .flags
            .iter()
            .filter(|other| other.name != flag.name && given(&other.name))
            .find(|other| {
                flag.exclusive.contains(&other.name) || other.exclusive.contains(&flag.name)
            });
        if let Some(other) = excluded {
            return Err(UsageError::Exclusive {
                flag: flag.name.clone(),
                other: other.name.clone(),
            });
        }
        if let Some(needs) = flag.depends_on.iter().find(|needs| !given(needs)) {
            return Err(UsageError::DependsOn {
                flag: flag.name.clone(),
                needs: needs.clone(),
            });
        }
    }
    Ok(())
}
