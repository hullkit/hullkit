//! The runtime against a real plugin: install checks, the cache, grants, limits and every host
//! interface.

mod support;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use hullkit_runtime::wit::hooks::{Event, NotFoundEvent, Outcome as HookOutcome, PrerunEvent};
use hullkit_runtime::wit::log::Level;
use hullkit_runtime::{Answer, CommandOutcome, Plugin, Runtime, RuntimeError, Sandbox, Stdio};
use support::{Dirs, Fake, TestResult, fixture, invocation};

/// One runtime and the compiled fixture, shared by every test.
fn shared() -> Result<&'static (Runtime, Plugin), String> {
    static SHARED: OnceLock<Result<(Runtime, Plugin), String>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            let runtime = Runtime::new().map_err(|e| e.to_string())?;
            let plugin = runtime.check(fixture()?).map_err(|e| e.to_string())?;
            Ok((runtime, plugin))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn sandbox(dirs: &Dirs) -> Sandbox {
    let mut sandbox = Sandbox::new("acme/fixture", dirs.work(), dirs.state());
    "acme".clone_into(&mut sandbox.cli_name);
    "2.1.0".clone_into(&mut sandbox.cli_version);
    sandbox
}

fn run(
    sandbox: &Sandbox,
    fake: &Fake,
    command: &str,
    argv: &[&str],
) -> Result<CommandOutcome, RuntimeError> {
    let (runtime, plugin) = shared().map_err(RuntimeError::Engine)?;
    runtime.run_command(plugin, sandbox, fake.boxed(), &invocation(command, argv))
}

#[test]
fn runs_a_command() -> TestResult {
    let dirs = Dirs::new()?;
    let fake = Fake::default();
    let outcome = run(&sandbox(&dirs), &fake, "hello", &["Ada"])?;
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(fake.stdout(), "hello Ada from acme\n");
    Ok(())
}

#[test]
fn plugin_errors_and_crashes() -> TestResult {
    let dirs = Dirs::new()?;
    let fake = Fake::default();
    let error = run(&sandbox(&dirs), &fake, "fail", &[])?
        .result
        .err()
        .ok_or("expected an error")?;
    assert_eq!(
        (error.message.as_str(), error.code.as_str(), error.exit_code),
        ("it broke", "broken", 3)
    );
    assert_eq!(error.suggestions, ["try again"]);

    let crash = run(&sandbox(&dirs), &fake, "trap", &[]);
    assert!(matches!(&crash, Err(RuntimeError::Trap(_))), "{crash:?}");
    Ok(())
}

#[test]
fn wasi_streams_are_captured() -> TestResult {
    let dirs = Dirs::new()?;
    let outcome = run(&sandbox(&dirs), &Fake::default(), "wasi-print", &[])?;
    assert_eq!(String::from_utf8_lossy(&outcome.stdout), "to wasi stdout\n");
    assert_eq!(String::from_utf8_lossy(&outcome.stderr), "to wasi stderr\n");
    Ok(())
}

#[test]
fn only_granted_env_vars_are_visible() -> TestResult {
    let dirs = Dirs::new()?;
    let mut fake = Fake::default();
    fake.env.insert("ACME_TOKEN".into(), "t0k3n".into());
    fake.env.insert("SECRET".into(), "hidden".into());
    let mut sandbox = sandbox(&dirs);
    sandbox.grants = vec!["env:ACME_TOKEN".into()];
    run(&sandbox, &fake, "env", &["ACME_TOKEN"])?;
    run(&sandbox, &fake, "env", &["SECRET"])?;
    assert_eq!(fake.stdout(), "Some(\"t0k3n\")\nNone\n");
    Ok(())
}

#[test]
fn files_outside_grants_are_unreachable() -> TestResult {
    let dirs = Dirs::new()?;
    std::fs::write(dirs.work().join("notes.txt"), "granted\n")?;
    std::fs::write(dirs.root.path().join("outside.txt"), "secret\n")?;
    let fake = Fake::default();

    let mut ungranted = sandbox(&dirs);
    run(&ungranted, &fake, "read", &["notes.txt"])?;

    ungranted.grants = vec!["fs:read:$CWD".into()];
    run(&ungranted, &fake, "read", &["notes.txt"])?;
    run(&ungranted, &fake, "read", &["../outside.txt"])?;
    run(&ungranted, &fake, "write", &["new.txt", "x"])?;

    ungranted.grants = vec!["fs:write:$CWD".into()];
    run(&ungranted, &fake, "write", &["new.txt", "x"])?;
    assert_eq!(
        fake.stdout(),
        "error: entity not found\ngranted\nerror: permission denied\nerror: permission denied\nwritten\n"
    );
    assert_eq!(std::fs::read_to_string(dirs.work().join("new.txt"))?, "x");
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinks_out_of_a_grant_are_refused() -> TestResult {
    let dirs = Dirs::new()?;
    std::fs::write(dirs.root.path().join("outside.txt"), "secret\n")?;
    std::os::unix::fs::symlink(
        dirs.root.path().join("outside.txt"),
        dirs.work().join("link.txt"),
    )?;
    let fake = Fake::default();
    let mut sandbox = sandbox(&dirs);
    sandbox.grants = vec!["fs:read:$CWD".into()];
    run(&sandbox, &fake, "read", &["link.txt"])?;
    assert!(fake.stdout().starts_with("error: "), "{}", fake.stdout());
    Ok(())
}

#[test]
fn private_directories_are_always_available() -> TestResult {
    let dirs = Dirs::new()?;
    let fake = Fake::default();
    let sandbox = sandbox(&dirs);
    assert_eq!(run(&sandbox, &fake, "private", &[])?.result, Ok(()));
    assert_eq!(fake.stdout(), "kept");
    assert_eq!(
        std::fs::read_to_string(sandbox.data_dir.join("note.txt"))?,
        "kept"
    );
    assert_eq!(
        std::fs::read_to_string(sandbox.cache_dir.join("tmp.txt"))?,
        "cached"
    );
    Ok(())
}

#[test]
fn time_limit() -> TestResult {
    let dirs = Dirs::new()?;
    let mut sandbox = sandbox(&dirs);
    sandbox.limits.time = Duration::from_millis(200);
    let start = std::time::Instant::now();
    let error = run(&sandbox, &Fake::default(), "spin", &[])
        .err()
        .ok_or("expected a time limit")?;
    assert!(matches!(error, RuntimeError::TimeLimit(_)), "{error:?}");
    assert_eq!(error.exit_code(), 124);
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    Ok(())
}

#[test]
fn memory_limit() -> TestResult {
    let dirs = Dirs::new()?;
    let mut sandbox = sandbox(&dirs);
    sandbox.limits.memory_bytes = 64 * 1024 * 1024;
    let error = run(&sandbox, &Fake::default(), "alloc", &[])
        .err()
        .ok_or("expected a memory limit")?;
    assert!(matches!(error, RuntimeError::MemoryLimit(_)), "{error:?}");
    assert_eq!(error.exit_code(), 125);
    assert_eq!(
        error.to_string(),
        "the plugin tried to use more than its 64 MiB memory limit"
    );
    Ok(())
}

#[test]
fn programs_need_an_exec_grant() -> TestResult {
    let dirs = Dirs::new()?;
    let fake = Fake::default();
    let mut sandbox = sandbox(&dirs);
    run(&sandbox, &fake, "exec", &["git", "push"])?;
    run(&sandbox, &fake, "exec", &["/bin/cat"])?;
    sandbox.grants = vec![
        "exec:git:status".into(),
        "exec:no-such-program-hullkit".into(),
    ];
    run(&sandbox, &fake, "exec", &["git", "push"])?;
    run(&sandbox, &fake, "exec", &["no-such-program-hullkit"])?;
    assert_eq!(
        fake.stdout(),
        "ProcessError::Denied(\"exec:git:push\")\n\
         ProcessError::Denied(\"exec:/bin/cat\")\n\
         ProcessError::Denied(\"exec:git:push\")\n\
         ProcessError::NotFound(\"no-such-program-hullkit\")\n"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn granted_programs_run() -> TestResult {
    let dirs = Dirs::new()?;
    let fake = Fake::default();
    let mut sandbox = sandbox(&dirs);
    sandbox.grants = vec!["exec:cat".into()];
    run(&sandbox, &fake, "exec", &["cat"])?;
    assert_eq!(fake.stdout(), "status=Some(0) stdout=\"from stdin\"\n");
    Ok(())
}

#[test]
fn config_store_and_cli_settings() -> TestResult {
    let dirs = Dirs::new()?;
    let mut fake = Fake::default();
    fake.settings.insert("region".into(), "eu".into());
    fake.settings.insert("token".into(), "hidden".into());
    let mut sandbox = sandbox(&dirs);
    sandbox.grants = vec!["config:region".into()];
    run(&sandbox, &fake, "config", &[])?;
    assert_eq!(
        fake.stdout(),
        "Ok(())\n\
         Ok(Some(\"blue\"))\n\
         Ok(None)\n\
         Err(ConfigError::InvalidKey(\"bad key\"))\n\
         Ok(())\n\
         Ok(None)\n\
         Ok(Some(\"eu\"))\n\
         Err(ConfigError::Denied(\"config:token\"))\n\
         Err(ConfigError::StoreFull(1048576))\n"
    );
    Ok(())
}

#[test]
fn secrets_need_a_grant_and_a_keychain() -> TestResult {
    let dirs = Dirs::new()?;
    let mut sandbox = sandbox(&dirs);
    sandbox.grants = vec!["secret:api-token".into()];

    let no_keychain = Fake::default();
    run(&sandbox, &no_keychain, "secret", &[])?;
    assert_eq!(
        no_keychain.stdout(),
        "Err(SecretError::Unavailable)\nErr(SecretError::Unavailable)\nErr(SecretError::Unavailable)\n\
         Err(SecretError::Denied(\"secret:other\"))\n"
    );

    let keychain = Fake {
        secrets: Arc::new(Mutex::new(Some(HashMap::new()))),
        ..Fake::default()
    };
    run(&sandbox, &keychain, "secret", &[])?;
    assert_eq!(
        keychain.stdout(),
        "Ok(None)\nOk(())\nOk(Some(\"s3cret\"))\nErr(SecretError::Denied(\"secret:other\"))\n"
    );
    Ok(())
}

#[test]
fn json_mode() -> TestResult {
    let dirs = Dirs::new()?;
    let fake = Fake::default();
    let mut sandbox = sandbox(&dirs);
    sandbox.json = true;
    let outcome = run(&sandbox, &fake, "json", &[])?;
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.json_result.as_deref(), Some(r#"{"ok":true}"#));
    assert_eq!(fake.stdout(), "");
    assert_eq!(fake.stderr(), "stderr still shows\n");
    Ok(())
}

#[test]
fn styles_tables_and_spinners() -> TestResult {
    let dirs = Dirs::new()?;
    let plain = Fake::default();
    let mut sandbox = sandbox(&dirs);
    run(&sandbox, &plain, "styled", &[])?;
    run(&sandbox, &plain, "table", &[])?;
    run(&sandbox, &plain, "spinner", &[])?;
    assert_eq!(
        plain.stdout(),
        "alert\nname    status\napi     healthy\nworker\n"
    );
    assert_eq!(plain.stderr(), "done\n");

    let colored = Fake::default();
    sandbox.color = true;
    sandbox.interactive = true;
    run(&sandbox, &colored, "styled", &[])?;
    run(&sandbox, &colored, "spinner", &[])?;
    assert_eq!(colored.stdout(), "\x1b[1;31malert\x1b[0m\n");
    assert_eq!(colored.stderr(), "working...\nstill working...\ndone\n");
    Ok(())
}

#[test]
fn logs_follow_the_level() -> TestResult {
    let dirs = Dirs::new()?;
    let mut sandbox = sandbox(&dirs);
    let info = Fake::default();
    run(&sandbox, &info, "log", &[])?;
    assert_eq!(info.stderr(), "warn: acme/fixture: careful\n");

    sandbox.log_level = Level::Debug;
    let debug = Fake::default();
    run(&sandbox, &debug, "log", &[])?;
    assert_eq!(
        debug.stderr(),
        "debug: acme/fixture: debug detail\nwarn: acme/fixture: careful\n"
    );
    Ok(())
}

#[test]
fn prompts_fail_when_nobody_can_answer() -> TestResult {
    let dirs = Dirs::new()?;
    let mut sandbox = sandbox(&dirs);
    let fake = Fake {
        answer: Some(Answer::Yes(true)),
        ..Fake::default()
    };
    run(&sandbox, &fake, "prompt", &[])?;
    sandbox.interactive = true;
    run(&sandbox, &fake, "prompt", &[])?;
    let text = fake.stdout();
    assert!(
        text.starts_with("Err(PromptError { code: 0, name: \"non-interactive\""),
        "{text}"
    );
    assert!(text.ends_with("\nOk(true)\n"), "{text}");
    Ok(())
}

#[test]
fn host_info() -> TestResult {
    let dirs = Dirs::new()?;
    let fake = Fake::default();
    run(&sandbox(&dirs), &fake, "info", &[])?;
    assert_eq!(
        fake.stdout(),
        format!("acme 2.1.0 {}\n", hullkit_wit::PACKAGE_VERSION)
    );
    Ok(())
}

#[test]
fn hooks() -> TestResult {
    let (runtime, plugin) = shared()?;
    let dirs = Dirs::new()?;
    let sandbox = sandbox(&dirs);
    let fake = Fake::default();
    let call = |event: &Event| runtime.run_hook(plugin, &sandbox, fake.boxed(), event);

    assert_eq!(
        call(&Event::Init(vec!["deploy".into()]))?.result,
        Ok(HookOutcome::Proceed)
    );
    let blocked = call(&Event::Prerun(PrerunEvent {
        command: "blocked".into(),
        flags: Vec::new(),
        args: Vec::new(),
    }))?;
    let failure = blocked.result.err().ok_or("expected a failure")?;
    assert!(failure.abort);
    assert_eq!(failure.failure.message, "blocked by policy");
    let handled = call(&Event::CommandNotFound(NotFoundEvent {
        attempted: "deplyo".into(),
        argv: Vec::new(),
    }))?;
    assert_eq!(handled.result, Ok(HookOutcome::Handled(3)));
    assert_eq!(fake.stdout(), "init [\"deploy\"]\nhandled deplyo\n");
    Ok(())
}

#[test]
fn inherited_stdio_still_runs() -> TestResult {
    let dirs = Dirs::new()?;
    let mut sandbox = sandbox(&dirs);
    sandbox.stdio = Stdio::Inherit;
    let outcome = run(&sandbox, &Fake::default(), "hello", &[])?;
    assert_eq!(outcome.result, Ok(()));
    assert_eq!(outcome.stdout, Vec::<u8>::new());
    Ok(())
}

#[test]
fn a_session_keeps_state_across_calls() -> TestResult {
    let (runtime, plugin) = shared()?;
    let dirs = Dirs::new()?;
    let sandbox = sandbox(&dirs);
    let mut session = runtime.start(plugin, &sandbox, Fake::default().boxed())?;
    let prerun = Event::Prerun(PrerunEvent {
        command: "count".into(),
        flags: Vec::new(),
        args: Vec::new(),
    });
    session.run_hook(&prerun, Duration::from_secs(5))?;
    let first = session.run_command(&invocation("count", &[]), Duration::from_secs(5))?;
    let second = session.run_command(&invocation("count", &[]), Duration::from_secs(5))?;
    // Each call returns only its own captured output.
    assert_eq!(String::from_utf8_lossy(&first.stdout), "count=2\n");
    assert_eq!(String::from_utf8_lossy(&second.stdout), "count=3\n");

    // A fresh session starts over.
    let fresh = run(&sandbox, &Fake::default(), "count", &[])?;
    assert_eq!(String::from_utf8_lossy(&fresh.stdout), "count=1\n");
    Ok(())
}

#[test]
fn a_failed_session_refuses_further_calls() -> TestResult {
    let (runtime, plugin) = shared()?;
    let dirs = Dirs::new()?;
    let mut session = runtime.start(plugin, &sandbox(&dirs), Fake::default().boxed())?;
    let crash = session.run_command(&invocation("trap", &[]), Duration::from_secs(5));
    assert!(
        matches!(&crash, Err(error) if error.exit_code() == 126),
        "{crash:?}"
    );
    let after = session.run_command(&invocation("hello", &[]), Duration::from_secs(5));
    assert!(matches!(after, Err(RuntimeError::Trap(_))));
    Ok(())
}

#[test]
fn each_call_has_its_own_time_limit() -> TestResult {
    let (runtime, plugin) = shared()?;
    let dirs = Dirs::new()?;
    let mut session = runtime.start(plugin, &sandbox(&dirs), Fake::default().boxed())?;
    let error = session
        .run_command(&invocation("spin", &[]), Duration::from_millis(100))
        .err()
        .ok_or("expected a time limit")?;
    assert_eq!(
        error.to_string(),
        "the plugin ran longer than its 100 ms time limit"
    );
    Ok(())
}
