//! The commands and topics that help describes, gathered from manifests.

use hullkit_manifest::{Command, Manifest};

/// The host CLI that help is rendered for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cli<'a> {
    /// The command name users type, such as `acme`.
    pub bin: &'a str,
    /// The CLI's version, shown in root help.
    pub version: Option<&'a str>,
    /// One or two sentences shown in root help.
    pub description: Option<&'a str>,
    /// How topics are joined when typed: `" "` or `":"`.
    pub topic_separator: &'a str,
}

impl Cli<'_> {
    /// `id` as typed in this CLI: `deploy:status` becomes `deploy status` with a space separator.
    #[must_use]
    pub fn display_id(&self, id: &str) -> String {
        id.replace(':', self.topic_separator)
    }
}

/// One command and the plugin that provides it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry<'a> {
    /// The plugin's full name, `<publisher>/<name>`.
    pub plugin: String,
    /// The command's declaration.
    pub command: &'a Command,
    /// The plugin is linked for development; help marks its commands.
    pub linked: bool,
}

/// Every installed command and topic, sorted by id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index<'a> {
    entries: Vec<Entry<'a>>,
    topics: Vec<(&'a str, &'a str)>,
}

impl<'a> Index<'a> {
    /// An empty index.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds every command and topic of `manifest`. When two plugins describe the same topic, the
    /// first one added wins, so add core plugins first.
    pub fn add_plugin(&mut self, manifest: &'a Manifest, linked: bool) {
        let plugin = manifest.full_name();
        for command in &manifest.commands {
            let at = self
                .entries
                .partition_point(|entry| entry.command.id.as_str() < command.id.as_str());
            self.entries.insert(
                at,
                Entry {
                    plugin: plugin.clone(),
                    command,
                    linked,
                },
            );
        }
        for topic in &manifest.topics {
            if let Err(at) = self
                .topics
                .binary_search_by(|(name, _)| (*name).cmp(topic.name.as_str()))
            {
                self.topics
                    .insert(at, (topic.name.as_str(), topic.description.as_str()));
            }
        }
    }

    /// Every command, sorted by id, hidden ones included.
    #[must_use]
    pub fn entries(&self) -> &[Entry<'a>] {
        &self.entries
    }

    /// The command with this id or alias, in `:` form.
    #[must_use]
    pub fn command(&self, id: &str) -> Option<&Entry<'a>> {
        self.entries
            .iter()
            .find(|entry| entry.command.id == id)
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|entry| entry.command.aliases.iter().any(|alias| alias == id))
            })
    }

    /// Whether `name` (in `:` form) is a topic: declared by a plugin, or the prefix of a visible
    /// command.
    #[must_use]
    pub fn is_topic(&self, name: &str) -> bool {
        self.description(name).is_some()
            || self
                .visible()
                .any(|entry| is_under(&entry.command.id, name))
    }

    /// The topic's description, if a plugin declares one.
    #[must_use]
    pub fn description(&self, topic: &str) -> Option<&'a str> {
        self.topics
            .iter()
            .find(|(name, _)| *name == topic)
            .map(|(_, description)| *description)
    }

    /// Commands that are not hidden.
    pub(crate) fn visible(&self) -> impl Iterator<Item = &Entry<'a>> {
        self.entries.iter().filter(|entry| !entry.command.hidden)
    }

    /// The direct child topics of `parent` (`""` for the root) that hold a visible command, sorted.
    pub(crate) fn child_topics(&self, parent: &str) -> Vec<String> {
        let mut children: Vec<String> = Vec::new();
        for entry in self.visible() {
            if let Some(child) = child_topic(&entry.command.id, parent)
                && let Err(at) = children.binary_search_by(|c| c.as_str().cmp(child))
            {
                children.insert(at, child.to_owned());
            }
        }
        children
    }

    /// The visible commands directly in `parent` (`""` for the root).
    pub(crate) fn child_commands(&self, parent: &str) -> impl Iterator<Item = &Entry<'a>> {
        self.visible()
            .filter(move |entry| parent_of(&entry.command.id) == parent)
    }
}

/// `deploy:env:set` is under `deploy` and `deploy:env`.
fn is_under(id: &str, topic: &str) -> bool {
    !topic.is_empty()
        && id
            .strip_prefix(topic)
            .is_some_and(|rest| rest.starts_with(':'))
}

fn parent_of(id: &str) -> &str {
    id.rsplit_once(':').map_or("", |(parent, _)| parent)
}

/// The topic directly in `parent` that contains `id`, such as `deploy:env` for
/// `deploy:env:set` in `deploy`.
fn child_topic<'i>(id: &'i str, parent: &str) -> Option<&'i str> {
    let offset = if parent.is_empty() {
        0
    } else if is_under(id, parent) {
        parent.len() + 1
    } else {
        return None;
    };
    let rest = id.get(offset..)?;
    let segment = rest.find(':')?;
    id.get(..offset + segment)
}
