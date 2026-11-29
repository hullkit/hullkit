//! Runs host conformance against a `hullkit-core` host. Prints each failure; exits 1 if any.

use std::process::ExitCode;

fn main() -> ExitCode {
    let fixture = match std::env::args().nth(1) {
        Some(path) => std::fs::read(&path).map_err(|e| format!("{path}: {e}")),
        None => hullkit_conformance::fixture(),
    };
    let failures = match fixture.and_then(|wasm| hullkit_conformance::run(&wasm)) {
        Ok(failures) => failures,
        Err(error) => {
            eprintln!("Error: {error}");
            return ExitCode::from(2);
        }
    };
    let total = hullkit_conformance::CASES.len();
    for failure in &failures {
        eprintln!(
            "FAIL {}\n  expected: {:?}\n  actual:   {:?}",
            failure.case, failure.expected, failure.actual
        );
    }
    println!(
        "host conformance: {} of {total} cases passed",
        total - failures.len()
    );
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
