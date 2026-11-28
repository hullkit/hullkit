#!/usr/bin/env bash
# Builds the toy plugin in Rust, TypeScript and Python, then measures size, precompile time,
# cold start and peak memory in a wasmtime 51 host, and checks per-function imports.
# Needs: the wasm32-wasip2 target, Node.js 18+, Python 3.10+. Prints Markdown tables.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p out

timed() { # label command... ; appends "label seconds" to out/build-times
  local start end
  start=$(date +%s.%N)
  "${@:2}" >/dev/null
  end=$(date +%s.%N)
  echo "$1 $(echo "$end - $start" | bc)" >> out/build-times
}
: > out/build-times

# Rust (baseline), built against 1.0.0 and against 1.1.0 without calling shout.
for v in 1.0.0 1.1.0; do
  rm -rf rust/wit && cp -r "wit/$v" rust/wit
  timed "rust-$v" cargo build -q --release -p rust-plugin --target wasm32-wasip2
  cp target/wasm32-wasip2/release/rust_plugin.wasm "out/rust-$v.wasm"
done
rm -rf rust/wit

# TypeScript: jco 1.42.0 with componentize-js 0.23.0, compiled from TypeScript with tsc.
(
  cd ts
  npm ci --no-audit --no-fund --silent
  npx --no-install jco types ../wit/1.0.0 --world-name plugin -o types >/dev/null
  npx --no-install tsc -p .
  sed 's|exp:plugin/host@1.0.0|exp:plugin/host@1.1.0|' dist/plugin.js > dist/plugin-110.js
)
jco() { (cd ts && npx --no-install jco componentize "$@"); }
timed ts-1.0.0 jco dist/plugin.js --wit ../wit/1.0.0 --world-name plugin -o ../out/ts-1.0.0.wasm
timed ts-min-1.0.0 jco dist/plugin.js --wit ../wit/1.0.0 --world-name plugin --disable all -o ../out/ts-min-1.0.0.wasm
timed ts-1.1.0 jco dist/plugin-110.js --wit ../wit/1.1.0 --world-name plugin -o ../out/ts-1.1.0.wasm

# Python: componentize-py 0.25.1.
[ -x python/.venv/bin/componentize-py ] || { python3 -m venv python/.venv && python/.venv/bin/pip install -q componentize-py==0.25.1; }
for v in 1.0.0 1.1.0; do
  timed "python-$v" bash -c "cd python && .venv/bin/componentize-py -d ../wit/$v -w plugin componentize app -o ../out/python-$v.wasm"
done

cargo build -q --release -p host
HOST=target/release/host

python3 -I - "$HOST" <<'PY'
import os, re, statistics, subprocess, sys, random
host = sys.argv[1]
variants = ["rust-1.0.0", "ts-1.0.0", "ts-min-1.0.0", "python-1.0.0"]
builds = dict(line.split() for line in open("out/build-times"))

print("## Size and build\n")
print("| Plugin | Build time (s) | Component (MB) | Precompile at install, median of 3 (ms) | Precompiled cache (MB) |")
print("| --- | --- | --- | --- | --- |")
for v in variants:
    times = []
    for _ in range(3):
        out = subprocess.run([host, "precompile", f"out/{v}.wasm", f"out/{v}.cwasm"], capture_output=True, text=True, check=True).stdout
        fields = dict(kv.split("=") for kv in out.split())
        times.append(float(fields["compile_ms"]))
    print(f"| {v} | {float(builds[v]):.1f} | {os.path.getsize(f'out/{v}.wasm')/1e6:.2f} | {statistics.median(times):.0f} | {int(fields['cwasm_bytes'])/1e6:.2f} |")

runs = {v: [] for v in variants}
for _ in range(20):
    order = variants[:]
    random.shuffle(order)
    for v in order:
        out = subprocess.run([host, "run", f"out/{v}.cwasm", "1.0.0"], capture_output=True, text=True, check=True).stdout
        fields = dict(re.findall(r"(\w+)=([^ ]+)", out))
        runs[v].append({k: float(fields[k]) for k in ("load_ms", "instantiate_ms", "call_ms", "peak_rss_kb")})

def med(v, k):
    return statistics.median(r[k] for r in runs[v])

print("\n## Cold start from the precompiled cache (median of 20 runs, one process each)\n")
print("| Plugin | Load cache (ms) | Instantiate (ms) | First call (ms) | Total, median (ms) | Total, p90 (ms) | Peak RSS (MB) |")
print("| --- | --- | --- | --- | --- | --- | --- |")
for v in variants:
    totals = sorted(r["load_ms"] + r["instantiate_ms"] + r["call_ms"] for r in runs[v])
    p90 = totals[int(len(totals) * 0.9) - 1]
    print(f"| {v} | {med(v,'load_ms'):.2f} | {med(v,'instantiate_ms'):.2f} | {med(v,'call_ms'):.2f} | {statistics.median(totals):.2f} | {p90:.2f} | {med(v,'peak_rss_kb')/1024:.1f} |")

print("\n## Per-function imports: built against 1.1.0 without calling `shout`, installed on a 1.0.0 host\n")
print("| Plugin | Result |")
print("| --- | --- |")
for v in ["rust-1.1.0", "ts-1.1.0", "python-1.1.0"]:
    out = subprocess.run([host, "check", f"out/{v}.wasm", "1.0.0"], capture_output=True, text=True, check=True).stdout.strip()
    print(f"| {v} | {out} |")
PY
