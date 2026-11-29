#!/usr/bin/env bash
# Measures the milestone 1 budgets with real components: builds the example plugin with
# `hullkit build`, a release host on hullkit-core, then times install, help and runs.
# Linux only (peak memory comes from /proc). Prints Markdown tables.
set -euo pipefail
cd "$(dirname "$0")"
ROOT=../..
cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p hullkit
"$ROOT/target/release/hullkit" build --path "$ROOT/examples/hello" >/dev/null
PLUGIN="$ROOT/examples/hello/target/hullkit/examples-hello-0.1.0.wasm"
cargo build -q --release
HOST=target/release/bench-host

python3 -I - "$HOST" "$PLUGIN" <<'PY'
import os, re, statistics, subprocess, sys, tempfile
host, plugin = sys.argv[1], sys.argv[2]

def env_for(root):
    env = dict(os.environ)
    for kind in ("DATA", "CONFIG", "CACHE"):
        env[f"ACME_{kind}_DIR"] = os.path.join(root, kind.lower())
    return env

def wall(args, env, runs):
    import time
    times, rss = [], []
    for _ in range(runs):
        start = time.perf_counter()
        out = subprocess.run([host, *args], env={**env, "BENCH_RSS": "1"}, capture_output=True, text=True)
        times.append((time.perf_counter() - start) * 1000)
        m = re.search(r"peak_rss_kb=(\d+)", out.stderr)
        rss.append(int(m.group(1)) if m else 0)
        if out.returncode != 0:
            sys.exit(f"{args} failed: {out.stderr}")
    times.sort()
    return statistics.median(times), times[int(len(times) * 0.9) - 1], statistics.median(rss) / 1024

installs = []
for _ in range(10):
    with tempfile.TemporaryDirectory() as root:
        out = subprocess.run([host, "install", plugin], env=env_for(root), capture_output=True, text=True, check=True).stdout
        installs.append(float(re.search(r"install_ms=([\d.]+)", out).group(1)))

with tempfile.TemporaryDirectory() as root:
    env = env_for(root)
    subprocess.run([host, "install", plugin], env=env, check=True, capture_output=True)
    wall(["hello", "Ada"], env, 3)  # warm the precompiled cache and the page cache
    help1 = wall(["--help"], env, 50)
    run = wall(["hello", "Ada"], env, 50)

with tempfile.TemporaryDirectory() as root:
    env = env_for(root)
    subprocess.run([host, "install", plugin, "50"], env=env, check=True, capture_output=True)
    wall(["--help"], env, 3)
    help50 = wall(["--help"], env, 50)
    run50 = wall(["hello", "Ada"], env, 50)

print("| Metric | Median | p90 | Peak RSS |")
print("| --- | --- | --- | --- |")
print(f"| Install, including precompile (10 runs) | {statistics.median(installs):.1f} ms | {sorted(installs)[8]:.1f} ms | |")
for label, (med, p90, rss) in [
    ("`--help`, 1 plugin installed", help1),
    ("`--help`, 50 plugins installed", help50),
    ("Run `hello Ada`, cache warm", run),
    ("Run `hello Ada`, cache warm, 50 plugins installed", run50),
]:
    print(f"| {label} | {med:.2f} ms | {p90:.2f} ms | {rss:.1f} MB |")
print()
print(f"Host binary (release, LTO, stripped): {os.path.getsize(host) / 1e6:.1f} MB")
print(f"Rust hello plugin component: {os.path.getsize(plugin) / 1e3:.0f} KB")
PY
