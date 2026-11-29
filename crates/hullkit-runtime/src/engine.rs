//! The engine: install checks, the precompile cache, and calling plugins under limits.

use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::{Config, Engine, Store, Trap};
use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
use wasmtime_wasi::{FsPerms, WasiCtxBuilder};

use crate::bindings::{Plugin as PluginBindings, PluginPre};
use crate::error::{RuntimeError, describe};
use crate::grants::Grants;
use crate::host::{Limiter, State};
use crate::services::Services;
use crate::wit::hooks::{Event, HookFailure, Outcome as HookOutcome};
use crate::wit::types::{Invocation, PluginError};
use crate::{Sandbox, Stdio, fsutil};

/// How often the epoch advances; the time limit's resolution.
const TICK: Duration = Duration::from_millis(10);

/// Where the plugin sees its private data directory.
pub const GUEST_DATA_DIR: &str = "/hullkit/data";

/// Where the plugin sees its private cache directory.
pub const GUEST_CACHE_DIR: &str = "/hullkit/cache";

/// The digest of a plugin file, as `sha256:<hex>`.
#[must_use]
pub fn digest(wasm: &[u8]) -> String {
    let hash = Sha256::digest(wasm);
    let mut hex = String::with_capacity(7 + hash.len() * 2);
    hex.push_str("sha256:");
    for byte in hash {
        hex.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
        hex.push(char::from(b"0123456789abcdef"[usize::from(byte & 0xf)]));
    }
    hex
}

/// A compiled plugin, ready to instantiate.
#[derive(Clone)]
pub struct Plugin {
    pre: PluginPre<State>,
    digest: String,
}

impl Plugin {
    /// The digest of the plugin file it was compiled from.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }
}

impl std::fmt::Debug for Plugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plugin")
            .field("digest", &self.digest)
            .finish_non_exhaustive()
    }
}

/// What a call produced besides its result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome<T> {
    /// What the plugin returned.
    pub result: T,
    /// The JSON result the plugin set, if any.
    pub json_result: Option<String>,
    /// WASI standard output, when [`Stdio::Capture`] was used.
    pub stdout: Vec<u8>,
    /// WASI standard error, when [`Stdio::Capture`] was used.
    pub stderr: Vec<u8>,
}

/// The result of a command.
pub type CommandOutcome = Outcome<Result<(), PluginError>>;

/// The result of a hook.
pub type HookCallOutcome = Outcome<Result<HookOutcome, HookFailure>>;

/// Advances the engine's epoch every `tick` ([`TICK`] in use) until dropped.
struct Ticker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Ticker {
    fn start(engine: Engine, tick: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("hullkit-epoch".to_owned())
            .spawn(move || {
                // Parks rather than sleeps, so dropping the runtime wakes the thread at once
                // instead of waiting out the tick; re-parks after early wake-ups so ticks are
                // never short.
                let mut next = Instant::now() + tick;
                loop {
                    let now = Instant::now();
                    if flag.load(Ordering::SeqCst) {
                        return;
                    }
                    if now < next {
                        std::thread::park_timeout(next - now);
                        continue;
                    }
                    engine.increment_epoch();
                    next += tick;
                }
            })
            .ok();
        Self { stop, thread }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// The WebAssembly engine with every interface a Hullkit host provides.
pub struct Runtime {
    engine: Engine,
    linker: Linker<State>,
    _ticker: Ticker,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime").finish_non_exhaustive()
    }
}

impl Runtime {
    /// Starts an engine and its epoch thread.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::Engine`] if the engine or its linker cannot be set up.
    pub fn new() -> Result<Self, RuntimeError> {
        let mut config = Config::new();
        config.wasm_component_model(true);
        config.epoch_interruption(true);
        let engine = Engine::new(&config).map_err(|e| RuntimeError::Engine(describe(&e)))?;
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
            .map_err(|e| RuntimeError::Engine(describe(&e)))?;
        wasmtime_wasi_http::p2::add_only_http_to_linker_sync(&mut linker)
            .map_err(|e| RuntimeError::Engine(describe(&e)))?;
        PluginBindings::add_to_linker::<State, HasSelf<State>>(&mut linker, |state| state)
            .map_err(|e| RuntimeError::Engine(describe(&e)))?;
        let ticker = Ticker::start(engine.clone(), TICK);
        Ok(Self {
            engine,
            linker,
            _ticker: ticker,
        })
    }

    /// Identifies the engine's code format. Precompiled code from an engine with a different
    /// fingerprint is never loaded.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.engine
            .precompile_compatibility_hash()
            .hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }

    /// Compiles a plugin and checks it can run on this host: its imports must all be interfaces
    /// Hullkit provides, type-check against this host's versions, and it must export the
    /// contract's `commands` and `hooks`. No plugin code runs.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::Invalid`], [`RuntimeError::ForbiddenImport`] or
    /// [`RuntimeError::Incompatible`].
    pub fn check(&self, wasm: &[u8]) -> Result<Plugin, RuntimeError> {
        let component =
            Component::new(&self.engine, wasm).map_err(|e| RuntimeError::Invalid(describe(&e)))?;
        self.prepare(&component, digest(wasm))
    }

    fn prepare(&self, component: &Component, digest: String) -> Result<Plugin, RuntimeError> {
        for (name, _) in component.component_type().imports(&self.engine) {
            if !allowed_import(name) {
                return Err(RuntimeError::ForbiddenImport(name.to_owned()));
            }
        }
        let instance_pre = self
            .linker
            .instantiate_pre(component)
            .map_err(|e| RuntimeError::Incompatible(describe(&e)))?;
        let pre =
            PluginPre::new(instance_pre).map_err(|e| RuntimeError::Incompatible(describe(&e)))?;
        Ok(Plugin { pre, digest })
    }

    /// The cache file for a plugin digest on this engine.
    fn cache_path(&self, cache_dir: &Path, digest: &str) -> PathBuf {
        let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
        cache_dir.join(format!("{hex}-{}.cwasm", self.fingerprint()))
    }

    /// Checks a plugin as [`Runtime::check`] does, then writes its precompiled code to
    /// `cache_dir`, so the first run does not compile. Returns the plugin's digest.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Runtime::check`], or [`RuntimeError::Io`] if the cache cannot be
    /// written.
    pub fn install(&self, wasm: &[u8], cache_dir: &Path) -> Result<String, RuntimeError> {
        let component =
            Component::new(&self.engine, wasm).map_err(|e| RuntimeError::Invalid(describe(&e)))?;
        let plugin = self.prepare(&component, digest(wasm))?;
        self.write_cache(&component, cache_dir, plugin.digest())?;
        Ok(plugin.digest)
    }

    fn write_cache(
        &self,
        component: &Component,
        cache_dir: &Path,
        digest: &str,
    ) -> Result<(), RuntimeError> {
        let bytes = component
            .serialize()
            .map_err(|e| RuntimeError::Invalid(describe(&e)))?;
        let path = self.cache_path(cache_dir, digest);
        fsutil::write_atomic(&path, &bytes).map_err(RuntimeError::io("writing", path))
    }

    /// The plugin from the precompiled cache, if a usable cache file exists.
    fn cached(&self, cache_dir: &Path, digest: &str) -> Option<Plugin> {
        let cache = self.cache_path(cache_dir, digest);
        if !cache.is_file() {
            return None;
        }
        // SAFETY: wasmtime runs precompiled code as-is, so the file must be one wasmtime wrote.
        // Cache files are only ever written by `write_cache` on this machine, into the CLI's own
        // cache directory, named by the plugin's digest and this engine's fingerprint; wasmtime
        // also rejects files from other versions or settings. A local attacker who can write
        // that directory can already change the CLI itself.
        #[expect(unsafe_code, reason = "loading this host's own precompiled cache")]
        let loaded = unsafe { Component::deserialize_file(&self.engine, &cache) };
        self.prepare(&loaded.ok()?, digest.to_owned()).ok()
    }

    /// Loads an installed plugin: from the precompiled cache when it matches `digest` and this
    /// engine, otherwise by re-checking the plugin file against `digest`, compiling it and
    /// rewriting the cache.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::DigestMismatch`] if the plugin file changed since install, or the
    /// errors of [`Runtime::check`] and [`Runtime::install`].
    pub fn load(
        &self,
        wasm_path: &Path,
        digest: &str,
        cache_dir: &Path,
    ) -> Result<Plugin, RuntimeError> {
        if let Some(plugin) = self.cached(cache_dir, digest) {
            return Ok(plugin);
        }
        let wasm = std::fs::read(wasm_path).map_err(RuntimeError::io("reading", wasm_path))?;
        let actual = crate::digest(&wasm);
        if actual != digest {
            return Err(RuntimeError::DigestMismatch {
                expected: digest.to_owned(),
                actual,
            });
        }
        let component =
            Component::new(&self.engine, &wasm).map_err(|e| RuntimeError::Invalid(describe(&e)))?;
        let plugin = self.prepare(&component, actual)?;
        self.write_cache(&component, cache_dir, digest)?;
        Ok(plugin)
    }

    /// Loads a plugin embedded in the CLI's binary, such as a core plugin: from the precompiled
    /// cache when one matches its digest and this engine, otherwise by compiling it and writing
    /// the cache.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Runtime::check`], or [`RuntimeError::Io`] if the cache cannot be
    /// written.
    pub fn load_embedded(&self, wasm: &[u8], cache_dir: &Path) -> Result<Plugin, RuntimeError> {
        let digest = digest(wasm);
        if let Some(plugin) = self.cached(cache_dir, &digest) {
            return Ok(plugin);
        }
        let component =
            Component::new(&self.engine, wasm).map_err(|e| RuntimeError::Invalid(describe(&e)))?;
        let plugin = self.prepare(&component, digest)?;
        self.write_cache(&component, cache_dir, plugin.digest())?;
        Ok(plugin)
    }

    /// Instantiates a plugin in its sandbox. The session takes any number of command and hook
    /// calls, so state carries from one call to the next, as from a `prerun` hook to the command.
    /// Instantiation counts against `sandbox.limits.time`.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::Sandbox`] if the sandbox cannot be built, or the errors of a call
    /// if the plugin fails while starting.
    pub fn start(
        &self,
        plugin: &Plugin,
        sandbox: &Sandbox,
        services: Box<dyn Services>,
    ) -> Result<Session, RuntimeError> {
        let (wasi, pipes) = wasi_context(sandbox, services.as_ref())?;
        let deadline = Instant::now() + sandbox.limits.time;
        let state = State {
            wasi,
            table: wasmtime::component::ResourceTable::new(),
            http: wasmtime_wasi_http::WasiHttpCtx::new(),
            http_hooks: crate::http::HttpHooks {
                grants: Grants::new(sandbox.grants.clone()),
                deadline,
            },
            limiter: Limiter {
                max_memory: usize::try_from(sandbox.limits.memory_bytes).unwrap_or(usize::MAX),
                hit: false,
            },
            services,
            grants: Grants::new(sandbox.grants.clone()),
            plugin: sandbox.plugin.clone(),
            cwd: sandbox.cwd.clone(),
            config_file: sandbox.config_file.clone(),
            cli_name: sandbox.cli_name.clone(),
            cli_version: sandbox.cli_version.clone(),
            color: sandbox.color,
            interactive: sandbox.interactive,
            json: sandbox.json,
            log_level: sandbox.log_level,
            deadline,
            json_result: None,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limiter);
        store.epoch_deadline_trap();
        set_deadline(&mut store, sandbox.limits.time);
        let bindings = plugin
            .pre
            .instantiate(&mut store)
            .map_err(|error| classify(&error, &store, sandbox.limits))?;
        Ok(Session {
            store,
            bindings,
            pipes,
            limits: sandbox.limits,
            read: (0, 0),
            failed: false,
        })
    }

    /// Runs a command in a fresh session.
    ///
    /// # Errors
    ///
    /// Returns [`RuntimeError::TimeLimit`], [`RuntimeError::MemoryLimit`] or
    /// [`RuntimeError::Trap`] if the plugin did not return, or [`RuntimeError::Sandbox`] if its
    /// sandbox could not be built. A plugin's own error is in the outcome's `result`.
    pub fn run_command(
        &self,
        plugin: &Plugin,
        sandbox: &Sandbox,
        services: Box<dyn Services>,
        invocation: &Invocation,
    ) -> Result<CommandOutcome, RuntimeError> {
        self.start(plugin, sandbox, services)?
            .run_command(invocation, sandbox.limits.time)
    }

    /// Delivers a hook event in a fresh session.
    ///
    /// # Errors
    ///
    /// As [`Runtime::run_command`].
    pub fn run_hook(
        &self,
        plugin: &Plugin,
        sandbox: &Sandbox,
        services: Box<dyn Services>,
        event: &Event,
    ) -> Result<HookCallOutcome, RuntimeError> {
        self.start(plugin, sandbox, services)?
            .run_hook(event, sandbox.limits.time)
    }
}

/// One instance of a plugin, called once or more.
pub struct Session {
    store: Store<State>,
    bindings: PluginBindings,
    pipes: Pipes,
    limits: crate::Limits,
    /// How much captured standard output and error earlier calls returned.
    read: (usize, usize),
    /// A call trapped or hit a limit; the instance must not be entered again.
    failed: bool,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Sets whether the user passed `--json`, which drops plugin text on standard output. A
    /// session may start before flags are parsed, for an `init` hook, so the host sets this
    /// before the command runs.
    pub fn set_json(&mut self, json: bool) {
        self.store.data_mut().json = json;
    }

    /// Runs a command, limited to `time`.
    ///
    /// # Errors
    ///
    /// As [`Runtime::run_command`], and [`RuntimeError::Trap`] if an earlier call in this session
    /// failed.
    pub fn run_command(
        &mut self,
        invocation: &Invocation,
        time: Duration,
    ) -> Result<CommandOutcome, RuntimeError> {
        self.call(time, |bindings, store| {
            bindings
                .hullkit_plugin_commands()
                .call_run(store, invocation)
        })
    }

    /// Delivers a hook event, limited to `time`.
    ///
    /// # Errors
    ///
    /// As [`Session::run_command`].
    pub fn run_hook(
        &mut self,
        event: &Event,
        time: Duration,
    ) -> Result<HookCallOutcome, RuntimeError> {
        self.call(time, |bindings, store| {
            bindings.hullkit_plugin_hooks().call_on_event(store, event)
        })
    }

    fn call<T>(
        &mut self,
        time: Duration,
        f: impl FnOnce(&PluginBindings, &mut Store<State>) -> wasmtime::Result<T>,
    ) -> Result<Outcome<T>, RuntimeError> {
        if self.failed {
            return Err(RuntimeError::Trap(
                "an earlier call to this plugin failed".to_owned(),
            ));
        }
        let deadline = Instant::now() + time;
        self.store.data_mut().deadline = deadline;
        self.store.data_mut().http_hooks.deadline = deadline;
        self.store.data_mut().json_result = None;
        set_deadline(&mut self.store, time);
        let limits = crate::Limits {
            time,
            ..self.limits
        };
        let result = f(&self.bindings, &mut self.store).map_err(|error| {
            self.failed = true;
            classify(&error, &self.store, limits)
        })?;
        let (stdout, stderr) = match &self.pipes {
            Some((out, err)) => {
                let (out, err) = (out.contents(), err.contents());
                let fresh = (
                    out.get(self.read.0..).unwrap_or_default().to_vec(),
                    err.get(self.read.1..).unwrap_or_default().to_vec(),
                );
                self.read = (out.len(), err.len());
                fresh
            }
            None => Default::default(),
        };
        Ok(Outcome {
            result,
            json_result: self.store.data_mut().json_result.take(),
            stdout,
            stderr,
        })
    }
}

/// Sets the epoch deadline `time` from now.
fn set_deadline(store: &mut Store<State>, time: Duration) {
    let ticks = time.as_millis().div_ceil(TICK.as_millis()).max(1);
    store.set_epoch_deadline(u64::try_from(ticks).unwrap_or(u64::MAX));
}

/// Turns a failed call into the reason it failed.
fn classify(error: &wasmtime::Error, store: &Store<State>, limits: crate::Limits) -> RuntimeError {
    if store.data().limiter.hit {
        return RuntimeError::MemoryLimit(limits.memory_bytes);
    }
    if error.downcast_ref::<Trap>() == Some(&Trap::Interrupt) {
        return RuntimeError::TimeLimit(limits.time);
    }
    RuntimeError::Trap(describe(error))
}

/// Whether a component may import `name`: the contract's interfaces and the listed WASI ones.
fn allowed_import(name: &str) -> bool {
    let interface = name
        .split_once('@')
        .map_or(name, |(interface, _)| interface);
    interface.starts_with("hullkit:plugin/")
        || hullkit_wit::ALLOWED_WASI_INTERFACES.contains(&interface)
}

type Pipes = Option<(MemoryOutputPipe, MemoryOutputPipe)>;

/// Builds the WASI context from grants: only granted env vars and directories, plus the private
/// directories.
fn wasi_context(
    sandbox: &Sandbox,
    services: &dyn Services,
) -> Result<(wasmtime_wasi::WasiCtx, Pipes), RuntimeError> {
    let grants = Grants::new(sandbox.grants.clone());
    let mut builder = WasiCtxBuilder::new();
    builder.allow_blocking_current_thread(true);
    builder.arg(&sandbox.cli_name);
    for var in grants.env_vars() {
        if let Some(value) = services.env(var) {
            builder.env(var, value);
        }
    }
    let sandbox_error = |e: wasmtime::Error| RuntimeError::Sandbox(describe(&e));
    for (dir, writable) in grants.dirs(&sandbox.cwd, sandbox.home.as_deref()) {
        if !dir.is_dir() {
            continue;
        }
        let perms = if writable {
            FsPerms::ReadWrite
        } else {
            FsPerms::ReadOnly
        };
        let guest = dir.to_string_lossy().into_owned();
        builder
            .preopened_dir(&dir, &guest, perms)
            .map_err(sandbox_error)?;
        if dir == sandbox.cwd {
            builder
                .preopened_dir(&dir, ".", perms)
                .map_err(sandbox_error)?;
        }
    }
    for (dir, guest) in [
        (&sandbox.data_dir, GUEST_DATA_DIR),
        (&sandbox.cache_dir, GUEST_CACHE_DIR),
    ] {
        std::fs::create_dir_all(dir).map_err(RuntimeError::io("creating", dir.clone()))?;
        builder
            .preopened_dir(dir, guest, FsPerms::ReadWrite)
            .map_err(sandbox_error)?;
    }
    let pipes = match &sandbox.stdio {
        Stdio::Inherit => {
            builder.inherit_stdin().inherit_stdout().inherit_stderr();
            None
        }
        Stdio::Capture { stdin, limit } => {
            let out = MemoryOutputPipe::new(*limit);
            let err = MemoryOutputPipe::new(*limit);
            builder
                .stdin(MemoryInputPipe::new(stdin.clone()))
                .stdout(out.clone())
                .stderr(err.clone());
            Some((out, err))
        }
    };
    Ok((builder.build(), pipes))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::Ticker;

    #[test]
    fn dropping_the_ticker_does_not_wait_out_its_tick() {
        let ticker = Ticker::start(wasmtime::Engine::default(), Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(20));
        let start = Instant::now();
        drop(ticker);
        // Waiting out the tick would take most of a second; waking the thread takes microseconds.
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "{:?}",
            start.elapsed()
        );
    }
}
