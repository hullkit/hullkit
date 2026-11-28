//! The machine-readable description behind `help --json`.

use serde_json::{Value, json};

use crate::{Cli, Index, usage};

/// Describes every visible command and topic for tooling such as completion scripts and docs
/// generators. Each command carries its manifest declaration unchanged under `"command"`.
#[must_use]
pub fn to_json(cli: &Cli<'_>, index: &Index<'_>) -> Value {
    let mut topic_names: Vec<String> = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(parent) = pending.pop() {
        for child in index.child_topics(&parent) {
            pending.push(child.clone());
            topic_names.push(child);
        }
    }
    topic_names.sort();
    let topics: Vec<Value> = topic_names
        .iter()
        .map(|name| {
            json!({
                "name": name,
                "display": cli.display_id(name),
                "description": index.description(name),
            })
        })
        .collect();
    let commands: Vec<Value> = index
        .visible()
        .map(|entry| {
            json!({
                "id": entry.command.id,
                "display": cli.display_id(&entry.command.id),
                "plugin": entry.plugin,
                "linked": entry.linked,
                "usage": usage(cli, entry.command),
                "command": entry.command,
            })
        })
        .collect();
    json!({
        "bin": cli.bin,
        "version": cli.version,
        "topic-separator": cli.topic_separator,
        "topics": topics,
        "commands": commands,
    })
}
