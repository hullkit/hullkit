//! Host conformance: every case passes against a `hullkit-core` host.

#[test]
fn host_conformance() -> Result<(), String> {
    let fixture = hullkit_conformance::fixture()?;
    let failures = hullkit_conformance::run(&fixture)?;
    for failure in &failures {
        eprintln!(
            "FAIL {}\n--- expected ({})\n{}{}--- actual ({})\n{}{}",
            failure.case,
            failure.expected.code,
            failure.expected.stdout,
            failure.expected.stderr,
            failure.actual.code,
            failure.actual.stdout,
            failure.actual.stderr
        );
    }
    assert_eq!(
        failures.len(),
        0,
        "{} of {} cases failed",
        failures.len(),
        hullkit_conformance::CASES.len()
    );
    Ok(())
}
