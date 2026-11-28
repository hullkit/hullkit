//! Help renderer.
//!
//! Renders root, topic and command help, and a JSON description for tooling, from plugin
//! manifests alone: help never loads plugin code. CLI authors can replace the layout by
//! implementing [`Renderer`]; plugins cannot.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use hullkit_help::{Cli, DefaultRenderer, Index, Options, Renderer};
//!
//! let manifest = hullkit_manifest::parse_json(r#"{
//!     "schema": 1, "name": "deploy", "publisher": "acme", "version": "1.0.0",
//!     "description": "Deploy Acme services.", "api": "^0.1",
//!     "commands": [{ "id": "deploy:status", "summary": "Show deploy status" }]
//! }"#)?;
//! let mut index = Index::new();
//! index.add_plugin(&manifest, false);
//! let cli = Cli { bin: "acme", version: None, description: None, topic_separator: " " };
//!
//! let help = DefaultRenderer.render(&cli, &index, "deploy:status", &Options::default());
//! assert!(help.is_some_and(|text| text.contains("$ acme deploy status")));
//! # Ok(())
//! # }
//! ```
//!
//! Example command lines in manifests may use `{bin}` and `{command}`, which help replaces with
//! the CLI's name and the command as typed in that CLI.
//!
//! # Memory profile
//!
//! **Allocation-conscious.** Rendering builds and returns owned strings; nothing is cached. Input
//! size is bounded by the manifest limits in `hullkit-manifest`. See `docs/rust-guidelines.md`.

mod index;
mod json;
mod render;
mod text;

pub use index::{Cli, Entry, Index};
pub use json::to_json;
pub use render::{DefaultRenderer, usage};

/// Layout options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Line width to wrap at. Values below [`MIN_WIDTH`] are raised to it.
    pub width: usize,
    /// Emphasize headings with ANSI escapes.
    pub color: bool,
}

/// Narrowest layout width.
pub const MIN_WIDTH: usize = 40;

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 80,
            color: false,
        }
    }
}

/// Renders help. Implement it to replace the default layout.
pub trait Renderer {
    /// Help for the CLI as a whole: its topics and top-level commands.
    fn root(&self, cli: &Cli<'_>, index: &Index<'_>, options: &Options) -> String;

    /// Help for a topic (in `:` form): its subtopics and commands.
    fn topic(&self, cli: &Cli<'_>, index: &Index<'_>, topic: &str, options: &Options) -> String;

    /// Help for one command. `index` lets it list subcommands when the command is also a topic.
    fn command(
        &self,
        cli: &Cli<'_>,
        index: &Index<'_>,
        entry: &Entry<'_>,
        options: &Options,
    ) -> String;

    /// Help for `id` (in `:` form): the root for `""`, a command (by id or alias) if one matches,
    /// else a topic. `None` if nothing matches.
    fn render(
        &self,
        cli: &Cli<'_>,
        index: &Index<'_>,
        id: &str,
        options: &Options,
    ) -> Option<String> {
        let options = Options {
            width: options.width.max(MIN_WIDTH),
            ..*options
        };
        if id.is_empty() {
            Some(self.root(cli, index, &options))
        } else if let Some(entry) = index.command(id) {
            Some(self.command(cli, index, entry, &options))
        } else if index.is_topic(id) {
            Some(self.topic(cli, index, id, &options))
        } else {
            None
        }
    }
}
