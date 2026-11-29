//! Typed manifest declarations, turned into the manifest's JSON at compile time.
//!
//! Every type here is built in `const` context, and [`json_len`] and [`json`] write the JSON
//! with `const fn` code, so the manifest becomes a static byte array in the plugin's binary with
//! no runtime cost. Field names follow the manifest schema in `docs/spec.md`.

/// The `hullkit:plugin` contract requirement the SDK builds against.
pub const API: &str = "^0.1";

/// A flag or argument value type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    /// `true` or `false`.
    Boolean,
    /// Any text.
    String,
    /// A signed 64-bit integer.
    Integer,
    /// A 64-bit float.
    Float,
    /// One of the declared options.
    Enum,
    /// A file system path.
    Path,
    /// A URL.
    Url,
    /// A duration such as `30s`, delivered in milliseconds.
    Duration,
}

impl ValueType {
    const fn name(self) -> &'static str {
        match self {
            Self::Boolean => "boolean",
            Self::String => "string",
            Self::Integer => "integer",
            Self::Float => "float",
            Self::Enum => "enum",
            Self::Path => "path",
            Self::Url => "url",
            Self::Duration => "duration",
        }
    }
}

/// A static default value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DefaultValue {
    /// For boolean flags.
    Bool(bool),
    /// For text, enum, path and URL values.
    Text(&'static str),
    /// For integers, and durations in milliseconds.
    Int(i64),
}

/// A command's stability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Stable.
    Stable,
    /// May change; help marks it.
    Beta,
    /// Scheduled for removal, with what to use instead.
    Deprecated(&'static str),
}

/// A flag.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the manifest's flags"
)]
pub struct Flag {
    /// The long name, without dashes.
    pub name: &'static str,
    /// The one-letter short name.
    pub short: Option<char>,
    /// The value type.
    pub value_type: ValueType,
    /// One line for help.
    pub summary: &'static str,
    /// Must be given.
    pub required: bool,
    /// May be given more than once.
    pub multiple: bool,
    /// The default.
    pub default: Option<DefaultValue>,
    /// Allowed values.
    pub options: &'static [&'static str],
    /// An environment variable that supplies the value.
    pub env: Option<&'static str>,
    /// Flags that cannot be combined with this one.
    pub exclusive: &'static [&'static str],
    /// Flags that must be given with this one.
    pub depends_on: &'static [&'static str],
    /// Boolean flags only: also accept `--no-<name>`.
    pub allow_no: bool,
    /// A heading to group the flag under in help.
    pub help_group: Option<&'static str>,
    /// Leave out of help.
    pub hidden: bool,
}

impl Flag {
    /// A flag of any type.
    #[must_use]
    pub const fn new(name: &'static str, value_type: ValueType, summary: &'static str) -> Self {
        Self {
            name,
            short: None,
            value_type,
            summary,
            required: false,
            multiple: false,
            default: None,
            options: &[],
            env: None,
            exclusive: &[],
            depends_on: &[],
            allow_no: false,
            help_group: None,
            hidden: false,
        }
    }

    /// A boolean flag.
    #[must_use]
    pub const fn boolean(name: &'static str, summary: &'static str) -> Self {
        Self::new(name, ValueType::Boolean, summary)
    }

    /// A text flag.
    #[must_use]
    pub const fn string(name: &'static str, summary: &'static str) -> Self {
        Self::new(name, ValueType::String, summary)
    }

    /// An integer flag.
    #[must_use]
    pub const fn integer(name: &'static str, summary: &'static str) -> Self {
        Self::new(name, ValueType::Integer, summary)
    }

    /// A flag that takes one of `options`.
    #[must_use]
    pub const fn one_of(
        name: &'static str,
        summary: &'static str,
        options: &'static [&'static str],
    ) -> Self {
        let mut flag = Self::new(name, ValueType::Enum, summary);
        flag.options = options;
        flag
    }

    /// Sets the short name.
    #[must_use]
    pub const fn short(mut self, short: char) -> Self {
        self.short = Some(short);
        self
    }

    /// Makes the flag required.
    #[must_use]
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// Lets the flag be given more than once.
    #[must_use]
    pub const fn multiple(mut self) -> Self {
        self.multiple = true;
        self
    }

    /// Sets the default.
    #[must_use]
    pub const fn default(mut self, default: DefaultValue) -> Self {
        self.default = Some(default);
        self
    }

    /// Reads the value from an environment variable when the flag is not given.
    #[must_use]
    pub const fn env(mut self, var: &'static str) -> Self {
        self.env = Some(var);
        self
    }

    /// Also accepts `--no-<name>`.
    #[must_use]
    pub const fn allow_no(mut self) -> Self {
        self.allow_no = true;
        self
    }
}

/// A positional argument.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arg {
    /// The argument's name.
    pub name: &'static str,
    /// The value type.
    pub value_type: ValueType,
    /// One line for help.
    pub summary: Option<&'static str>,
    /// Must be given.
    pub required: bool,
    /// Takes every remaining value; last argument only.
    pub multiple: bool,
    /// The default.
    pub default: Option<DefaultValue>,
    /// Allowed values.
    pub options: &'static [&'static str],
}

impl Arg {
    /// An argument of any type.
    #[must_use]
    pub const fn new(name: &'static str, value_type: ValueType) -> Self {
        Self {
            name,
            value_type,
            summary: None,
            required: false,
            multiple: false,
            default: None,
            options: &[],
        }
    }

    /// A text argument.
    #[must_use]
    pub const fn string(name: &'static str) -> Self {
        Self::new(name, ValueType::String)
    }

    /// Sets the help summary.
    #[must_use]
    pub const fn summary(mut self, summary: &'static str) -> Self {
        self.summary = Some(summary);
        self
    }

    /// Makes the argument required.
    #[must_use]
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// Makes the argument take every remaining value.
    #[must_use]
    pub const fn multiple(mut self) -> Self {
        self.multiple = true;
        self
    }

    /// Sets the default.
    #[must_use]
    pub const fn default(mut self, default: DefaultValue) -> Self {
        self.default = Some(default);
        self
    }
}

/// A usage example. `{bin}` and `{command}` are filled in by the host's help.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Example {
    /// The command line, such as `{bin} {command} --env prod`.
    pub command: &'static str,
    /// What it does.
    pub description: Option<&'static str>,
}

/// A command.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command {
    /// The id, topics joined by `:`.
    pub id: &'static str,
    /// One line for command lists.
    pub summary: &'static str,
    /// Longer help text.
    pub description: Option<&'static str>,
    /// Usage examples.
    pub examples: &'static [Example],
    /// Other ids that run the command.
    pub aliases: &'static [&'static str],
    /// Leave out of help.
    pub hidden: bool,
    /// Stability.
    pub state: State,
    /// Reject arguments beyond `args`.
    pub strict: bool,
    /// Supports `--json`.
    pub json: bool,
    /// Flags.
    pub flags: &'static [Flag],
    /// Positional arguments, in order.
    pub args: &'static [Arg],
}

impl Command {
    /// A stable, strict command with no flags or arguments.
    #[must_use]
    pub const fn new(id: &'static str, summary: &'static str) -> Self {
        Self {
            id,
            summary,
            description: None,
            examples: &[],
            aliases: &[],
            hidden: false,
            state: State::Stable,
            strict: true,
            json: false,
            flags: &[],
            args: &[],
        }
    }

    /// Sets the flags.
    #[must_use]
    pub const fn flags(mut self, flags: &'static [Flag]) -> Self {
        self.flags = flags;
        self
    }

    /// Sets the arguments.
    #[must_use]
    pub const fn args(mut self, args: &'static [Arg]) -> Self {
        self.args = args;
        self
    }

    /// Sets the longer help text.
    #[must_use]
    pub const fn description(mut self, description: &'static str) -> Self {
        self.description = Some(description);
        self
    }

    /// Sets the examples.
    #[must_use]
    pub const fn examples(mut self, examples: &'static [Example]) -> Self {
        self.examples = examples;
        self
    }

    /// Sets the aliases.
    #[must_use]
    pub const fn aliases(mut self, aliases: &'static [&'static str]) -> Self {
        self.aliases = aliases;
        self
    }

    /// Declares `--json` support.
    #[must_use]
    pub const fn json(mut self) -> Self {
        self.json = true;
        self
    }
}

/// A hook subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hook {
    /// `init`, `prerun`, `postrun`, `finally`, `command-not-found`, `update` or `custom:<name>`.
    pub event: &'static str,
    /// For `prerun`, `postrun` and `finally`: the commands it applies to, such as `deploy:*`.
    pub commands: &'static [&'static str],
}

/// A permission request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permission {
    /// The permission, such as `net:api.example.com`.
    pub permission: &'static str,
    /// Why it is needed, shown at consent.
    pub reason: &'static str,
    /// The plugin still works without it.
    pub optional: bool,
}

/// A topic description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Topic {
    /// The topic, segments joined by `:`.
    pub name: &'static str,
    /// One line for help.
    pub description: &'static str,
}

/// The plugin's manifest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manifest {
    /// The plugin's name.
    pub name: &'static str,
    /// The publisher's name.
    pub publisher: &'static str,
    /// The plugin's version; usually `env!("CARGO_PKG_VERSION")`.
    pub version: &'static str,
    /// One or two sentences.
    pub description: &'static str,
    /// An SPDX license expression.
    pub license: Option<&'static str>,
    /// The source repository URL.
    pub repository: Option<&'static str>,
    /// The project homepage URL.
    pub homepage: Option<&'static str>,
    /// The commands.
    pub commands: &'static [Command],
    /// Topic descriptions.
    pub topics: &'static [Topic],
    /// Hook subscriptions.
    pub hooks: &'static [Hook],
    /// Permission requests.
    pub permissions: &'static [Permission],
    /// Requested memory limit in MiB.
    pub memory_mb: Option<u32>,
    /// Requested time limit per command in milliseconds.
    pub time_ms: Option<u32>,
}

impl Manifest {
    /// A manifest with the required fields and nothing else.
    #[must_use]
    pub const fn new(
        publisher: &'static str,
        name: &'static str,
        version: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            name,
            publisher,
            version,
            description,
            license: None,
            repository: None,
            homepage: None,
            commands: &[],
            topics: &[],
            hooks: &[],
            permissions: &[],
            memory_mb: None,
            time_ms: None,
        }
    }
}

/// Writes JSON into a buffer, counting bytes even past its end, so one pass measures and a
/// second pass fills an array of exactly that size.
struct Sink<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl Sink<'_> {
    const fn byte(&mut self, byte: u8) {
        if self.len < self.buf.len() {
            self.buf[self.len] = byte;
        }
        self.len += 1;
    }

    const fn raw(&mut self, text: &str) {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            self.byte(bytes[i]);
            i += 1;
        }
    }

    /// A JSON string, escaped.
    const fn string(&mut self, text: &str) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        self.byte(b'"');
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            match b {
                b'"' => self.raw("\\\""),
                b'\\' => self.raw("\\\\"),
                b'\n' => self.raw("\\n"),
                b'\r' => self.raw("\\r"),
                b'\t' => self.raw("\\t"),
                0..=0x1f => {
                    self.raw("\\u00");
                    self.byte(HEX[(b >> 4) as usize]);
                    self.byte(HEX[(b & 0xf) as usize]);
                }
                _ => self.byte(b),
            }
            i += 1;
        }
        self.byte(b'"');
    }

    const fn int(&mut self, value: i64) {
        if value < 0 {
            self.byte(b'-');
        }
        let mut n = value.unsigned_abs();
        let mut digits = [0_u8; 20];
        let mut count = 0;
        loop {
            digits[count] = b'0' + (n % 10) as u8;
            count += 1;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        while count > 0 {
            count -= 1;
            self.byte(digits[count]);
        }
    }

    const fn key(&mut self, first: &mut bool, key: &str) {
        if !*first {
            self.byte(b',');
        }
        *first = false;
        self.string(key);
        self.byte(b':');
    }

    const fn field_str(&mut self, first: &mut bool, key: &str, value: &str) {
        self.key(first, key);
        self.string(value);
    }

    const fn field_opt(&mut self, first: &mut bool, key: &str, value: Option<&str>) {
        if let Some(value) = value {
            self.field_str(first, key, value);
        }
    }

    const fn field_true(&mut self, first: &mut bool, key: &str, value: bool) {
        if value {
            self.key(first, key);
            self.raw("true");
        }
    }

    const fn field_strs(&mut self, first: &mut bool, key: &str, values: &[&str]) {
        if values.is_empty() {
            return;
        }
        self.key(first, key);
        self.byte(b'[');
        let mut i = 0;
        while i < values.len() {
            if i > 0 {
                self.byte(b',');
            }
            self.string(values[i]);
            i += 1;
        }
        self.byte(b']');
    }

    const fn default(&mut self, first: &mut bool, value: Option<DefaultValue>) {
        if let Some(value) = value {
            self.key(first, "default");
            match value {
                DefaultValue::Bool(true) => self.raw("true"),
                DefaultValue::Bool(false) => self.raw("false"),
                DefaultValue::Text(text) => self.string(text),
                DefaultValue::Int(n) => self.int(n),
            }
        }
    }

    const fn flag(&mut self, flag: &Flag) {
        let first = &mut true;
        self.byte(b'{');
        self.field_str(first, "name", flag.name);
        if let Some(short) = flag.short {
            let mut utf8 = [0_u8; 4];
            let encoded = short.encode_utf8(&mut utf8);
            self.field_str(first, "char", encoded);
        }
        self.field_str(first, "type", flag.value_type.name());
        self.field_str(first, "summary", flag.summary);
        self.field_true(first, "required", flag.required);
        self.field_true(first, "multiple", flag.multiple);
        self.default(first, flag.default);
        self.field_strs(first, "options", flag.options);
        self.field_opt(first, "env", flag.env);
        self.field_strs(first, "exclusive", flag.exclusive);
        self.field_strs(first, "depends-on", flag.depends_on);
        self.field_true(first, "allow-no", flag.allow_no);
        self.field_opt(first, "help-group", flag.help_group);
        self.field_true(first, "hidden", flag.hidden);
        self.byte(b'}');
    }

    const fn arg(&mut self, arg: &Arg) {
        let first = &mut true;
        self.byte(b'{');
        self.field_str(first, "name", arg.name);
        self.field_str(first, "type", arg.value_type.name());
        self.field_opt(first, "summary", arg.summary);
        self.field_true(first, "required", arg.required);
        self.field_true(first, "multiple", arg.multiple);
        self.default(first, arg.default);
        self.field_strs(first, "options", arg.options);
        self.byte(b'}');
    }

    const fn command(&mut self, command: &Command) {
        let first = &mut true;
        self.byte(b'{');
        self.field_str(first, "id", command.id);
        self.field_str(first, "summary", command.summary);
        self.field_opt(first, "description", command.description);
        if !command.examples.is_empty() {
            self.key(first, "examples");
            self.byte(b'[');
            let mut i = 0;
            while i < command.examples.len() {
                if i > 0 {
                    self.byte(b',');
                }
                let inner = &mut true;
                self.byte(b'{');
                self.field_str(inner, "command", command.examples[i].command);
                self.field_opt(inner, "description", command.examples[i].description);
                self.byte(b'}');
                i += 1;
            }
            self.byte(b']');
        }
        self.field_strs(first, "aliases", command.aliases);
        self.field_true(first, "hidden", command.hidden);
        match command.state {
            State::Stable => {}
            State::Beta => self.field_str(first, "state", "beta"),
            State::Deprecated(message) => {
                self.field_str(first, "state", "deprecated");
                self.field_str(first, "deprecation-message", message);
            }
        }
        if !command.strict {
            self.key(first, "strict");
            self.raw("false");
        }
        self.field_true(first, "json", command.json);
        if !command.flags.is_empty() {
            self.key(first, "flags");
            self.byte(b'[');
            let mut i = 0;
            while i < command.flags.len() {
                if i > 0 {
                    self.byte(b',');
                }
                self.flag(&command.flags[i]);
                i += 1;
            }
            self.byte(b']');
        }
        if !command.args.is_empty() {
            self.key(first, "args");
            self.byte(b'[');
            let mut i = 0;
            while i < command.args.len() {
                if i > 0 {
                    self.byte(b',');
                }
                self.arg(&command.args[i]);
                i += 1;
            }
            self.byte(b']');
        }
        self.byte(b'}');
    }

    const fn manifest(&mut self, m: &Manifest) {
        let first = &mut true;
        self.byte(b'{');
        self.key(first, "schema");
        self.raw("1");
        self.field_str(first, "name", m.name);
        self.field_str(first, "publisher", m.publisher);
        self.field_str(first, "version", m.version);
        self.field_str(first, "description", m.description);
        self.field_opt(first, "license", m.license);
        self.field_opt(first, "repository", m.repository);
        self.field_opt(first, "homepage", m.homepage);
        self.field_str(first, "api", API);
        self.key(first, "commands");
        self.byte(b'[');
        let mut i = 0;
        while i < m.commands.len() {
            if i > 0 {
                self.byte(b',');
            }
            self.command(&m.commands[i]);
            i += 1;
        }
        self.byte(b']');
        if !m.topics.is_empty() {
            self.key(first, "topics");
            self.byte(b'[');
            let mut i = 0;
            while i < m.topics.len() {
                if i > 0 {
                    self.byte(b',');
                }
                let inner = &mut true;
                self.byte(b'{');
                self.field_str(inner, "name", m.topics[i].name);
                self.field_str(inner, "description", m.topics[i].description);
                self.byte(b'}');
                i += 1;
            }
            self.byte(b']');
        }
        if !m.hooks.is_empty() {
            self.key(first, "hooks");
            self.byte(b'[');
            let mut i = 0;
            while i < m.hooks.len() {
                if i > 0 {
                    self.byte(b',');
                }
                let inner = &mut true;
                self.byte(b'{');
                self.field_str(inner, "event", m.hooks[i].event);
                self.field_strs(inner, "commands", m.hooks[i].commands);
                self.byte(b'}');
                i += 1;
            }
            self.byte(b']');
        }
        if !m.permissions.is_empty() {
            self.key(first, "permissions");
            self.byte(b'[');
            let mut i = 0;
            while i < m.permissions.len() {
                if i > 0 {
                    self.byte(b',');
                }
                let inner = &mut true;
                self.byte(b'{');
                self.field_str(inner, "permission", m.permissions[i].permission);
                self.field_str(inner, "reason", m.permissions[i].reason);
                self.field_true(inner, "optional", m.permissions[i].optional);
                self.byte(b'}');
                i += 1;
            }
            self.byte(b']');
        }
        if m.memory_mb.is_some() || m.time_ms.is_some() {
            self.key(first, "limits");
            let inner = &mut true;
            self.byte(b'{');
            if let Some(mb) = m.memory_mb {
                self.key(inner, "memory-mb");
                self.int(mb as i64);
            }
            if let Some(ms) = m.time_ms {
                self.key(inner, "time-ms");
                self.int(ms as i64);
            }
            self.byte(b'}');
        }
        self.byte(b'}');
    }
}

/// The length of the manifest's JSON, in bytes.
#[must_use]
pub const fn json_len(manifest: &Manifest) -> usize {
    let mut sink = Sink {
        buf: &mut [],
        len: 0,
    };
    sink.manifest(manifest);
    sink.len
}

/// The manifest's JSON in an array of exactly [`json_len`] bytes.
#[must_use]
pub const fn json<const N: usize>(manifest: &Manifest) -> [u8; N] {
    let mut buf = [0_u8; N];
    let mut sink = Sink {
        buf: &mut buf,
        len: 0,
    };
    sink.manifest(manifest);
    buf
}
