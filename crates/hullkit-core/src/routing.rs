//! Finding the command a user typed, and "did you mean" suggestions.

use hullkit_manifest::Command;

/// What the leading words of a command line name.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// A command: the plugin and command indexes, and how many words named it.
    Command {
        plugin: usize,
        command: usize,
        words: usize,
    },
    /// A topic with no command of its own, such as `deploy` when only `deploy:status` exists.
    Topic { name: String },
    /// Nothing matched.
    NotFound { attempted: String },
}

/// Matches leading words against commands. `plugins` is in precedence order.
pub(crate) fn route<'m>(
    plugins: &(impl Iterator<Item = &'m [Command]> + Clone),
    words: &[String],
    space_separated: bool,
) -> Route {
    let leading: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .take_while(|w| !w.starts_with('-'))
        .collect();
    let Some(first) = leading.first() else {
        return Route::NotFound {
            attempted: String::new(),
        };
    };
    let find = |id: &str| -> Option<(usize, usize)> {
        let all = || plugins.clone().enumerate();
        all()
            .find_map(|(p, commands)| commands.iter().position(|c| c.id == id).map(|c| (p, c)))
            .or_else(|| {
                all().find_map(|(p, commands)| {
                    commands
                        .iter()
                        .position(|c| c.aliases.iter().any(|a| a == id))
                        .map(|c| (p, c))
                })
            })
    };
    // Space-separated CLIs try the longest run of words first; every CLI accepts `a:b` form.
    let longest = if space_separated { leading.len() } else { 1 };
    for n in (1..=longest).rev() {
        let id = leading[..n].join(":");
        if let Some((plugin, command)) = find(&id) {
            return Route::Command {
                plugin,
                command,
                words: n,
            };
        }
    }
    let is_topic = |name: &str| {
        plugins.clone().flatten().any(|c| {
            !c.hidden
                && c.id
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with(':'))
        })
    };
    for n in (1..=longest).rev() {
        let name = leading[..n].join(":");
        if is_topic(&name) {
            return Route::Topic { name };
        }
    }
    Route::NotFound {
        attempted: (*first).to_owned(),
    }
}

/// The visible command id closest to `attempted`, if it is within two edits.
pub(crate) fn suggest<'m>(
    plugins: impl Iterator<Item = &'m [Command]>,
    attempted: &str,
) -> Option<String> {
    plugins
        .flatten()
        .filter(|c| !c.hidden)
        .flat_map(|c| std::iter::once(c.id.as_str()).chain(c.id.split(':').next()))
        .map(|id| (distance(attempted, id), id))
        .filter(|&(d, id)| d <= 2 && d < attempted.len().max(id.len()))
        .min_by_key(|&(d, _)| d)
        .map(|(_, id)| id.to_owned())
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = i;
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitute = previous + usize::from(ca != *cb);
            previous = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    row[b.len()]
}

/// Whether a hook subscription's command patterns cover `id`: none means every command; each
/// is `*`, an id, or a prefix ending in `:*`.
pub(crate) fn hook_matches(patterns: &[String], id: &str) -> bool {
    patterns.is_empty()
        || patterns.iter().any(|pattern| {
            pattern == "*"
                || pattern == id
                || pattern.strip_suffix(":*").is_some_and(|prefix| {
                    id.strip_prefix(prefix)
                        .is_some_and(|rest| rest.starts_with(':'))
                })
        })
}

#[cfg(test)]
mod tests {
    use hullkit_manifest::Command;

    use super::{Route, distance, hook_matches, route, suggest};

    fn commands(ids: &[&str]) -> Vec<Command> {
        ids.iter()
            .filter_map(|id| {
                let aliases: Vec<&str> = if *id == "deploy" {
                    vec!["ship"]
                } else {
                    vec![]
                };
                serde_json::from_value(
                    serde_json::json!({ "id": id, "summary": "s", "aliases": aliases }),
                )
                .ok()
            })
            .collect()
    }

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn routes() {
        let core = commands(&["deploy", "deploy:status", "env:list:all"]);
        let user = commands(&["deploy:status", "hello"]);
        let plugins = || [core.as_slice(), user.as_slice()].into_iter();
        let space = |line: &str| route(&plugins(), &words(line), true);
        assert_eq!(
            space("deploy status api --force"),
            Route::Command {
                plugin: 0,
                command: 1,
                words: 2
            }
        );
        assert_eq!(
            space("deploy api"),
            Route::Command {
                plugin: 0,
                command: 0,
                words: 1
            }
        );
        assert_eq!(
            space("deploy:status"),
            Route::Command {
                plugin: 0,
                command: 1,
                words: 1
            }
        );
        assert_eq!(
            space("ship"),
            Route::Command {
                plugin: 0,
                command: 0,
                words: 1
            }
        );
        assert_eq!(
            space("hello --deploy"),
            Route::Command {
                plugin: 1,
                command: 1,
                words: 1
            }
        );
        assert_eq!(
            space("env list"),
            Route::Topic {
                name: "env:list".into()
            }
        );
        assert_eq!(space("env"), Route::Topic { name: "env".into() });
        assert_eq!(
            space("deplyo"),
            Route::NotFound {
                attempted: "deplyo".into()
            }
        );
        assert_eq!(
            space("--force"),
            Route::NotFound {
                attempted: String::new()
            }
        );
        let colon = |line: &str| route(&plugins(), &words(line), false);
        assert_eq!(
            colon("deploy:status x"),
            Route::Command {
                plugin: 0,
                command: 1,
                words: 1
            }
        );
        assert_eq!(
            colon("deploy status"),
            Route::Command {
                plugin: 0,
                command: 0,
                words: 1
            }
        );
    }

    #[test]
    fn suggestions() {
        let cmds = commands(&["deploy:status", "hello"]);
        assert_eq!(
            suggest([cmds.as_slice()].into_iter(), "deplyo"),
            Some("deploy".into())
        );
        assert_eq!(
            suggest([cmds.as_slice()].into_iter(), "helo"),
            Some("hello".into())
        );
        assert_eq!(suggest([cmds.as_slice()].into_iter(), "zzz"), None);
        assert_eq!(distance("kitten", "sitting"), 3);
    }

    #[test]
    fn hook_patterns() {
        assert!(hook_matches(&[], "anything"));
        let patterns = vec!["deploy:*".to_owned(), "hello".to_owned()];
        assert!(hook_matches(&patterns, "deploy:status") && hook_matches(&patterns, "hello"));
        assert!(!hook_matches(&patterns, "deploy") && !hook_matches(&patterns, "deployer:x"));
        assert!(hook_matches(&["*".to_owned()], "x"));
    }
}
