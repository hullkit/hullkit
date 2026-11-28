//! `process.run`: runs a granted program with bounded output and time.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::wit::process::{Command, Completed, ProcessError};

/// Most bytes kept from each of a program's output streams.
pub const MAX_PROCESS_OUTPUT: u64 = 16 * 1024 * 1024;

/// How often a running program is checked.
const POLL: Duration = Duration::from_millis(5);

/// Runs `command` in `cwd` until it exits or `deadline` passes. The caller has already checked
/// the grant.
pub(crate) fn run(
    command: Command,
    cwd: &Path,
    deadline: Instant,
) -> Result<Completed, ProcessError> {
    let program = &command.program;
    if program.is_empty() || program.contains(['/', '\\']) || program == "." || program == ".." {
        return Err(ProcessError::Failed(format!(
            "`{program}` is not a bare program name; paths are refused"
        )));
    }
    let mut child = std::process::Command::new(program)
        .args(&command.args)
        .current_dir(cwd)
        .stdin(if command.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ProcessError::NotFound(program.clone())
            } else {
                ProcessError::Failed(e.to_string())
            }
        })?;

    let stdin = child
        .stdin
        .take()
        .zip(command.stdin)
        .map(|(mut pipe, bytes)| {
            std::thread::spawn(move || {
                // The program may exit without reading; that is not an error.
                let _ = pipe.write_all(&bytes);
            })
        });
    let over = Arc::new(AtomicBool::new(false));
    let stdout = child.stdout.take().map(|s| reader(s, Arc::clone(&over)));
    let stderr = child.stderr.take().map(|s| reader(s, Arc::clone(&over)));

    let status = wait(&mut child, deadline, &over);
    if let Some(thread) = stdin {
        let _ = thread.join();
    }
    let stdout = collect(stdout);
    let stderr = collect(stderr);
    let status = status?;
    if over.load(Ordering::Relaxed) {
        return Err(ProcessError::OutputTooLarge(MAX_PROCESS_OUTPUT));
    }
    Ok(Completed {
        status: status.code(),
        stdout,
        stderr,
    })
}

/// Waits for the child, killing it at the deadline or when it writes too much.
fn wait(
    child: &mut Child,
    deadline: Instant,
    over: &AtomicBool,
) -> Result<std::process::ExitStatus, ProcessError> {
    loop {
        if over.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ProcessError::OutputTooLarge(MAX_PROCESS_OUTPUT));
        }
        match child.try_wait() {
            Ok(Some(_)) if over.load(Ordering::Relaxed) => {
                return Err(ProcessError::OutputTooLarge(MAX_PROCESS_OUTPUT));
            }
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ProcessError::TimedOut);
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => return Err(ProcessError::Failed(e.to_string())),
        }
    }
}

type Reader = JoinHandle<Vec<u8>>;

/// Reads a stream on its own thread, keeping at most [`MAX_PROCESS_OUTPUT`] bytes. On more, it
/// sets `over` and stops reading, and the program is killed.
fn reader(stream: impl Read + Send + 'static, over: Arc<AtomicBool>) -> Reader {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let _ = stream.take(MAX_PROCESS_OUTPUT + 1).read_to_end(&mut kept);
        if u64::try_from(kept.len()).unwrap_or(u64::MAX) > MAX_PROCESS_OUTPUT {
            over.store(true, Ordering::Relaxed);
            kept.clear();
        }
        kept
    })
}

fn collect(reader: Option<Reader>) -> Vec<u8> {
    reader
        .and_then(|thread| thread.join().ok())
        .unwrap_or_default()
}
