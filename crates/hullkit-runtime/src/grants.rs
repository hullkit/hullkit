//! Checks host calls against the plugin's granted permissions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hullkit_permissions::{Dir, Permission};

/// The permissions granted to one plugin, as permission strings.
#[derive(Clone, Debug, Default)]
pub(crate) struct Grants(Vec<String>);

impl Grants {
    pub(crate) fn new(grants: Vec<String>) -> Self {
        Self(grants)
    }

    /// Every grant that parses. Grants are validated at consent; anything else is ignored.
    fn parsed(&self) -> impl Iterator<Item = Permission<'_>> {
        self.0
            .iter()
            .filter_map(|grant| Permission::parse(grant).ok())
    }

    pub(crate) fn config(&self, key: &str) -> bool {
        self.parsed().any(|p| p == Permission::Config(key))
    }

    pub(crate) fn secret(&self, name: &str) -> bool {
        self.parsed().any(|p| p == Permission::Secret(name))
    }

    /// `exec:<program>`, or `exec:<program>:<subcommand>` when `first` is that subcommand.
    pub(crate) fn exec(&self, program: &str, first: Option<&str>) -> bool {
        self.parsed().any(|p| match p {
            Permission::Exec {
                program: granted,
                subcommand,
            } => granted == program && (subcommand.is_none() || subcommand == first),
            _ => false,
        })
    }

    /// The env var names granted with `env:`.
    pub(crate) fn env_vars(&self) -> Vec<&str> {
        self.parsed()
            .filter_map(|p| match p {
                Permission::Env(var) => Some(var),
                _ => None,
            })
            .collect()
    }

    /// Granted directories and whether each is writable. A directory granted both ways is
    /// writable.
    pub(crate) fn dirs(&self, cwd: &Path, home: Option<&Path>) -> BTreeMap<PathBuf, bool> {
        let mut dirs = BTreeMap::new();
        for permission in self.parsed() {
            let (dir, writable) = match permission {
                Permission::FsRead(dir) => (dir, false),
                Permission::FsWrite(dir) => (dir, true),
                _ => continue,
            };
            let path = match dir {
                Dir::Cwd => cwd.to_path_buf(),
                Dir::Home(sub) => match home {
                    Some(home) => home.join(sub),
                    None => continue,
                },
                Dir::Absolute(path) => PathBuf::from(path),
            };
            let entry = dirs.entry(path).or_insert(false);
            *entry |= writable;
        }
        dirs
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::Grants;

    fn grants(list: &[&str]) -> Grants {
        Grants::new(list.iter().map(|s| (*s).to_owned()).collect())
    }

    #[test]
    fn exact_matches() {
        let g = grants(&["env:HOME", "config:region", "secret:token", "nonsense"]);
        assert!(g.config("region") && !g.config("token"));
        assert!(g.secret("token") && !g.secret("region"));
        assert_eq!(g.env_vars(), ["HOME"]);
    }

    #[test]
    fn exec_scoping() {
        let g = grants(&["exec:git:status", "exec:ls"]);
        assert!(g.exec("git", Some("status")));
        assert!(!g.exec("git", Some("push")));
        assert!(!g.exec("git", None));
        assert!(g.exec("ls", None) && g.exec("ls", Some("-la")));
        assert!(!g.exec("sh", None));
    }

    #[test]
    fn directories() {
        let g = grants(&[
            "fs:read:$CWD",
            "fs:write:$CWD",
            "fs:read:$HOME/.acme",
            "fs:read:/opt/data",
        ]);
        let dirs = g.dirs(Path::new("/work"), Some(Path::new("/home/u")));
        assert_eq!(dirs.get(&PathBuf::from("/work")), Some(&true));
        assert_eq!(dirs.get(&PathBuf::from("/home/u/.acme")), Some(&false));
        assert_eq!(dirs.get(&PathBuf::from("/opt/data")), Some(&false));
        assert_eq!(g.dirs(Path::new("/work"), None).len(), 2);
    }
}
