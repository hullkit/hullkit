//! The host: plugins, routing, hooks, and running one command.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hullkit_help::{DefaultRenderer, Index, Options, Renderer as _};
use hullkit_manifest::{Command, Manifest};
use hullkit_parser::{Parsed, UsageError};
use hullkit_runtime::wit::hooks::{
    Event, FinallyEvent, NotFoundEvent, Outcome as HookOutcome, PostrunEvent, PrerunEvent,
};
use hullkit_runtime::wit::log::Level;
use hullkit_runtime::wit::output::Channel;
use hullkit_runtime::wit::types::{self, Context, Invocation, PluginError};
use hullkit_runtime::{Limits, Plugin, Runtime, RuntimeError, Sandbox, Services, Session, Stdio};

use crate::routing::{Route, hook_matches, route, suggest};
use crate::{CliConfig, CoreError, Dirs, InstalledPlugin, Registry, Terminal, TopicSeparator};

/// Exit code when no command matches.
pub const NOT_FOUND_EXIT_CODE: u8 = 127;

/// Exit code when policy or the user refuses a permission.
pub const PERMISSION_EXIT_CODE: u8 = 77;

/// Commands the host itself provides. Plugins cannot use these ids.
pub const BUILT_IN_COMMANDS: &[&str] = &["help"];

/// Makes the services one plugin call, or the host's own output, uses.
pub type ServicesFactory = Arc<dyn Fn() -> Box<dyn Services> + Send + Sync>;

/// Where output goes and what the run may assume about the terminal.
#[derive(Clone)]
pub struct Console {
    /// Makes services for the host and for each plugin.
    pub services: ServicesFactory,
    /// A person can answer prompts.
    pub interactive: bool,
    /// Output may be colored.
    pub color: bool,
    /// Plugins write straight to the process's standard streams through WASI. When false, WASI
    /// output is captured and passed to `services` after each call.
    pub inherit_stdio: bool,
}

impl Console {
    /// The real terminal.
    #[must_use]
    pub fn terminal() -> Self {
        Self {
            services: Arc::new(|| Box::new(Terminal)),
            interactive: Terminal::interactive(),
            color: Terminal::color(),
            inherit_stdio: true,
        }
    }
}

impl std::fmt::Debug for Console {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Console")
            .field("interactive", &self.interactive)
            .field("color", &self.color)
            .field("inherit_stdio", &self.inherit_stdio)
            .finish_non_exhaustive()
    }
}

/// A loaded core or user plugin.
#[derive(Debug)]
struct Record {
    manifest: Manifest,
    grants: Vec<String>,
    source: Source,
    linked: bool,
}

#[derive(Debug)]
enum Source {
    Extension(Arc<dyn crate::Extension>),
    Core(Cow<'static, [u8]>),
    User { wasm: PathBuf, digest: String },
}

/// A Hullkit host: the CLI author's configuration, the installed plugins, and the engine.
pub struct Host {
    config: CliConfig,
    dirs: Dirs,
    pub(crate) console: Console,
    runtime: Runtime,
    registry: Registry,
    /// Core plugins in configuration order, then user plugins by full name: precedence order
    /// and hook order.
    records: Vec<Record>,
    core_count: usize,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("bin", &self.config.bin)
            .field("dirs", &self.dirs)
            .finish_non_exhaustive()
    }
}

impl Host {
    /// A host on the real terminal.
    ///
    /// # Errors
    ///
    /// See [`Host::with_console`].
    pub fn new(config: CliConfig) -> Result<Self, CoreError> {
        Self::with_console(config, Console::terminal())
    }

    /// A host writing through `console`. Directories come from the console's environment.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if the directories cannot be resolved, the engine cannot start, the
    /// registry is unreadable, or a core plugin is invalid or collides with another command.
    pub fn with_console(config: CliConfig, console: Console) -> Result<Self, CoreError> {
        let env_source = (console.services)();
        let dirs = Dirs::resolve(&config.dirname, &config.env_prefix(), &|name| {
            env_source.env(name)
        })?;
        let runtime = Runtime::new()?;
        let registry = Registry::load(&dirs.registry())?;
        let mut host = Self {
            config,
            dirs,
            console,
            runtime,
            registry,
            records: Vec::new(),
            core_count: 0,
        };
        for extension in host.config.extensions.clone() {
            let manifest = extension.manifest().clone();
            host.check_free(&manifest, None)?;
            host.records.push(Record {
                manifest,
                grants: Vec::new(),
                source: Source::Extension(extension),
                linked: false,
            });
        }
        for core in host.config.core_plugins.clone() {
            let manifest = hullkit_manifest::from_component(&core.wasm)?;
            host.check_free(&manifest, None)?;
            host.records.push(Record {
                manifest,
                grants: core.grants,
                source: Source::Core(core.wasm),
                linked: false,
            });
        }
        host.core_count = host.records.len();
        host.load_user_records();
        Ok(host)
    }

    /// The resolved directories.
    #[must_use]
    pub fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    /// The installed user plugins.
    #[must_use]
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    fn load_user_records(&mut self) {
        self.records.truncate(self.core_count);
        for plugin in &self.registry.plugins {
            self.records.push(Record {
                manifest: plugin.manifest.clone(),
                grants: plugin.grants.clone(),
                source: Source::User {
                    wasm: self.dirs.data.join(&plugin.wasm),
                    digest: plugin.digest.clone(),
                },
                linked: plugin.linked,
            });
        }
    }

    /// Fails if any of `manifest`'s command ids or aliases is a built-in or belongs to another
    /// plugin. `replacing` is the full name of a plugin being upgraded, whose commands are free.
    fn check_free(&self, manifest: &Manifest, replacing: Option<&str>) -> Result<(), CoreError> {
        let names = |c: &Command| {
            std::iter::once(c.id.clone())
                .chain(c.aliases.clone())
                .collect::<Vec<_>>()
        };
        for name in manifest.commands.iter().flat_map(names) {
            if BUILT_IN_COMMANDS.contains(&name.as_str()) {
                return Err(CoreError::CommandTaken {
                    command: name,
                    owner: "the CLI".to_owned(),
                });
            }
            for record in &self.records {
                let owner = record.manifest.full_name();
                if Some(owner.as_str()) == replacing {
                    continue;
                }
                if record
                    .manifest
                    .commands
                    .iter()
                    .flat_map(names)
                    .any(|taken| taken == name)
                {
                    return Err(CoreError::CommandTaken {
                        command: name,
                        owner,
                    });
                }
            }
        }
        Ok(())
    }

    /// Installs a plugin from its component bytes with the given grants, replacing an installed
    /// plugin of the same full name. This is the low-level step behind `plugins install`: it
    /// checks the plugin and records it, but asks no one for consent.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if the manifest is invalid, a grant was not requested, the plugin
    /// fails the install check, a command collides, or a file cannot be written.
    pub fn install(
        &mut self,
        wasm: &[u8],
        grants: Vec<String>,
    ) -> Result<&InstalledPlugin, CoreError> {
        let manifest = hullkit_manifest::from_component(wasm)?;
        let full_name = manifest.full_name();
        if self.records[..self.core_count]
            .iter()
            .any(|r| r.manifest.full_name() == full_name)
        {
            return Err(CoreError::CommandTaken {
                command: full_name,
                owner: "the CLI".to_owned(),
            });
        }
        for grant in &grants {
            if !manifest.permissions.iter().any(|p| &p.permission == grant) {
                return Err(CoreError::NotRequested(grant.clone()));
            }
        }
        self.check_free(&manifest, Some(&full_name))?;
        let digest = self.runtime.install(wasm, &self.dirs.precompiled())?;
        let hex = digest.trim_start_matches("sha256:");
        let relative = Path::new("plugins")
            .join(&manifest.publisher)
            .join(&manifest.name)
            .join(format!("{hex}.wasm"));
        crate::write_atomic(&self.dirs.data.join(&relative), wasm)?;
        let previous = self.registry.get(&full_name).map(|p| p.wasm.clone());
        self.registry.put(InstalledPlugin {
            manifest,
            digest,
            wasm: relative.clone(),
            grants,
            linked: false,
        });
        self.registry.save(&self.dirs.registry())?;
        if let Some(old) = previous.filter(|old| *old != relative) {
            let _ = std::fs::remove_file(self.dirs.data.join(old));
        }
        self.load_user_records();
        self.registry
            .get(&full_name)
            .ok_or_else(|| CoreError::Registry("the plugin vanished after install".to_owned()))
    }

    /// Removes an installed plugin's code and grants. Its private data is kept.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotInstalled`] or [`CoreError::Io`].
    pub fn uninstall(&mut self, full_name: &str) -> Result<InstalledPlugin, CoreError> {
        let removed = self
            .registry
            .remove(full_name)
            .ok_or_else(|| CoreError::NotInstalled(full_name.to_owned()))?;
        self.registry.save(&self.dirs.registry())?;
        let _ = std::fs::remove_file(self.dirs.data.join(&removed.wasm));
        self.load_user_records();
        Ok(removed)
    }

    /// The CLI author's configuration.
    #[must_use]
    pub fn config(&self) -> &CliConfig {
        &self.config
    }

    /// Replaces an installed plugin's grants. Each must be a permission the plugin requests.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotInstalled`], [`CoreError::NotRequested`], or [`CoreError::Io`] if
    /// the registry cannot be written.
    pub fn set_grants(&mut self, full_name: &str, grants: Vec<String>) -> Result<(), CoreError> {
        let plugin = self
            .registry
            .plugins
            .iter_mut()
            .find(|p| p.manifest.full_name() == full_name)
            .ok_or_else(|| CoreError::NotInstalled(full_name.to_owned()))?;
        if let Some(grant) = grants.iter().find(|g| {
            !plugin
                .manifest
                .permissions
                .iter()
                .any(|p| &p.permission == *g)
        }) {
            return Err(CoreError::NotRequested(grant.clone()));
        }
        plugin.grants = grants;
        self.registry.save(&self.dirs.registry())?;
        self.load_user_records();
        Ok(())
    }

    /// Runs one command line (the words after the CLI's name) and returns the exit code.
    pub fn run<S: AsRef<str>>(&mut self, argv: &[S]) -> u8 {
        let argv: Vec<String> = argv.iter().map(|a| a.as_ref().to_owned()).collect();
        let mut run = Run::new(self, &argv);
        let code = run.execute();
        let pending = run.extension.take();
        run.timings();
        drop(run);
        match pending {
            Some((extension, id, parsed)) => {
                let out = (self.console.services)();
                let mut context = crate::ExtensionContext { host: self, out };
                extension.run(&mut context, &id, &parsed)
            }
            None => code,
        }
    }

    fn help_cli(&self) -> hullkit_help::Cli<'_> {
        hullkit_help::Cli {
            bin: &self.config.bin,
            version: Some(&self.config.version),
            description: self.config.description.as_deref(),
            topic_separator: self.config.topic_separator.as_str(),
        }
    }

    fn help_index(&self) -> Index<'_> {
        let mut index = Index::new();
        for record in &self.records {
            index.add_plugin(&record.manifest, record.linked);
        }
        index
    }

    fn display(&self, id: &str) -> String {
        id.replace(':', self.config.topic_separator.as_str())
    }

    fn env(&self, name: &str) -> Option<String> {
        (self.console.services)()
            .env(name)
            .filter(|v| !v.is_empty())
    }

    fn debug(&self) -> bool {
        self.env(&format!("{}_DEBUG", self.config.env_prefix()))
            .is_some_and(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
    }

    /// The memory and command time limits for a plugin: its request or the default, then the
    /// environment overrides, all capped by policy.
    fn limits(&self, manifest: &Manifest) -> Limits {
        let policy = self.config.limits;
        let prefix = self.config.env_prefix();
        let number = |name: &str| {
            self.env(&format!("{prefix}_{name}"))
                .and_then(|v| v.parse::<u32>().ok())
        };
        let memory_mb = number("PLUGIN_MAX_MEMORY_MB")
            .or(manifest.limits.and_then(|l| l.memory_mb))
            .unwrap_or(policy.default_memory_mb)
            .min(policy.max_memory_mb);
        let time_ms = number("PLUGIN_TIMEOUT_MS")
            .or(manifest.limits.and_then(|l| l.time_ms))
            .unwrap_or(policy.default_time_ms)
            .min(policy.max_time_ms);
        Limits {
            memory_bytes: u64::from(memory_mb) * 1024 * 1024,
            time: Duration::from_millis(u64::from(time_ms)),
        }
    }
}

/// The state of one command line's run.
struct Run<'h> {
    host: &'h Host,
    argv: &'h [String],
    out: Box<dyn Services>,
    sessions: HashMap<usize, Session>,
    json: bool,
    /// An extension command to run once the run's borrow of the host ends.
    extension: Option<(Arc<dyn crate::Extension>, String, Parsed)>,
    timings: Vec<(&'static str, Duration)>,
    started: Instant,
}

impl<'h> Run<'h> {
    fn new(host: &'h Host, argv: &'h [String]) -> Self {
        Self {
            host,
            argv,
            out: (host.console.services)(),
            sessions: HashMap::new(),
            json: false,
            extension: None,
            timings: Vec::new(),
            started: Instant::now(),
        }
    }

    fn print(&mut self, text: &str) {
        self.out.write(Channel::Stdout, text.as_bytes());
    }

    fn eprint(&mut self, text: &str) {
        self.out.write(Channel::Stderr, text.as_bytes());
    }

    fn mark(&mut self, phase: &'static str) {
        self.timings.push((phase, self.started.elapsed()));
    }

    fn timings(&mut self) {
        if !self.host.debug() {
            return;
        }
        let mut previous = Duration::ZERO;
        let lines: Vec<String> = self
            .timings
            .iter()
            .map(|(phase, at)| {
                let line = format!(
                    "debug: {phase} {:.2} ms\n",
                    at.saturating_sub(previous).as_secs_f64() * 1000.0
                );
                previous = *at;
                line
            })
            .collect();
        for line in lines {
            self.eprint(&line);
        }
    }

    fn execute(&mut self) -> u8 {
        let host = self.host;
        let argv = self.argv;
        if argv.first().is_some_and(|a| a == "--version") {
            let text = format!(
                "{}/{} {}-{}\n",
                host.config.bin,
                host.config.version,
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            self.print(&text);
            return 0;
        }
        if argv.is_empty() || matches!(argv.first().map(String::as_str), Some("--help" | "-h")) {
            return self.help("");
        }
        if argv.first().is_some_and(|a| a == "help") {
            return self.help_command(argv.get(1..).unwrap_or_default());
        }

        self.hooks("init", None, &Event::Init(argv.to_vec()));
        self.mark("init hooks");

        let commands = || host.records.iter().map(|r| r.manifest.commands.as_slice());
        let space = host.config.topic_separator == TopicSeparator::Space;
        let route = route(&commands(), argv, space);
        self.mark("route");
        let (plugin, command, words) = match route {
            Route::Command {
                plugin,
                command,
                words,
            } => (plugin, command, words),
            Route::Topic { name } => {
                let rest = argv.iter().skip(name.split(':').count());
                if rest.clone().any(|a| a == "--help" || a == "-h") || rest.count() == 0 {
                    return self.help(&name);
                }
                return self.not_found(&name);
            }
            Route::NotFound { attempted } => return self.not_found(&attempted),
        };
        let record = &host.records[plugin];
        let declaration = &record.manifest.commands[command];
        let rest = &argv[words..];

        let parsed = match hullkit_parser::parse(declaration, rest, |name| host.env(name)) {
            Ok(parsed) => parsed,
            Err(error) => return self.usage_error(&declaration.id, &error),
        };
        self.mark("parse");
        if parsed.help {
            return self.help(&declaration.id);
        }
        self.json = parsed.json;
        if let Some(message) = &declaration.deprecation_message {
            let text = format!(
                "Warning: `{}` is deprecated. {message}\n",
                host.display(&declaration.id)
            );
            self.eprint(&text);
        }

        if let Source::Extension(extension) = &record.source {
            self.extension = Some((Arc::clone(extension), declaration.id.clone(), parsed));
            return 0;
        }
        self.command(plugin, &declaration.id, &parsed, rest)
    }

    /// Runs `prerun` hooks, the command, then `postrun` and `finally` hooks.
    fn command(&mut self, plugin: usize, id: &str, parsed: &Parsed, rest: &[String]) -> u8 {
        let host = self.host;
        let record = &host.records[plugin];
        let id = id.to_owned();
        let (flags, args) = convert(parsed);
        let prerun = Event::Prerun(PrerunEvent {
            command: id.clone(),
            flags: flags.clone(),
            args: args.clone(),
        });
        if let Some(failure) = self.hooks("prerun", Some(&id), &prerun) {
            self.finally(Some(&id), Some(failure));
            return 1;
        }
        self.mark("prerun hooks");
        let invocation = Invocation {
            command: id.clone(),
            flags,
            args,
            argv: rest.to_vec(),
            context: self.context(),
        };
        let time = host.limits(&record.manifest).time;
        let json = self.json;
        let outcome = self.session(plugin).and_then(|session| {
            session.set_json(json);
            session.run_command(&invocation, time)
        });
        self.mark("run");
        let (code, failure, json_result) = match outcome {
            Ok(outcome) => {
                self.forward(&outcome.stdout, &outcome.stderr);
                match outcome.result {
                    Ok(()) => {
                        if self.json
                            && let Some(json) = &outcome.json_result
                        {
                            let text = format!("{json}\n");
                            self.print(&text);
                        }
                        (0, None, outcome.json_result)
                    }
                    Err(error) => {
                        self.render_error(&error);
                        (error.exit_code.max(1), Some(error), None)
                    }
                }
            }
            Err(error) => {
                let failure = runtime_failure(&error);
                self.render_error(&failure);
                (error.exit_code(), Some(failure), None)
            }
        };
        if failure.is_none() {
            let json_result = if self.json { json_result } else { None };
            self.hooks(
                "postrun",
                Some(&id),
                &Event::Postrun(PostrunEvent {
                    command: id.clone(),
                    json_result,
                }),
            );
        }
        self.finally(Some(&id), failure);
        self.mark("postrun and finally hooks");
        code
    }

    fn context(&self) -> Context {
        let host = self.host;
        Context {
            cwd: std::env::current_dir()
                .map_or_else(|_| String::new(), |p| p.to_string_lossy().into_owned()),
            interactive: host.console.interactive,
            color: host.console.color,
            json: self.json,
            bin: host.config.bin.clone(),
            cli_version: host.config.version.clone(),
            topic_separator: host.config.topic_separator.as_str().to_owned(),
        }
    }

    /// The plugin's session, started on first use.
    fn session(&mut self, index: usize) -> Result<&mut Session, RuntimeError> {
        if !self.sessions.contains_key(&index) {
            let host = self.host;
            let record = &host.records[index];
            let plugin = load(host, record)?;
            let sandbox = sandbox(host, record, self.json);
            let services: Box<dyn Services> = Box::new(PluginServices {
                inner: (host.console.services)(),
                settings: host.dirs.settings(),
            });
            let session = host.runtime.start(&plugin, &sandbox, services)?;
            self.sessions.insert(index, session);
        }
        self.sessions
            .get_mut(&index)
            .ok_or_else(|| RuntimeError::Trap("the plugin session is missing".to_owned()))
    }

    /// Passes captured WASI output on to the console.
    fn forward(&mut self, stdout: &[u8], stderr: &[u8]) {
        if !stdout.is_empty() && !self.json {
            self.out.write(Channel::Stdout, stdout);
        }
        if !stderr.is_empty() {
            self.out.write(Channel::Stderr, stderr);
        }
    }

    /// Delivers `event` to every plugin subscribed to `name` (and, for command events, whose
    /// patterns cover `command`), in hook order. Returns the first failure that aborts the run.
    fn hooks(&mut self, name: &str, command: Option<&str>, event: &Event) -> Option<PluginError> {
        let host = self.host;
        let time = Duration::from_millis(u64::from(host.config.limits.hook_time_ms));
        let json = self.json;
        for (index, record) in host.records.iter().enumerate() {
            let subscribed = record.manifest.hooks.iter().any(|hook| {
                hook.event == name && command.is_none_or(|id| hook_matches(&hook.commands, id))
            });
            if !subscribed {
                continue;
            }
            let plugin = record.manifest.full_name();
            let result = self.session(index).and_then(|session| {
                session.set_json(json);
                session.run_hook(event, time)
            });
            match result {
                Ok(outcome) => {
                    self.forward(&outcome.stdout, &outcome.stderr);
                    match outcome.result {
                        Ok(HookOutcome::Handled(_) | HookOutcome::Proceed) => {}
                        Err(failure) if failure.abort && name == "prerun" => {
                            self.render_error(&failure.failure);
                            return Some(failure.failure);
                        }
                        Err(failure) => {
                            let text = format!(
                                "Warning: the {name} hook of {plugin} failed: {}\n",
                                failure.failure.message
                            );
                            self.eprint(&text);
                        }
                    }
                }
                Err(error) => {
                    let text = format!("Warning: the {name} hook of {plugin} failed: {error}\n");
                    self.eprint(&text);
                }
            }
        }
        None
    }

    fn finally(&mut self, command: Option<&str>, failure: Option<PluginError>) {
        let event = Event::Finally(FinallyEvent {
            command: command.map(str::to_owned),
            failure,
        });
        self.hooks("finally", command, &event);
    }

    fn not_found(&mut self, attempted: &str) -> u8 {
        let host = self.host;
        let event = Event::CommandNotFound(NotFoundEvent {
            attempted: attempted.to_owned(),
            argv: self.argv.to_vec(),
        });
        let time = Duration::from_millis(u64::from(host.config.limits.hook_time_ms));
        for (index, record) in host.records.iter().enumerate() {
            if !record
                .manifest
                .hooks
                .iter()
                .any(|h| h.event == "command-not-found")
            {
                continue;
            }
            if let Ok(outcome) = self.session(index).and_then(|s| s.run_hook(&event, time)) {
                self.forward(&outcome.stdout, &outcome.stderr);
                if let Ok(HookOutcome::Handled(code)) = outcome.result {
                    return code;
                }
            }
        }
        let commands = host.records.iter().map(|r| r.manifest.commands.as_slice());
        let mut text = format!("Error: command `{}` not found.\n", host.display(attempted));
        if let Some(close) = suggest(commands, attempted) {
            let _ = writeln!(
                text,
                "Did you mean `{} {}`?",
                host.config.bin,
                host.display(&close)
            );
        }
        let _ = writeln!(
            text,
            "Run `{} --help` to see every command.",
            host.config.bin
        );
        self.eprint(&text);
        NOT_FOUND_EXIT_CODE
    }

    fn usage_error(&mut self, id: &str, error: &UsageError) -> u8 {
        let host = self.host;
        let text = format!(
            "Error: {error}\nSee `{} {} --help`.\n",
            host.config.bin,
            host.display(id)
        );
        self.eprint(&text);
        error.exit_code()
    }

    fn render_error(&mut self, error: &PluginError) {
        let mut text = format!("Error: {}\n", error.message);
        for suggestion in &error.suggestions {
            let _ = writeln!(text, "Try this: {suggestion}");
        }
        self.eprint(&text);
    }

    fn help(&mut self, id: &str) -> u8 {
        let host = self.host;
        let options = Options {
            color: host.console.color,
            ..Options::default()
        };
        match DefaultRenderer.render(&host.help_cli(), &host.help_index(), id, &options) {
            Some(text) => {
                self.print(&text);
                0
            }
            None => self.not_found(id),
        }
    }

    fn help_command(&mut self, rest: &[String]) -> u8 {
        let host = self.host;
        if rest.iter().any(|a| a == "--json") {
            let json = hullkit_help::to_json(&host.help_cli(), &host.help_index());
            let text = format!(
                "{}\n",
                serde_json::to_string_pretty(&json).unwrap_or_default()
            );
            self.print(&text);
            return 0;
        }
        let words: Vec<String> = rest
            .iter()
            .filter(|a| !a.starts_with('-'))
            .cloned()
            .collect();
        if words.is_empty() {
            return self.help("");
        }
        let commands = || host.records.iter().map(|r| r.manifest.commands.as_slice());
        match route(
            &commands(),
            &words,
            host.config.topic_separator == TopicSeparator::Space,
        ) {
            Route::Command {
                plugin, command, ..
            } => {
                let id = host.records[plugin].manifest.commands[command].id.clone();
                self.help(&id)
            }
            Route::Topic { name } => self.help(&name),
            Route::NotFound { attempted } => self.not_found(&attempted),
        }
    }
}

/// Loads a plugin's compiled code.
fn load(host: &Host, record: &Record) -> Result<Plugin, RuntimeError> {
    match &record.source {
        Source::Extension(_) => Err(RuntimeError::Trap(
            "extensions do not run in the runtime".to_owned(),
        )),
        Source::Core(wasm) => host.runtime.load_embedded(wasm, &host.dirs.precompiled()),
        Source::User { wasm, digest } => host.runtime.load(wasm, digest, &host.dirs.precompiled()),
    }
}

/// A plugin's sandbox for this run.
fn sandbox(host: &Host, record: &Record, json: bool) -> Sandbox {
    let manifest = &record.manifest;
    let (data, cache, config) = host.dirs.plugin_state(&manifest.publisher, &manifest.name);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut sandbox = Sandbox::new(manifest.full_name(), cwd, PathBuf::new());
    sandbox.grants.clone_from(&record.grants);
    sandbox.home.clone_from(&host.dirs.home);
    sandbox.data_dir = data;
    sandbox.cache_dir = cache;
    sandbox.config_file = config;
    sandbox.limits = host.limits(manifest);
    host.config.bin.clone_into(&mut sandbox.cli_name);
    host.config.version.clone_into(&mut sandbox.cli_version);
    sandbox.color = host.console.color;
    sandbox.interactive = host.console.interactive;
    sandbox.json = json;
    sandbox.log_level = if host.debug() {
        Level::Debug
    } else {
        Level::Info
    };
    sandbox.stdio = if host.console.inherit_stdio {
        Stdio::Inherit
    } else {
        Stdio::Capture {
            stdin: Vec::new(),
            limit: 16 * 1024 * 1024,
        }
    };
    sandbox
}

/// The console's services, with CLI settings read from the user's settings file.
struct PluginServices {
    inner: Box<dyn Services>,
    settings: PathBuf,
}

impl Services for PluginServices {
    fn write(&mut self, channel: Channel, bytes: &[u8]) {
        self.inner.write(channel, bytes);
    }

    fn env(&self, name: &str) -> Option<String> {
        self.inner.env(name)
    }

    fn cli_value(&self, key: &str) -> Option<String> {
        let bytes = std::fs::read(&self.settings).ok()?;
        let settings: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&bytes).ok()?;
        match settings.get(key)? {
            serde_json::Value::String(text) => Some(text.clone()),
            serde_json::Value::Null => None,
            other => Some(other.to_string()),
        }
    }

    fn prompt(
        &mut self,
        prompt: hullkit_runtime::Prompt,
    ) -> Result<hullkit_runtime::Answer, hullkit_runtime::wit::prompt::PromptError> {
        self.inner.prompt(prompt)
    }

    fn secret(
        &mut self,
        op: hullkit_runtime::SecretOp<'_>,
    ) -> Result<Option<String>, hullkit_runtime::wit::secrets::SecretError> {
        self.inner.secret(op)
    }
}

/// A runtime failure as an error the user and `finally` hooks see.
fn runtime_failure(error: &RuntimeError) -> PluginError {
    PluginError {
        message: error.to_string(),
        code: match error {
            RuntimeError::TimeLimit(_) => "time-limit",
            RuntimeError::MemoryLimit(_) => "memory-limit",
            RuntimeError::Trap(_) => "crash",
            _ => "runtime",
        }
        .to_owned(),
        exit_code: error.exit_code(),
        suggestions: Vec::new(),
    }
}

/// Parsed values as the contract's flags and arguments.
fn convert(parsed: &Parsed) -> (Vec<types::Flag>, Vec<types::Arg>) {
    let value = |v: &hullkit_parser::Value| match v {
        hullkit_parser::Value::Boolean(b) => types::Value::Boolean(*b),
        hullkit_parser::Value::Text(t) => types::Value::Text(t.clone()),
        hullkit_parser::Value::Integer(i) => types::Value::Integer(*i),
        hullkit_parser::Value::Float(f) => types::Value::Float(*f),
        hullkit_parser::Value::DurationMs(ms) => types::Value::DurationMs(*ms),
    };
    let flags = parsed
        .flags
        .iter()
        .map(|f| types::Flag {
            name: f.name.clone(),
            values: f.values.iter().map(value).collect(),
        })
        .collect();
    let args = parsed
        .args
        .iter()
        .map(|a| types::Arg {
            name: a.name.clone(),
            values: a.values.iter().map(value).collect(),
        })
        .collect();
    (flags, args)
}
