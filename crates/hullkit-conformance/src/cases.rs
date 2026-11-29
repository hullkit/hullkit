//! The host conformance cases. Each one runs a command of the fixture plugin through the host;
//! the fixture's `init` hook writes `hook init argv=...` to standard error on every run that
//! reaches hooks.

/// One command line and what the contract requires the host to do with it.
#[derive(Clone, Copy, Debug)]
pub struct Case {
    /// A short name.
    pub name: &'static str,
    /// The words after the CLI's name.
    pub argv: &'static [&'static str],
    /// The exit code.
    pub code: u8,
    /// Standard output; `{os}`, `{arch}` and `{contract}` are filled in.
    pub stdout: &'static str,
    /// Standard error, likewise.
    pub stderr: &'static str,
}

/// Every case.
pub const CASES: &[Case] = &[
    // types: every value type, parsed and delivered by the host, with multiple flags, an env
    // fallback, a default, and a multiple argument.
    Case {
        name: "values: every type, delivered typed",
        argv: &[
            "values",
            "first",
            "r1",
            "r2",
            "-b",
            "--text",
            "hello world",
            "--int",
            "-5",
            "--float",
            "2.5",
            "--dur",
            "1m30s",
            "--pick",
            "b",
            "--file",
            "./f.txt",
            "--link",
            "https://x.dev/a",
            "--many",
            "m1",
            "--many",
            "m2",
        ],
        code: 0,
        stdout: "flag bool=bool:true\n\
                 flag text=text:hello world\n\
                 flag int=int:-5\n\
                 flag float=float:2.5\n\
                 flag dur=ms:90000\n\
                 flag pick=text:b\n\
                 flag file=text:./f.txt\n\
                 flag link=text:https://x.dev/a\n\
                 flag many=text:m1,text:m2\n\
                 flag fallback=text:from-env\n\
                 flag dflt=int:7\n\
                 arg first=text:first\n\
                 arg rest=text:r1,text:r2\n\
                 argv=first r1 r2 -b --text hello world --int -5 --float 2.5 --dur 1m30s --pick b --file ./f.txt \
                 --link https://x.dev/a --many m1 --many m2\n",
        stderr: "hook init argv=values first r1 r2 -b --text hello world --int -5 --float 2.5 --dur 1m30s --pick b \
                 --file ./f.txt --link https://x.dev/a --many m1 --many m2\n",
    },
    Case {
        name: "values: defaults, env fallback, absent boolean",
        argv: &["values", "only"],
        code: 0,
        stdout: "flag bool=bool:false\nflag fallback=text:from-env\nflag dflt=int:7\narg first=text:only\nargv=only\n",
        stderr: "hook init argv=values only\n",
    },
    Case {
        name: "values: usage error exits 2 before the command runs",
        argv: &["values"],
        code: 2,
        stdout: "",
        stderr: "hook init argv=values\nError: missing required argument <first>\nSee `conformance values --help`.\n",
    },
    Case {
        name: "context",
        argv: &["context"],
        code: 0,
        stdout: "bin=conformance version=1.0.0 separator=\" \" interactive=false color=false json=false cwd-set=true\n",
        stderr: "hook init argv=context\n",
    },
    // output: write, write-styled (color off), table, spinner, set-json-result.
    Case {
        name: "output",
        argv: &["output"],
        code: 0,
        stdout: "to stdout\nstyled\na    bb\n1    2\n333\nbad json: true\n",
        stderr: "hook init argv=output\nto stderr\nspun\n",
    },
    Case {
        name: "output: --json prints only the result",
        argv: &["json", "--json"],
        code: 0,
        stdout: "{\"ok\":true,\"n\":1}\n",
        stderr: "hook init argv=json --json\n",
    },
    Case {
        name: "output: without --json the result is not printed",
        argv: &["json"],
        code: 0,
        stdout: "text is hidden with --json\n",
        stderr: "hook init argv=json\n",
    },
    Case {
        name: "prompt: every prompt fails non-interactive without a terminal",
        argv: &["prompts"],
        code: 0,
        stdout: "text=Err(\"non-interactive\")\npassword=Err(\"non-interactive\")\nconfirm=Err(\"non-interactive\")\n\
                 select=Err(\"non-interactive\")\n",
        stderr: "hook init argv=prompts\n",
    },
    Case {
        name: "log: info and above by default",
        argv: &["log"],
        code: 0,
        stdout: "",
        stderr: "hook init argv=log\ninfo: hullkit/conformance: info message\nwarn: hullkit/conformance: warn message\n\
                 error: hullkit/conformance: error message\n",
    },
    Case {
        name: "config: private store and granted CLI settings",
        argv: &["config"],
        code: 0,
        stdout: "get-missing=Ok(None)\nset=Ok(())\nget=Ok(Some(\"blue\"))\ndelete=Ok(())\nget-deleted=Ok(None)\n\
                 invalid-key=Err(ConfigError::InvalidKey(\"no spaces\"))\ncli-granted=Ok(Some(\"eu-west\"))\n\
                 cli-denied=Err(ConfigError::Denied(\"config:secret-setting\"))\n",
        stderr: "hook init argv=config\n",
    },
    Case {
        name: "secrets: denied without a grant, unavailable without a keychain",
        argv: &["secrets"],
        code: 0,
        stdout: "get=Err(SecretError::Unavailable)\nset=Err(SecretError::Unavailable)\ndelete=Err(SecretError::Unavailable)\n\
                 denied=Err(SecretError::Denied(\"secret:other\"))\n",
        stderr: "hook init argv=secrets\n",
    },
    Case {
        name: "process: granted subcommand runs; others are denied or not found",
        argv: &["process"],
        code: 0,
        stdout: "granted: status=Some(0) stdout-starts-with-git=true\n\
                 other-subcommand: Some(ProcessError::Denied(\"exec:git:status\"))\n\
                 ungranted: Some(ProcessError::Denied(\"exec:sh:-c\"))\n\
                 missing: Some(ProcessError::NotFound(\"hullkit-conformance-missing\"))\n\
                 path: Some(ProcessError::Denied(\"exec:/bin/git:version\"))\n",
        stderr: "hook init argv=process\n",
    },
    Case {
        name: "host: info",
        argv: &["info"],
        code: 0,
        stdout: "cli=conformance version=1.0.0 contract={contract} os={os} arch={arch}\n",
        stderr: "hook init argv=info\n",
    },
    // WASI: captured streams are passed on after each call, so they follow output.write lines.
    Case {
        name: "wasi: streams, granted env only, cwd read-only, private dirs, clocks, random",
        argv: &["wasi"],
        code: 0,
        stdout: "env-granted=Some(\"granted-value\")\nenv-ungranted=None\nread-cwd=Ok(\"input file\\n\")\n\
                 write-cwd-denied=true\nprivate-data=Ok(())\nprivate-cache=Ok(())\nclocks=Ok(true) monotonic=true\n\
                 random-seeds-differ=true\nwasi stdout\n",
        stderr: "hook init argv=wasi\nwasi stderr\n",
    },
    Case {
        name: "commands: a structured error sets the exit code, and finally sees it",
        argv: &["fail"],
        code: 42,
        stdout: "",
        stderr: "hook init argv=fail\nError: conformance failure\nTry this: first\nTry this: second\n\
                 hook finally command=Some(\"fail\") failure=Some(\"conformance\")\n",
    },
    Case {
        name: "hooks: prerun, run, postrun and finally share one instance",
        argv: &["state"],
        code: 0,
        stdout: "prerun-seen=true\n",
        stderr: "hook init argv=state\nhook prerun command=state flags=0 args=0\nhook postrun command=state json=None\n\
                 hook finally command=Some(\"state\") failure=None\n",
    },
    Case {
        name: "routing: topic words",
        argv: &["topic", "nested"],
        code: 0,
        stdout: "nested ran\n",
        stderr: "hook init argv=topic nested\n",
    },
    Case {
        name: "routing: colon id",
        argv: &["topic:nested"],
        code: 0,
        stdout: "nested ran\n",
        stderr: "hook init argv=topic:nested\n",
    },
    Case {
        name: "routing: alias",
        argv: &["nested"],
        code: 0,
        stdout: "nested ran\n",
        stderr: "hook init argv=nested\n",
    },
    Case {
        name: "hooks: command-not-found can handle the input",
        argv: &["handled-by-hook"],
        code: 9,
        stdout: "",
        stderr: "hook init argv=handled-by-hook\nhook command-not-found attempted=handled-by-hook\n",
    },
    Case {
        name: "routing: not found exits 127",
        argv: &["nope"],
        code: 127,
        stdout: "",
        stderr: "hook init argv=nope\nhook command-not-found attempted=nope\nError: command `nope` not found.\n\
                 Run `conformance --help` to see every command.\n",
    },
    Case {
        name: "host: --version",
        argv: &["--version"],
        code: 0,
        stdout: "conformance/1.0.0 {os}-{arch}\n",
        stderr: "",
    },
];
