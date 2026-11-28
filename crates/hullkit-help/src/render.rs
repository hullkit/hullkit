//! The default help layout, modelled on oclif's.

use std::fmt::Write as _;

use hullkit_manifest::{Arg, Command, CommandState, Flag, ValueType};

use crate::text::{columns, columns_at, command_line, heading, left_width, paragraph, width};
use crate::{Cli, Entry, Index, Options, Renderer};

/// Longest `a|b|c` list shown inline as a flag's placeholder.
const MAX_INLINE_OPTIONS: usize = 30;

/// Two-column rows: left text and its description.
type Rows = Vec<(String, String)>;

/// The default layout.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultRenderer;

impl Renderer for DefaultRenderer {
    fn root(&self, cli: &Cli<'_>, index: &Index<'_>, options: &Options) -> String {
        let mut out = String::new();
        if let Some(description) = cli.description {
            paragraph(&mut out, description, 0, options);
        }
        if let Some(version) = cli.version {
            heading(&mut out, "VERSION", options);
            let _ = writeln!(out, "  {}/{version}", cli.bin);
        }
        heading(&mut out, "USAGE", options);
        let _ = writeln!(out, "  $ {} [COMMAND]", cli.bin);
        listing(&mut out, cli, index, "", true, options);
        out
    }

    fn topic(&self, cli: &Cli<'_>, index: &Index<'_>, topic: &str, options: &Options) -> String {
        let mut out = String::new();
        if let Some(description) = index.description(topic) {
            paragraph(&mut out, description, 0, options);
        }
        heading(&mut out, "USAGE", options);
        let _ = writeln!(
            out,
            "  $ {} {}{}COMMAND",
            cli.bin,
            cli.display_id(topic),
            cli.topic_separator
        );
        listing(&mut out, cli, index, topic, true, options);
        out
    }

    fn command(
        &self,
        cli: &Cli<'_>,
        index: &Index<'_>,
        entry: &Entry<'_>,
        options: &Options,
    ) -> String {
        let command = entry.command;
        let mut out = String::new();
        paragraph(&mut out, &command.summary, 0, options);
        notes(&mut out, entry, options);

        heading(&mut out, "USAGE", options);
        command_line(&mut out, &format!("$ {}", usage(cli, command)), 2, options);

        let args: Vec<_> = command
            .args
            .iter()
            .map(|arg| (arg_name(arg), arg_description(arg)))
            .collect();
        if !args.is_empty() {
            heading(&mut out, "ARGUMENTS", options);
            columns(&mut out, &args, options);
        }

        let mut groups: Vec<(Option<&str>, Rows)> = Vec::new();
        for flag in command.flags.iter().filter(|flag| !flag.hidden) {
            let group = flag.help_group.as_deref();
            let row = (flag_left(flag), flag_description(flag));
            match groups.iter_mut().find(|(name, _)| *name == group) {
                Some((_, rows)) => rows.push(row),
                None => groups.push((group, vec![row])),
            }
        }
        groups.sort_by_key(|(name, _)| name.is_some());
        let mut global = vec![("-h, --help".to_owned(), "Show help.".to_owned())];
        if command.json {
            global.push(("    --json".to_owned(), "Format output as JSON.".to_owned()));
        }
        let flag_width = left_width(groups.iter().flat_map(|(_, rows)| rows).chain(&global));
        for (group, rows) in &groups {
            let title = group.map_or_else(
                || "FLAGS".to_owned(),
                |name| format!("{} FLAGS", name.to_uppercase()),
            );
            heading(&mut out, &title, options);
            columns_at(&mut out, rows, flag_width, options);
        }

        heading(&mut out, "GLOBAL FLAGS", options);
        columns_at(&mut out, &global, flag_width, options);

        if let Some(description) = &command.description {
            heading(&mut out, "DESCRIPTION", options);
            paragraph(&mut out, description, 2, options);
        }

        let aliases: Vec<_> = command.aliases.iter().collect();
        if !aliases.is_empty() {
            heading(&mut out, "ALIASES", options);
            for alias in aliases {
                let _ = writeln!(out, "  $ {} {}", cli.bin, cli.display_id(alias));
            }
        }

        if !command.examples.is_empty() {
            heading(&mut out, "EXAMPLES", options);
            let typed = cli.display_id(&command.id);
            for (i, example) in command.examples.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                if let Some(description) = &example.description {
                    paragraph(&mut out, description, 2, options);
                    out.push('\n');
                }
                let line = example
                    .command
                    .replace("{bin}", cli.bin)
                    .replace("{command}", &typed);
                command_line(&mut out, &format!("$ {line}"), 4, options);
            }
        }

        if index.is_topic(&command.id) {
            listing(&mut out, cli, index, &command.id, false, options);
        }
        out
    }
}

/// The usage line without the leading `$ `, such as
/// `acme deploy SERVICE [REGION] --env staging|prod [FLAGS]`.
#[must_use]
pub fn usage(cli: &Cli<'_>, command: &Command) -> String {
    let mut line = format!("{} {}", cli.bin, cli.display_id(&command.id));
    for arg in &command.args {
        line.push(' ');
        line.push_str(&arg_name(arg));
    }
    for flag in command.flags.iter().filter(|flag| flag.required) {
        let _ = write!(line, " --{} {}", flag.name, placeholder(flag));
    }
    if command
        .flags
        .iter()
        .any(|flag| !flag.required && !flag.hidden)
    {
        line.push_str(" [FLAGS]");
    }
    line
}

/// Status lines under a command's summary.
fn notes(out: &mut String, entry: &Entry<'_>, options: &Options) {
    let command = entry.command;
    match command.state {
        CommandState::Stable => {}
        CommandState::Beta => {
            out.push('\n');
            paragraph(out, "This command is in beta and may change.", 0, options);
        }
        CommandState::Deprecated => {
            out.push('\n');
            let message = command
                .deprecation_message
                .as_deref()
                .unwrap_or("It will be removed.");
            paragraph(out, &format!("Deprecated: {message}"), 0, options);
        }
    }
    if entry.linked {
        out.push('\n');
        paragraph(
            out,
            &format!("Linked for development from {}.", entry.plugin),
            0,
            options,
        );
    }
}

/// Root or topic listing: subtopics, then commands. `include_parent` also lists the command
/// whose id is the topic itself.
fn listing(
    out: &mut String,
    cli: &Cli<'_>,
    index: &Index<'_>,
    parent: &str,
    include_parent: bool,
    options: &Options,
) {
    let topics: Vec<_> = index
        .child_topics(parent)
        .into_iter()
        .map(|topic| {
            let description = index.description(&topic).unwrap_or_default().to_owned();
            (cli.display_id(&topic), description)
        })
        .collect();
    if !topics.is_empty() {
        heading(out, "TOPICS", options);
        columns(out, &topics, options);
    }
    let commands: Vec<_> = index
        .child_commands(parent)
        .chain(
            index
                .command(parent)
                .filter(|entry| include_parent && !parent.is_empty() && !entry.command.hidden),
        )
        .map(|entry| (cli.display_id(&entry.command.id), list_summary(entry)))
        .collect();
    let mut commands = commands;
    commands.sort();
    commands.dedup();
    if !commands.is_empty() {
        heading(out, "COMMANDS", options);
        columns(out, &commands, options);
    }
}

fn list_summary(entry: &Entry<'_>) -> String {
    let mut summary = entry.command.summary.clone();
    match entry.command.state {
        CommandState::Stable => {}
        CommandState::Beta => summary.push_str(" (beta)"),
        CommandState::Deprecated => summary.push_str(" (deprecated)"),
    }
    if entry.linked {
        summary.push_str(" (linked)");
    }
    summary
}

/// `SERVICE`, `[REGION]` or `[FILES...]`.
fn arg_name(arg: &Arg) -> String {
    let mut name = arg.name.to_uppercase().replace('-', "_");
    if arg.multiple {
        name.push_str("...");
    }
    if arg.required {
        name
    } else {
        format!("[{name}]")
    }
}

fn arg_description(arg: &Arg) -> String {
    let mut parts = Vec::new();
    if let Some(summary) = &arg.summary {
        parts.push(summary.clone());
    }
    if !arg.options.is_empty() {
        parts.push(format!("(options: {})", arg.options.join(", ")));
    }
    if let Some(default) = &arg.default {
        parts.push(format!(
            "[default: {}]",
            default_text(arg.value_type, default)
        ));
    }
    parts.join(" ")
}

/// `-e, --env=staging|prod`, `    --[no-]force` or `-t, --tag=<value>...`.
fn flag_left(flag: &Flag) -> String {
    let mut left = flag
        .char
        .map_or_else(|| "    ".to_owned(), |c| format!("-{c}, "));
    if flag.value_type == ValueType::Boolean {
        left.push_str(if flag.allow_no { "--[no-]" } else { "--" });
        left.push_str(&flag.name);
    } else {
        let _ = write!(left, "--{}={}", flag.name, placeholder(flag));
        if flag.multiple {
            left.push_str("...");
        }
    }
    left
}

fn flag_description(flag: &Flag) -> String {
    let mut parts = Vec::new();
    if flag.required {
        parts.push("(required)".to_owned());
    }
    parts.push(flag.summary.clone());
    if !flag.options.is_empty() && !options_inline(flag) {
        parts.push(format!("(options: {})", flag.options.join(", ")));
    }
    if let Some(env) = &flag.env {
        parts.push(format!("[env: {env}]"));
    }
    if let Some(default) = &flag.default
        && default != &serde_json::Value::Bool(false)
    {
        parts.push(format!(
            "[default: {}]",
            default_text(flag.value_type, default)
        ));
    }
    parts.join(" ")
}

fn options_inline(flag: &Flag) -> bool {
    !flag.options.is_empty() && width(&flag.options.join("|")) <= MAX_INLINE_OPTIONS
}

fn placeholder(flag: &Flag) -> String {
    if options_inline(flag) {
        return flag.options.join("|");
    }
    match flag.value_type {
        ValueType::Boolean => String::new(),
        ValueType::Enum => "<option>".to_owned(),
        ValueType::String => "<value>".to_owned(),
        ValueType::Integer => "<integer>".to_owned(),
        ValueType::Float => "<number>".to_owned(),
        ValueType::Path => "<path>".to_owned(),
        ValueType::Url => "<url>".to_owned(),
        ValueType::Duration => "<duration>".to_owned(),
    }
}

/// A default as users would type it: durations as `1h30m`, lists comma-separated.
fn default_text(value_type: ValueType, value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Array(items) => items
            .iter()
            .map(|item| default_text(value_type, item))
            .collect::<Vec<_>>()
            .join(", "),
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Number(n) if value_type == ValueType::Duration => {
            n.as_u64().map_or_else(|| n.to_string(), duration_text)
        }
        other => other.to_string(),
    }
}

/// `5400000` milliseconds as `1h30m`.
fn duration_text(ms: u64) -> String {
    if ms == 0 {
        return "0s".to_owned();
    }
    let mut rest = ms;
    let mut text = String::new();
    for (unit, size) in [
        ("d", 86_400_000),
        ("h", 3_600_000),
        ("m", 60_000),
        ("s", 1_000),
        ("ms", 1),
    ] {
        let count = rest / size;
        if count > 0 {
            let _ = write!(text, "{count}{unit}");
            rest %= size;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::duration_text;

    #[test]
    fn durations() {
        assert_eq!(duration_text(0), "0s");
        assert_eq!(duration_text(250), "250ms");
        assert_eq!(duration_text(30_000), "30s");
        assert_eq!(duration_text(5_400_000), "1h30m");
        assert_eq!(duration_text(90_061_001), "1d1h1m1s1ms");
    }
}
