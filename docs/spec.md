# Hullkit: WASM Plugin CLI Framework Spec

Status: draft, last updated 2026-11-28. The working copy of this spec is a shared Claude Doc; this file is the repository snapshot.

## Overview

Hullkit is a Rust framework for building CLIs that users extend with sandboxed WebAssembly plugins. It is split into 19 packages in five layers, following oclif's split: a contract, host libraries, host extensions, guest SDKs and developer tooling. Every plugin targets one versioned interface contract, so a plugin written by any developer, in any supported language, installs on any Hullkit host that provides the interfaces it imports.

**Goals**

- **CLI authors** get oclif's model: commands, topics, flags, help, hooks, bundled core plugins, installers and self-update.
- **Plugin authors** write plugins in Rust, JavaScript/TypeScript, Go or Python and publish one artifact that runs on every OS and CPU.
- **Users** install, update and remove plugins with explicit permissions and no install-time code.
- **Speed:** help, completion and command routing never load plugin code.

**Non-goals for 1.0**

- Running existing oclif npm plugins.
- Native (`dlopen`) plugins.
- Plugins that depend on other plugins or send each other events, for all of 1.x.
- Plugins drawing their own terminal UI beyond the host's prompt and output interfaces.

**Terms**

| Term | Meaning |
| --- | --- |
| Host | A CLI binary built with Hullkit |
| Plugin | A WASM component that adds commands and hooks |
| Core plugin | A plugin the CLI author bundles into the host binary |
| User plugin | A plugin the end user installs |
| Linked plugin | A local plugin project, for development |
| Host extension | A native Rust crate compiled into the host, with full privileges (for example the plugin manager) |
| Contract | The WIT package `hullkit:plugin` that hosts provide and plugins import |

**Findings that shape this design.** These were measured on Linux x86\_64 in the oclif study and the prototype in [`prototype/`](../prototype/).

| Finding | Design consequence |
| --- | --- |
| oclif runs one command in 101 ms; the WASM prototype runs one in 3.0 ms and shows help in 1.8 ms | Keep the WASM runtime; help reads only the plugin registry |
| oclif plugin installs run npm `postinstall` scripts | Installing a plugin never executes plugin code |
| oclif's code lets a core command beat a linked one, though its help text says the reverse | Precedence is one documented rule, and collisions fail at install |
| A plugin compiled per run costs about 28 ms; a local precompiled cache costs about 0 ms extra | Precompile at install and cache per host version |
| A cache file loaded by wasmtime can run arbitrary code if tampered with | Build caches locally only; never download them |
| The prototype's hand-written pointer ABI only works from Rust | Use the WASM component model and WIT so any language can target the contract |
| The prototype blocked all 7 escape attempts and enforced its 1 s and 256 MiB limits | Keep deny-by-default capabilities plus time and memory limits |

## Package architecture

The framework ships as 19 independently versioned packages in five layers, with dependencies pointing only downward. Plugins and SDKs depend on the contract layer alone, which is what makes a plugin portable across hosts and host versions.

| Package | Layer | Responsibility | oclif analog |
| --- | --- | --- | --- |
| `hullkit-wit` | Contract | The WIT package `hullkit:plugin`: every interface between host and plugin. No code. | `@oclif/core` interfaces |
| `hullkit-manifest` | Contract | Manifest schema (JSON Schema plus Rust types), parsing from the component's custom section, validation | `oclif.manifest.json` format |
| `hullkit-permissions` | Host library | Permission grammar, matching, policy merging, consent records | none (oclif has no permissions) |
| `hullkit-runtime` | Host library | wasmtime embedding: engine config, precompile cache, WASI context from grants, host-interface implementations, limits | `module-loader` in `@oclif/core` |
| `hullkit-parser` | Host library | Flags and args parsing driven by manifest declarations | `@oclif/core` parser |
| `hullkit-help` | Host library | Help, usage and topic rendering; replaceable by CLI authors | `@oclif/core` help, `@oclif/plugin-help` |
| `hullkit-core` | Host library | Config and directories, plugin registry, command and topic routing, hook dispatch, errors and exit codes, `run()` entry point | `@oclif/core` config, main, command |
| `hullkit-registry-client` | Host library | Resolve, download and verify plugins from OCI registries, HTTPS indexes, URLs and files | npm, as called by plugin-plugins |
| `hullkit-plugins` | Host extension | `plugins install/uninstall/update/link/list/inspect/permissions/reset` | `@oclif/plugin-plugins` |
| `hullkit-autocomplete` | Host extension | Shell completion generated from the registry | `@oclif/plugin-autocomplete` |
| `hullkit-update` | Host extension | Self-update of the host binary, release channels | `@oclif/plugin-update` |
| `hullkit-not-found` | Host extension | "Did you mean" suggestions and JIT plugin offers | `@oclif/plugin-not-found` |
| `hullkit-sdk` | Guest SDK | Rust plugin SDK: bindings, `#[command]` and `#[hook]` macros, manifest generation | `@oclif/core` Command class |
| `hullkit-sdk` (npm) | Guest SDK | JavaScript/TypeScript SDK, built with jco/ComponentizeJS | same |
| `hullkit-sdk-go` | Guest SDK | Go SDK, built with wit-bindgen-go and TinyGo | none |
| `hullkit-sdk-python` | Guest SDK | Python SDK, built with componentize-py | none |
| `hullkit` | Tooling | Developer CLI: scaffold, build, validate, manifest, readme, pack, publish, sign | `oclif` (the `oclif` CLI) |
| `hullkit-test` | Tooling | Test harness: run a plugin against a mock host with scripted capabilities | `@oclif/test` |
| `hullkit-conformance` | Tooling | Suite every host build and SDK must pass, including sandbox-escape fixtures | none |

**Rules that keep the split maintainable**

1. The contract layer depends on nothing. Host libraries depend only on the contract and on lower host libraries.
2. Host extensions use only `hullkit-core`'s public API, so a CLI author can drop or replace any of them, as with oclif core plugins.
3. Guest SDKs depend only on `hullkit-wit`. An SDK never imports host crates.
4. All packages live in one monorepo with independent semver per package. A change to `hullkit-wit` must land with matching SDK and conformance updates in the same pull request.
5. Each package has one owning team listed in `CODEOWNERS`; contract changes need approval from both the host and SDK owners. All packages are MIT licensed, matching oclif.

```mermaid
flowchart TB
  subgraph Tooling
    direction LR
    T1["hullkit (developer CLI)"]
    T2[hullkit-test]
    T3[hullkit-conformance]
  end
  subgraph Ext["Host extensions (optional, native Rust)"]
    direction LR
    E1[hullkit-plugins]
    E2[hullkit-autocomplete]
    E3[hullkit-update]
    E4[hullkit-not-found]
  end
  subgraph SDK["Guest SDKs"]
    direction LR
    S1["hullkit-sdk · Rust"]
    S2["hullkit-sdk (npm) · TypeScript"]
    S3["hullkit-sdk-go · Go"]
    S4["hullkit-sdk-python · Python"]
  end
  subgraph Lib["Host libraries"]
    direction LR
    L1[hullkit-core]
    L2[hullkit-runtime]
    L3[hullkit-parser]
    L4[hullkit-help]
    L5[hullkit-permissions]
    L6[hullkit-registry-client]
  end
  subgraph Contract["Contract (depends on nothing)"]
    direction LR
    C1["hullkit-wit (WIT contract)"]
    C2["hullkit-manifest (schema)"]
  end
  Tooling -->|scaffolds hosts| Ext
  Tooling -->|scaffolds plugins| SDK
  Ext -->|use the hullkit-core API only| Lib
  Lib -->|implement| Contract
  SDK -->|bind to WIT only| Contract
```

*Package layers: 19 packages; arrows point to dependencies.*

The right-hand path is the portability guarantee: a plugin and its SDK see nothing of the host except the contract, so any developer's plugin works on any host that provides that contract version.

## The universal plugin contract

Every plugin is a WASM **component** (component model, WASI 0.2) that targets the WIT package `hullkit:plugin@1`. The WIT source lives in [`crates/hullkit-wit/wit/`](../crates/hullkit-wit/wit/). Standard WASI interfaces cover files, environment, clocks, randomness and HTTP, so ordinary language libraries (Rust `std::fs`, JavaScript `fetch`, Python `requests`) work inside plugins. Hullkit-specific interfaces cover what WASI lacks: terminal output, prompts, configuration, secrets and running programs.

**What a plugin exports** (the host calls these)

| Export | Called when | Input | Output |
| --- | --- | --- | --- |
| `commands.run` | A user runs one of the plugin's commands | An invocation: command id, parsed flags and args, raw argv, and context (cwd, TTY, color, JSON mode, CLI name and version) | Exit code, or a structured error: message, code, exit code, suggestions |
| `hooks.on-event` | An event the plugin subscribed to fires | The event and its data | Continue, or handled-with-exit-code (only for `command-not-found`) |

The SDKs supply a no-op `hooks.on-event`, so a plugin without hooks writes no hook code.

**What the host provides** (the plugin imports these)

| Interface | Purpose | Permission needed |
| --- | --- | --- |
| `wasi:cli` (stdio, args, exit) | Standard streams | none |
| `wasi:cli/environment` | Only the env vars that were granted | `env:<VAR>` |
| `wasi:filesystem` | Only the directories that were granted, plus the plugin's private data and cache dirs | `fs:read:` / `fs:write:` |
| `wasi:http/outgoing-handler` | HTTP requests to granted hosts | `net:` |
| `wasi:clocks`, `wasi:random` | Time and randomness | none |
| `hullkit:plugin/output` | Styled text, tables, spinners, JSON output mode; the host applies themes, color and `--json` | none |
| `hullkit:plugin/prompt` | Text, confirm, select and password prompts; returns a `non-interactive` error when there is no TTY | none |
| `hullkit:plugin/log` | Leveled logging routed through the host's `--debug` and log files | none |
| `hullkit:plugin/config` | Read CLI config values; a private key-value store for the plugin | none for its own store; `config:<key>` for CLI keys |
| `hullkit:plugin/secrets` | Read and write named secrets in the OS keychain | `secret:<name>` |
| `hullkit:plugin/process` | Run a program and capture its output | `exec:<program>` |
| `hullkit:plugin/host` | CLI name, version, platform, topic separator, host API version | none |

Not provided in 1.0: `wasi:sockets` (raw TCP/UDP), spawning other plugins' commands, and direct terminal control.

**How portability is guaranteed**

1. **Imports are the compatibility check.** At install the host reads the component's import list. Every import must match an interface and version the host provides, or install fails and names what is missing. This import check, done with wasmtime's `instantiate_pre` before any plugin code runs, is the only compatibility gate. The manifest's `api` range is advisory (decided 2026-11-28).
2. **The contract follows semver.** Minor versions only add interfaces or functions; a host providing `hullkit:plugin@1.4` accepts plugins built for 1.0 to 1.4. Breaking changes need a new major version. Until milestone 5 freezes 1.0, drafts are versioned `0.x` (the first is `0.1.0`), and a `0.x` minor release may still change existing interfaces.
3. **Hosts can add CLI-specific interfaces.** A CLI author may provide their own WIT package (for example `acme:cli/auth@1`). Plugins that import it install only on hosts providing it, and the manifest's `requires` field states it so registries can filter.
4. **Old modules are converted, not supported.** WASI preview 1 modules, like the prototype's, are not accepted at runtime; `hullkit build` wraps them with the standard preview-1 adapter into a component.
5. **The conformance suite is the referee.** A host or SDK counts as compatible only if it passes `hullkit-conformance` for that contract version.

**Decision (2026-11-28): no lock-in to one CLI.** A plugin that imports only `hullkit:plugin` and standard WASI installs on every Hullkit host, whichever CLI it was written for. The only way a plugin is limited to particular CLIs is by importing a CLI-specific interface; the install error then names the missing interface. Registries and `plugins install` never use the manifest's `targets` field to refuse a plugin.

## Plugin package format and manifest

A published plugin is one `.wasm` component file. Its manifest is embedded in a `hullkit:manifest` custom section as JSON. Hosts, registries and tools read the manifest without executing any plugin code. Plugin authors never write the manifest by hand: the SDK generates it from command and flag declarations in code, and `hullkit build` embeds and validates it. The Rust types, the validation rules and a JSON Schema (`schema/manifest.schema.json`, for editors) live in [`crates/hullkit-manifest`](../crates/hullkit-manifest/).

**Identity.** A plugin's full name is `<publisher>/<name>` (for example `acme/deploy`), unique within a registry. A CLI may set a `plugin-prefix` so users can type a short name: `deploy` resolves to `acme/plugin-deploy`, as oclif's `scope` and `pluginPrefix` do.

**Manifest fields**

| Field | Required | Meaning |
| --- | --- | --- |
| `schema` | yes | Manifest schema version, `1` |
| `name`, `publisher`, `version` | yes | Identity; `version` is semver |
| `description`, `license`, `repository`, `homepage` | `description` yes | Shown in `plugins inspect` and registries; `license` is an SPDX id |
| `api` | yes | Contract range, for example `^1.2`. Advisory: registries filter by it and error messages cite it, but installs are decided by the import check |
| `requires` | no | Extra host interfaces with versions, for example `acme:cli/auth@^1` |
| `targets` | no | Advisory only: CLI ids the plugin was designed for, used as a registry search hint. It never blocks install, so the plugin still installs on any Hullkit host |
| `commands` | yes, at least one | See below |
| `topics` | no | Topic names and descriptions for help |
| `hooks` | no | Events the plugin subscribes to |
| `permissions` | no | Each entry: the permission, a `reason` shown at consent (required), and `optional` (default false) |
| `limits` | no | Requested memory and time limits; the host caps them by policy |

**Command entries** carry `id` (topics joined by `:`), `summary`, `description`, `examples` (in which help replaces `{bin}` with the host CLI's name and `{command}` with the command as typed in that CLI, since a plugin cannot know which host runs it), `aliases`, `hidden`, `state` (`stable`, `beta` or `deprecated`), `deprecation-message` (required when deprecated), `strict` (reject unknown args), `json` (supports `--json`), `flags` and `args`.

**Flag entries** carry `name`, `char`, `type`, `summary`, `required`, `multiple`, `default`, `options`, `env` (an env var that can supply the value), `exclusive`, `depends-on`, `allow-no` (adds `--no-<flag>`), `help-group` and `hidden`. Types are `boolean`, `string`, `integer`, `float`, `enum`, `path`, `url` and `duration`. **Arg entries** carry `name`, `type`, `summary`, `required`, `multiple`, `default` and `options`. JSON keys are kebab-case, and unknown keys are rejected so a typo fails instead of being ignored.

**Validation rules** (applied by `hullkit build`, registries and hosts alike)

- Names and command ids: lowercase letters, digits and `-`, at most 64 characters per segment; ids unique within the plugin.
- Every permission parses under the grammar in the permissions section and has a reason of at most 200 characters.
- Flag names, short chars and aliases are unique within a command; `exclusive` and `depends-on` name real flags.
- The manifest is at most 256 KiB, and there is exactly one `hullkit:manifest` section.
- Flag defaults are static values. Defaults computed at runtime, oclif's dynamic help, are not supported in 1.0.
- Defaults match their type (an array for `multiple`; durations in milliseconds) and must be one of `options` when options are given. `enum` values must list options; only `string` and `enum` may have them. A required flag or argument has no default.
- `--help`, `--json`, `--version` and `-h` are provided by the host on every command and cannot be declared. Boolean flags cannot be required or repeated, and only boolean flags may use `allow-no`.
- Command ids and aliases share one namespace and must each be unique. Required arguments come before optional ones, only the last argument may be `multiple`, and arguments cannot be boolean.
- Hook events are `init`, `prerun`, `postrun`, `finally`, `command-not-found`, `update` or `custom:<name>`. Only `prerun`, `postrun` and `finally` may be limited to command patterns (`*`, an id, or an id ending in `:*`).
- `requires` entries are `<namespace>:<package>/<interface>@<requirement>`; the `hullkit:plugin` contract itself is declared only with `api`.
- Validation reports every violation with its JSON path, not just the first.

The SDK must place the manifest only in the custom section. The prototype's macro also left a second copy in the data section, which wastes space and could confuse tools that scan the binary.

## Host runtime

The host decides everything it can from data, without loading plugin code: which command runs, whether the flags are valid, and what help shows. WASM code loads only when a command or a subscribed hook actually runs.

**CLI author configuration.** `hullkit.toml` plays the role of oclif's `package.json` `oclif` section and is compiled into the host at build time.

| Key | Meaning |
| --- | --- |
| `bin`, `dirname` | Command name and directory name for data, config and cache |
| `topic-separator` | `" "` or `":"` |
| `plugin-prefix` | Short-name expansion for installs |
| `core-plugins` | Plugins embedded in the binary, by path or registry reference with digest |
| `jit-plugins` | Plugins offered on first use, each pinned to a version range |
| `registries` | Ordered list of registries to resolve names against |
| `policy` | Default permission policy (see the permissions section) |
| `update` | Self-update channel and URL |
| `help`, `theme` | Help layout options and color theme |

Runtime overrides use scoped environment variables, as oclif does: `<BIN>_DATA_DIR`, `<BIN>_CONFIG_DIR`, `<BIN>_CACHE_DIR`, `<BIN>_DEBUG`, `<BIN>_REGISTRY`, `<BIN>_PLUGIN_TIMEOUT_MS`, `<BIN>_PLUGIN_MAX_MEMORY_MB`.

**Directories** follow each OS's conventions (XDG on Linux, `~/Library` on macOS, `%LOCALAPPDATA%` on Windows).

| Directory | Holds |
| --- | --- |
| data | `registry.json`, `plugins.lock`, consent records, each plugin's `.wasm`, each plugin's private data dir |
| cache | Precompiled code per plugin and engine fingerprint, each plugin's private cache dir |
| config | User settings and theme |

**What happens when a user runs a command**

1. Read `registry.json`: one file holding every installed plugin's manifest, grants and digest. Core plugin manifests are compiled into the binary.
2. Resolve the command id from argv using the topic separator, aliases and (if enabled) flexible taxonomy. If nothing matches, run `command-not-found` hooks, then `hullkit-not-found` suggests close matches or offers a JIT plugin.
3. Parse flags and args against the manifest with `hullkit-parser`: types, env fallbacks, `exclusive`, `depends-on`, `--json`. Usage errors exit with code 2 before any plugin loads.
4. Run `init` and `prerun` hooks.
5. Load the plugin. Use the precompiled cache if its key (plugin digest plus engine fingerprint) matches. Otherwise re-verify the `.wasm` digest, recompile, and write the cache atomically.
6. Instantiate the plugin with only its grants: WASI context, private directories, host interfaces with permission checks, and memory and time limits.
7. Call `commands.run`. Render a structured error with its suggestions, or name the limit that was hit.
8. Run `postrun` and `finally` hooks, then exit.

**Precedence.** Host built-in commands come first, then core plugins, then user plugins. A user plugin that collides with any existing command is rejected at install. A linked plugin may only replace the installed copy of the same plugin, never another plugin's commands, and help marks linked commands. This is one written rule, unlike oclif, whose code and help text disagree.

**Help** is rendered by `hullkit-help` entirely from manifests: root help groups commands by topic and plugin, and command help shows usage, args, grouped flags, examples and aliases. `--help` and `help --json` (for tooling) never load WASM. Only CLI authors can replace the help renderer; plugins cannot.

**Exit codes**

| Code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | The plugin returned an error (or the error's own `exit-code`, when it is not 0), or a `prerun` hook aborted |
| 2 | Usage error: unknown flag, bad value, missing arg |
| 77 | Permission denied by policy, or consent refused |
| 124 | Plugin hit its time limit |
| 125 | Plugin hit its memory limit |
| 126 | Plugin crashed (a trap) |
| 127 | Command not found |

**Process model.** One command per process. Each plugin gets at most one instance per process, shared by its hooks and its command, so state can carry from `prerun` to `run`. Hooks from different plugins run one after another in a fixed order. `--debug` prints timings for each phase, like oclif's performance markers.

## Permissions and security

A plugin can do nothing outside its own memory and private directories unless a permission allows it. Three layers decide what is granted: the CLI author's policy, an optional organization policy, and the user's consent. The most restrictive layer wins. Grants are applied when the plugin is instantiated (WASI) and checked on every host call.

**Permission grammar**

| Permission | Grants | Risk |
| --- | --- | --- |
| `env:<VAR>` | Read one environment variable | low |
| `config:<key>` | Read one key of the CLI's config | low |
| `fs:read:<dir>` | Read files under `<dir>`: `$CWD`, `$HOME/<sub>` or an absolute path | low for `$CWD`, otherwise medium |
| `fs:write:<dir>` | Read and write under `<dir>` | medium |
| `net:<host>[:<port>]` | HTTPS to that host (port 443 unless given); `net:http://<host>:<port>` for plain HTTP | medium |
| `net:*.<domain>` | HTTPS to any subdomain of `<domain>` | high |
| `secret:<name>` | Read and write one named keychain secret | medium |
| `exec:<program>:<subcommand>` | Run `<program>` only when its first argument is `<subcommand>` | medium |
| `exec:<program>` | Run `<program>` with any arguments | high |
| `host:<interface>` | Use a CLI-specific host interface | set by the CLI author |

Not grantable: a bare `*` host, `fs` access to `/` or the whole of `$HOME`, and raw sockets. Every plugin always gets its own private data and cache directories without asking; it sees them at `/hullkit/data` and `/hullkit/cache`, whatever the host's real paths are.

**Policy layers**

| Layer | Set by | Can |
| --- | --- | --- |
| CLI policy | CLI author in `hullkit.toml` | Allow or deny permission patterns, cap the risk level for user plugins, require signatures, restrict publishers, set limit maximums |
| Organization policy | IT, via a file at a fixed system path or a path in an env var | Only tighten the CLI policy: for example forbid `exec:` or allow only listed plugins |
| User consent | The user at install or upgrade | Approve or decline each requested permission; revoke later |

**Consent**

- At install, the prompt lists each permission with its risk and the plugin's stated reason. Closed or empty stdin counts as "no".
- Consent is given at install time only. In CI or any other non-interactive run, `--approve <permission>,…` (or `<BIN>_APPROVE`) grants exactly the listed permissions. The install fails with exit code 77 and prints the requested permissions unless the list matches them exactly, so an update that asks for more breaks the pipeline instead of being granted silently. There is no blanket `--yes`.
- Optional permissions can be declined without blocking the install. The plugin then gets `denied` errors and must degrade gracefully. Declining a required permission aborts the install.
- On upgrade, only newly requested permissions are prompted for. Permissions the new version no longer requests are dropped.
- `plugins permissions <name>` shows grants; `--revoke <permission>` removes one.
- For `exec:`, the program's resolved path is recorded at consent. If PATH later resolves it elsewhere, the host asks again.

**Runtime enforcement**

- WASI environment and directory preopens are built only from grants, so a `../` or an absolute path outside a grant fails.
- The HTTP handler checks every request and every redirect hop against `net:` grants. `wasi:http` never follows redirects itself, so each hop is a new request from the plugin and is checked like the first. The host resolves names itself and connects only to the addresses it checked, so DNS rebinding cannot reach an address that was refused. HTTPS trusts the operating system's certificate store, so corporate root certificates work. Connect and read timeouts are capped at the plugin's remaining time, because a host call waiting on the network is not stopped by the time limit's watchdog.
- Requests to private, loopback and link-local addresses (for example the cloud metadata address 169.254.169.254) are refused unless a grant names that exact address.
- Default limits: 256 MiB of memory and 30 s of run time, enforced by an epoch watchdog. CLI policy sets the maximums; a manifest may request less or more, up to those maximums.
- An optional audit log (`<BIN>_AUDIT_LOG`) records every permission-checked call with plugin, permission and target.

**Supply chain**

| Threat | Mitigation |
| --- | --- |
| Code runs during install (oclif's npm `postinstall`) | Install never executes plugin code; the manifest is read from a custom section |
| Tampered download | SHA-256 digest checked against the registry or `--sha256`, then pinned in `plugins.lock` |
| Impersonated publisher | Sigstore signatures tied to the publisher's identity (for example their CI workflow); minisign keys for offline use; policy can require either |
| Tampered precompiled cache | Caches are built locally only, keyed by digest and engine fingerprint; the `.wasm` digest is re-checked before any recompile |
| Malicious registry metadata | Static indexes use TUF from 1.0, which also blocks rolled-back and frozen metadata |
| Over-broad `exec:` grant | Marked high risk; subcommand-scoped form preferred; policy can forbid it |

## Hooks and lifecycle events

Plugins subscribe to events in their manifest and receive them through `hooks.on-event`. Each subscription can be scoped to command patterns, so the host loads a plugin for a hook only when it applies. oclif instead loads every subscribed hook module on every run.

| Event | Fires | Data | Effect of the hook's result |
| --- | --- | --- | --- |
| `init` | After config loads, before the command is resolved | argv | Warning only; cannot stop the command |
| `prerun` | After flags parse, before `run` | Command id, parsed flags and args | An error with `abort` set stops the command with exit code 1 |
| `postrun` | After a successful `run` | Command id, exit code, JSON result if `--json` | Warning only |
| `finally` | Always, last | Command id, error if any | Warning only |
| `command-not-found` | No command matches | Attempted id, argv | The first hook that returns handled-with-exit-code ends the run |
| `update` | After the host updates itself | Old and new version | Warning only |
| `custom:<name>` | When the CLI author's code emits it | A payload whose schema the CLI author declares in `hullkit.toml` | Defined by the CLI author |

**Rules**

- **Scope.** A subscription may list command patterns, for example `prerun` for `deploy:*`. Unscoped `init` and `prerun` subscriptions load the plugin on every command (about 3 ms each, from the prototype), so `hullkit build` warns about them.
- **Order.** Host extensions run first, then core plugins in `hullkit.toml` order, then user plugins sorted by name. Order never depends on install order.
- **Time.** Each hook call has a 5 s limit by default. A hook that hits it counts as failed.
- **Permissions.** A hook runs with its plugin's grants only. It cannot widen what the command it observes can do.
- **No install-time events for WASM plugins.** Plugins do first-run setup lazily on their first command. This is what keeps installs free of plugin code.
- **Privileged hooks are native.** Install-time checks that need full privileges, such as signature checks of the kind Salesforce's `plugin-trust` does through `plugins:preinstall`, are written as host extensions in Rust using `hullkit-core`'s hook API, not as WASM plugins.
- **No plugin-to-plugin events in 1.x.** Plugins cannot emit events to other plugins.

## Distribution

Authors publish one `.wasm` file per version to an OCI registry or a static HTTPS index. Users install by name, reference, URL or file. Installing runs fetch, verify, validate, consent, precompile and record, and no plugin code executes along the way.

**Install sources**

| Form | Example | Notes |
| --- | --- | --- |
| Name | `deploy`, `acme/deploy@^1.2` | Resolved through the CLI's registries in order; short names use `plugin-prefix` |
| OCI reference | `oci://ghcr.io/acme/deploy:1.2.0` or `…@sha256:<digest>` | Works with GHCR, ECR, Docker Hub and other OCI registries |
| URL | `https://example.com/deploy-1.2.0.wasm --sha256 <hex>` | `--sha256` required unless policy allows unpinned URLs |
| File | `./deploy.wasm` | For air-gapped installs, with an optional signature bundle next to it |
| Link | `plugins link ../deploy` | Development only: rebuilds with `hullkit build --watch` and loads the output |

**Registries.** There is no central Hullkit registry at 1.0. Each CLI uses one or both of two formats:

- **OCI:** the plugin is an artifact with media type `application/wasm`, and its Sigstore signature is stored alongside.
- **Static HTTPS index**, in the style of crates.io's sparse index: one signed JSON file per plugin at `index/<publisher>/<name>.json`. It can be hosted on S3 or GitHub Pages. Each version entry lists its digest, download URL, contract range, `requires`, a permission summary, the signature bundle and a `yanked` flag.

**Index security.** Static indexes use TUF from 1.0: root, targets, snapshot and timestamp roles, each with an expiry, so clients reject tampered, rolled-back or frozen metadata. The root key is kept offline; `hullkit publish` updates the targets and snapshot metadata, and a scheduled job re-signs the timestamp. Plugins served from OCI registries rely on their per-artifact Sigstore signatures.

A CLI author can run a private registry or point at a company mirror; `<BIN>_REGISTRY` overrides it at runtime.

**Publishing** (plugin author)

1. `hullkit build --release` compiles the component and embeds the manifest.
2. `hullkit validate` checks the manifest, imports and permissions, and runs the plugin's own tests against `hullkit-test`.
3. `hullkit sign` signs the file, normally keyless through Sigstore from CI.
4. `hullkit publish --registry <name>` uploads the artifact and updates the index. `hullkit yank` marks a version unusable for new installs.

The same file serves every OS and CPU, so there is no build matrix. In the native-plugin test, building for Windows, Linux ARM or macOS failed without extra toolchains.

**Installing** (`plugins install`)

1. Resolve the source to a version and digest.
2. Download, with a size cap (50 MiB by default).
3. Check the SHA-256 digest, then the signature if policy requires one.
4. Read the manifest. Check the component's imports against the host's contract and any CLI-specific interfaces it `requires`. The manifest's `targets` field is never checked.
5. Reject command collisions.
6. Evaluate CLI and organization policy, then ask for consent.
7. Precompile locally. This took 70 ms for a 158 KB plugin in the prototype.
8. Write files into a temp directory and rename it into place. Update `registry.json` and `plugins.lock` atomically.

**Lifecycle commands**

| Command | Behavior |
| --- | --- |
| `plugins update [name]` | Newest version within the recorded range (caret by default); shows a permission diff; the old version stays active until the new one is fully installed |
| `plugins rollback <name>` | Restores the previous version, which is kept on disk |
| `plugins uninstall <name>` | Removes code, cache and grants; asks before deleting the plugin's private data (`--keep-data` skips the question) |
| `plugins reset` | Removes all user plugins |
| `plugins export` / `import` | Writes or installs a `plugins.lock` with exact digests, so a team shares one set; grants are not imported, so each user approves interactively or CI passes --approve |
| `plugins list` / `inspect` / `permissions` | Show installed plugins, details, and grants |

**JIT plugins.** The CLI author lists them in `hullkit.toml` with a version range. Their command summaries are compiled into the host, so help shows them. On first use the host asks for consent, installs the plugin and runs the command, as oclif's `jit_plugin_not_installed` flow does.

**Packaging the host** (CLI author). `hullkit pack` builds tarballs, `.deb`, macOS `.pkg` and Windows installers, and `hullkit upload` publishes them, mirroring the `oclif` CLI's `pack` and `upload` commands. Core plugins are embedded in the binary at build time. `hullkit-update` handles self-update.

## Developer tooling and SDKs

One developer CLI, `hullkit`, serves both audiences, as the `oclif` CLI does: CLI authors scaffold and package hosts, and plugin authors scaffold, build, test and publish plugins. Every SDK offers the same model (declare commands and flags in code, get typed values, call host interfaces idiomatically), so a plugin's language is invisible to users and hosts.

**`hullkit` commands**

| Command | Audience | Does | oclif analog |
| --- | --- | --- | --- |
| `hullkit new cli <name>` | CLI author | Rust host project with `hullkit.toml`, default host extensions, an example command and CI for packaging | `oclif generate` |
| `hullkit new plugin <name> --lang <lang>` | Plugin author | Plugin project in Rust, TypeScript, Go or Python, with tests and a CI workflow for build, sign and publish | `oclif generate` |
| `hullkit add command <id>` / `hullkit add hook <event>` | Both | Adds a command or hook stub and its test | `oclif generate command` / `generate hook` |
| `hullkit build [--release] [--watch]` | Plugin author | Compiles to a component, generates and embeds the manifest, wraps preview-1 modules with the adapter | `tsc` plus `oclif manifest` |
| `hullkit validate` | Plugin author | Checks manifest, imports and permission reasons; warns about unscoped `init` and `prerun` hooks | none |
| `hullkit run <cmd> [args]` | Plugin author | Runs the plugin in a development host without installing it | `bin/dev.js` |
| `hullkit test` | Plugin author | Runs tests through `hullkit-test` | `@oclif/test` |
| `hullkit readme` | Both | Generates command docs from manifests | `oclif readme` |
| `hullkit sign`, `hullkit publish`, `hullkit yank` | Plugin author | Signs and publishes to a registry; yanks a version | `npm publish` |
| `hullkit pack <target>`, `hullkit upload <target>` | CLI author | Builds and uploads installers for tarballs, deb, macOS and Windows | `oclif pack`, `oclif upload` |

**What every SDK must provide**

1. Command, flag, arg and hook declarations in the language's natural style (Rust attributes, TypeScript decorators or objects, Go struct tags, Python decorators), from which the build generates the manifest.
2. Flags and args delivered as typed values: the host has already parsed and validated them.
3. Idiomatic access to host interfaces: output, prompts, config, secrets and process. HTTP goes through the language's normal client over `wasi:http`.
4. Errors that map to the contract's structured error (message, code, exit code, suggestions).
5. A test helper wrapping `hullkit-test`, and API docs generated from the same WIT.
6. Builds against the oldest contract minor the plugin needs. TypeScript and Python components import every function of an interface they use, so building against a newer minor than necessary stops a plugin installing on older hosts ([experiment](../experiments/language-components/README.md)).

**Language support**

| Language | Toolchain | Tier at 1.0 | Notes |
| --- | --- | --- | --- |
| Rust | `cargo-component`, `wit-bindgen` | 1 | Reference SDK; the prototype was Rust |
| TypeScript / JavaScript | `jco` with ComponentizeJS | 1 | Embeds a JS engine: a minimal plugin is 12 MB, precompiles in about 5 s at install, and starts in 3 ms ([experiment](../experiments/language-components/README.md)) |
| Go | TinyGo with `wit-bindgen-go` | 2 | Subset of the Go standard library |
| Python | `componentize-py` | 2 | Embeds an interpreter: a minimal plugin is 18 MB, precompiles in about 3.5 s at install, and starts in 5 ms ([experiment](../experiments/language-components/README.md)) |
| C / C++ | `wit-bindgen` C generator | community | Raw bindings only, no SDK layer |

Tier 1 languages are released with each contract version and covered by the full conformance suite. Tier 2 languages may trail by one minor contract version.

**`hullkit-test` harness.** It runs a plugin component inside a mock host. A test sets argv and flags, scripts the answers to HTTP calls, prompts, `exec` and secrets, then asserts on output, exit code and which permissions were checked or denied. It runs under each language's normal test runner through a small native runner binary.

## Versioning and compatibility

A plugin keeps working on every host whose contract version is the same major and an equal or newer minor than the one it was built for. Four version streams move independently, and only the contract version decides whether a plugin runs.

| Stream | Format | Who bumps it | Rule |
| --- | --- | --- | --- |
| Contract `hullkit:plugin` | `MAJOR.MINOR` | Framework maintainers | Minor: add interfaces or new versions of functions only. Major: anything that breaks existing plugins |
| Manifest schema | Integer | Framework maintainers | Hosts read the current and previous schema; `hullkit build` writes the oldest schema that can express the manifest |
| Framework packages | Semver per package | Framework maintainers | Breaking Rust API changes for CLI authors bump the package major, independent of the contract |
| Plugins | Semver | Plugin authors | Hosts install and update within the user's recorded range |

**Rules**

- **Install-time check.** The host type-checks the plugin's imports against what it provides, before any plugin code runs. Compatibility is per function the plugin actually imports: a plugin built against contract 1.5 that uses only 1.3 functions installs on a 1.3 host ([experiment](../experiments/version-linking/README.md), case 13). When the check fails, the error names the missing interface and function and, if the plugin's `api` range excludes the host's contract version, adds "built for hullkit:plugin 1.5; this CLI provides 1.3; update the CLI". A plugin never fails later at run time for version reasons.
- **`api` is advisory.** Registries use it to filter plugins by CLI contract version and errors cite it, but it never refuses an install on its own.
- **Two majors side by side.** After contract 2.0 ships, hosts keep linking 1.x as well for at least 12 months, so existing plugins keep running. wasmtime supports this with one linker definition per major ([experiment](../experiments/version-linking/README.md)).
- **Deprecation before removal.** A function or interface is deprecated in a minor release, `hullkit validate` warns plugins that import it, and removal waits for the next major.
- **WIT records cannot grow.** Adding a field to a record breaks existing plugins, so new data means a new function version, for example `run-v2` alongside `run`.
- **WASI.** The contract pins WASI 0.2.x. Adopting WASI 0.3 (native async) is planned as contract 2.0, once WASI 0.3 is stable in wasmtime and in the tier 1 toolchains.
- **wasmtime upgrades** are internal to the host. The engine fingerprint changes, existing caches are ignored, and each plugin recompiles once on its next run. That costs tens of milliseconds per plugin, based on the prototype.
- **Command deprecation** inside a plugin uses the manifest's `state: deprecated` with a message that help and the parser show.
- **Rust toolchain.** Minimum supported Rust is the latest stable minus two releases.
- **Cadence.** At most one contract minor per quarter, so SDKs and conformance keep up; framework packages release as needed.

## Testing and conformance

The conformance suite is the release gate: a host build, SDK or contract change ships only if 100% of conformance and security cases pass on every supported platform. The suite runs the same fixture `.wasm` files on every OS, which also proves the one-artifact claim.

| Level | Covers | How |
| --- | --- | --- |
| Unit | Each package: permission grammar and matching, manifest validation, flag parsing, help rendering | Standard test runner per package; the prototype's permission tests are the seed |
| Fuzz | Manifest parser, permission parser, flag parser, and every host function given malformed pointers, lengths and strings | `cargo-fuzz`, nightly in CI |
| Integration | `hullkit-core` plus `hullkit-runtime` with fixture plugins: install, run, hooks, precedence, cache recovery | Rust tests; the prototype's 31-check `e2e.sh` is ported here |
| Host conformance | Every contract function, called by fixture plugins with known expected output | `hullkit-conformance` against any host build |
| SDK conformance | Each SDK builds the reference fixture plugins and they pass host conformance | Per-SDK CI job |
| Security | Escape attempts that must all be blocked (list below) | `hullkit-conformance --security` |
| Compatibility | Plugins built against every released 1.x contract run on the newest host; older hosts reject newer-minor plugins at install with the right message | Archived fixture builds per contract version |
| Platform | All of the above on Linux x64 and arm64, macOS arm64 and x64, Windows x64 | CI matrix |
| Performance | Budgets in the next section; a pull request fails on a regression over 10% | Benchmark job on fixed CI hardware |

**Security fixtures** (extending the prototype's "sneaky" plugin)

- [ ] Read files outside grants: absolute paths, `../`, symlinks out of a granted directory
- [ ] Read env vars that were not granted
- [ ] Run programs that were not granted, or a granted program with a different subcommand
- [ ] HTTP to ungranted hosts, ungranted ports, private and metadata addresses, and through a redirect from a granted host
- [ ] Exceed memory and time limits; flood stdout
- [ ] Install with a malformed manifest, a duplicate manifest section, unknown imports, or colliding commands
- [ ] Run after `plugin.wasm` or the precompiled cache was tampered with
- [ ] Pass out-of-bounds pointers and invalid UTF-8 to every host interface

## Performance and size budgets

The budgets keep the main benefit of moving off Node: a plugin command should start in single-digit milliseconds, against oclif's 101 ms. Each budget has headroom over the prototype. The prototype used WASI preview 1 modules, not components, so milestone 1 re-measured the same cases with components and the Rust SDK: every budget held.

| Metric | Budget | Prototype | Milestone 1 | Notes |
| --- | --- | --- | --- | --- |
| `--help`, no plugin code loaded | ≤ 5 ms median | 1.8 ms | 2.4 ms; 3.1 ms with 50 plugins installed | |
| Run a plugin command, cache warm | ≤ 10 ms p90 | 3.3 to 5.2 ms p90 | 5.2 ms p90 (median 4.4 ms); 7.2 ms p90 with 50 plugins installed | Prototype median 3.0 ms for a command with no I/O |
| Peak memory, host running a plugin | ≤ 32 MB | 11.1 to 11.9 MB | 9.4 to 9.7 MB | Host process only; `exec` children not counted |
| Install, excluding download | ≤ 500 ms | 70 ms | 43 ms | Including precompile; prototype plugin 158 KB, milestone 1 plugin 79 KB |
| Host binary, default extensions | ≤ 25 MB | 19.0 MB | 18.4 MB | Milestone 1 with LTO and stripped; the prototype had neither |
| Rust "hello" plugin | ≤ 1 MB | 158 KB | 79 KB | Prototype: preview-1 module. Milestone 1: component built with the SDK |
| TypeScript and Python "hello" plugins | Component ≤ 25 MB; install ≤ 8 s; precompiled cache ≤ 48 MB; peak memory ≤ 48 MB; cold start ≤ 10 ms p90 | TypeScript 12.0 MB, 5.1 to 5.3 s, 34 MB, 32 MB, 4.2 ms p90; Python 18.3 MB, 3.5 s, 33 MB, 29 MB, 8.4 ms p90 | Not re-measured | Approved at gate 0, from the [language experiment](../experiments/language-components/README.md); the 500 ms install budget applies to Rust plugins. Hosts show progress while precompiling |

All numbers are medians or p90s from Linux x86\_64 on a 4-core Xeon. Milestone 1 numbers come from the [budget measurement](../experiments/m1-budgets/README.md): a plugin built with the Rust SDK, installed in a release host on `hullkit-core`, timed wall-clock including process start. CI enforces the budgets on fixed hardware so results are comparable over time.

## Delivery plan

The plan reaches 1.0 in six milestones, roughly 28 weeks in total. That is a rough estimate assuming about four engineers, to be re-planned after milestone 0's spikes. Each milestone ends at a gate that must pass before the next one starts. The exception is SDK work in milestone 3, which depends only on the contract and can start once gate 0 passes.

```mermaid
flowchart TB
  M0["M0 · Contract and spikes (about 3 weeks, estimate)<br/>hullkit-wit 1.0 draft, hullkit-manifest schema, register the Hullkit names<br/>Spikes: semver linking in wasmtime; TypeScript and Python component size and start time"]
  M1["M1 · Host core (about 6 weeks, estimate)<br/>hullkit-core, -runtime, -parser, -help and -permissions; Rust SDK alpha<br/>Re-measure the prototype budgets with components; Windows in CI from the start"]
  M2["M2 · Distribution and security (about 5 weeks, estimate)<br/>hullkit-registry-client, hullkit-plugins, Sigstore signing, policy layers, plugins.lock<br/>Security fixtures; TUF for static indexes; export and import of plugin sets"]
  M3["M3 · SDKs and developer CLI (about 6 weeks, estimate)<br/>TypeScript, Go and Python SDKs; hullkit developer CLI; hullkit-test harness<br/>Measure TypeScript and Python plugin size and start time; set their budgets"]
  M4["M4 · Hardening and packaging (about 4 weeks, estimate)<br/>hullkit pack and upload, hullkit-update, -autocomplete and -not-found<br/>Fuzzing in CI, documentation, CLI and plugin templates"]
  M5["M5 · Beta to 1.0 (about 4 weeks, estimate)<br/>Beta with pilot CLIs and their plugins; feedback on the contract and SDKs<br/>Freeze hullkit:plugin 1.0 and manifest schema 1"]
  GA{{"Release 1.0: no open P0 or P1 issues; pilot CLIs running in production"}}
  M0 -->|"Gate: contract and manifest approved by host and SDK owners; spike results recorded"| M1
  M1 -->|"Gate: host conformance passes with Rust fixtures on all five platforms"| M2
  M2 -->|"Gate: every security fixture blocked; install within 500 ms excluding download"| M3
  M3 -->|"Gate: SDK conformance passes for tier 1 languages"| M4
  M4 -->|"Gate: all budgets met in CI; docs and templates complete"| M5
  M5 --> GA
```

*Delivery roadmap: 6 milestones, 6 gates.*

The contract is built and approved before the code that depends on it, and the security and conformance suites gate the middle milestones, so the 1.0 freeze in milestone 5 commits to a contract that has already been tested by every SDK.

**Gate 0 passed on 2026-11-28.** Approved: the `hullkit:plugin` contract stays at 0.x until the milestone 5 freeze; the manifest's `api` range is advisory and the import check is the only install gate; the reserved flags (`help`, `json`, `version` and `-h`); and the TypeScript and Python budgets proposed from the milestone 0 experiment (component at most 25 MB, install at most 8 s, precompiled cache at most 48 MB, peak memory at most 48 MB, cold start at most 10 ms at p90). Milestone 1 has started.

**Gate 1 passed on 2026-11-29.** Host conformance (22 cases from an SDK-built fixture, covering every `hullkit:plugin` function) passes on Linux x64 and arm64, macOS arm64 and x64, and Windows x64, with one fixture `.wasm` built once and run on all five. Every milestone 1 budget holds with components (see the budget table). Carried into milestone 2: the security fixtures as a suite (stdout flooding and invalid pointers are not yet covered), password prompts and keychain access in the terminal host, and `#[command]` attribute macros for the Rust SDK. Milestone 2 has started.

## Risks and decisions

The biggest technical unknowns are how big and how slow TypeScript and Python plugins are as components, and whether wasmtime can match minor contract versions at link time. Both are scheduled as spikes in milestone 0 so they can change the design before code depends on it.

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Someone registers the name first. "Hullkit" was free on crates.io, npm, PyPI and as a GitHub login on 2026-11-28 | A rename after release breaks every install and import | GitHub org registered. The `@hullkit` npm scope is taken, so npm uses unscoped `hullkit`, `hullkit-sdk` and `create-hullkit`. Still to register: crates, PyPI names, a domain and Docker Hub |
| TypeScript and Python components embed a runtime: measured at 12 to 18 MB, 3.5 to 5.3 s to install, 3 to 5 ms to start | Larger downloads, slower installs, more disk and memory; command latency is fine | Per-language budgets; progress during install; open question whether plugins can share one runtime |
| ~~wasmtime may not link a 1.2 import against a 1.4 export without help~~ Resolved: the [version-linking experiment](../experiments/version-linking/README.md) showed wasmtime 51 links semver-compatible versions in both directions and refuses incompatible ones at install | None | None needed: one linker definition per compatible line |
| wasmtime releases a new major version monthly | Upgrade churn for host packages | Pin per release and upgrade on a schedule; caches invalidate on their own |
| `exec:` grants are broad: `git` or `sh` can do almost anything | Sandbox bypass with user consent | High-risk label, subcommand scoping, organization policy can forbid it |
| Few plugins exist at launch | Slow adoption | Strong templates in four languages; ship common needs as core extensions |
| Windows differences: keychain, paths, directory preopens | Platform-specific bugs | Windows in CI from milestone 1 |
| Host binary grows with TLS and HTTP | Larger downloads | Size budget, LTO, optional features |

**Decisions, formerly open questions (all made 2026-11-28)**

- [x] Final framework name: Hullkit, chosen 2026-11-28.
- [x] Registry: no central Hullkit registry at 1.0; each CLI uses OCI registries or a static HTTPS index.
- [x] Index security: static indexes use TUF from 1.0.
- [x] Consent: install time only; CI approves with `--approve` naming the exact permissions.
- [x] WASI 0.3: contract 2.0 once it is stable in wasmtime and the tier 1 toolchains; 1.x plugins keep running for 12 months after.
- [x] Plugin-to-plugin dependencies and events: not in 1.x.
- [x] Help renderer: replaceable by CLI authors only.
- [x] License: MIT, matching oclif.
