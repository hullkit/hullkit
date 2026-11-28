//! Certifies that parsing, classifying and formatting permissions perform no heap activity.
//!
//! Run alone and serially, because the allocation counters are process-wide:
//! `cargo test -p hullkit-permissions --test no_alloc -- --test-threads=1`

use core::fmt::{self, Write as _};

use hullkit_alloc_counter::{CountingAllocator, snapshot};
use hullkit_permissions::{MAX_LEN, Permission};

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// A fixed-capacity `fmt::Write` sink that reports `fmt::Error` when full.
struct FixedBuf {
    bytes: [u8; MAX_LEN + 32],
    len: usize,
}

impl fmt::Write for FixedBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
        let slot = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        slot.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[test]
fn parse_risk_and_display_perform_no_heap_activity() {
    // Every accepted kind plus every refusal path, prepared before the baseline.
    let inputs = [
        "env:USER",
        "config:theme",
        "fs:read:$CWD",
        "fs:read:$HOME/projects",
        "fs:write:/tmp/build",
        "net:api.example.com:8443",
        "net:http://localhost:8080",
        "net:*.example.com",
        "secret:token",
        "exec:git:log",
        "host:acme:cli/auth@1",
        "",
        "disk:/",
        "env:1ST",
        "fs:read:/srv/../etc",
        "fs:read:/",
        "net:*",
        "net:example.com:0",
        "exec:/bin/sh",
    ];
    let mut sink = FixedBuf {
        bytes: [0; MAX_LEN + 32],
        len: 0,
    };
    let mut accepted = 0usize;

    let before = snapshot();
    for input in inputs {
        match Permission::parse(input) {
            Ok(permission) => {
                let _risk = permission.risk();
                sink.len = 0;
                let written = write!(sink, "{permission}");
                assert_eq!(written, Ok(()));
                accepted += 1;
            }
            Err(error) => {
                sink.len = 0;
                let written = write!(sink, "{error}");
                assert_eq!(written, Ok(()));
            }
        }
    }
    let after = snapshot();

    assert_eq!(before, after);
    assert_eq!(accepted, 11);
}
