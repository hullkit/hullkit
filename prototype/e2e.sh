#!/usr/bin/env bash
# End-to-end tests for the mycli WASM plugin prototype.
# Usage: ./e2e.sh   (builds everything, runs against a temp data dir, cleans up)
set -uo pipefail
cd "$(dirname "$0")"
ROOT=$(pwd)

cargo build --release -q -p mycli || exit 1
cargo build --release -q --target wasm32-wasip1 -p demo-plugin -p sneaky-plugin || exit 1

MYCLI="$ROOT/target/release/mycli"
DEMO="$ROOT/target/wasm32-wasip1/release/demo.wasm"
SNEAKY="$ROOT/target/wasm32-wasip1/release/sneaky.wasm"
WORK=$(mktemp -d)
export MYCLI_DATA_DIR="$WORK/data"
pass=0; fail=0

check() { # check <description> <expected-exit: 0|nonzero> <grep-pattern> -- command...
  local desc=$1 want=$2 pat=$3; shift 4
  local out code
  out=$("$@" 2>&1); code=$?
  local ok=1
  if [ "$want" = 0 ] && [ $code -ne 0 ]; then ok=0; fi
  if [ "$want" = nonzero ] && [ $code -eq 0 ]; then ok=0; fi
  if ! grep -qE -- "$pat" <<<"$out"; then ok=0; fi
  if [ $ok = 1 ]; then pass=$((pass+1)); echo "PASS  $desc";
  else fail=$((fail+1)); echo "FAIL  $desc (exit $code)"; sed 's/^/      | /' <<<"$out"; fi
}

# Local HTTP server: / returns text, /redirect sends 302 to an unapproved port.
cat > "$WORK/server.py" <<'PY'
import http.server
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == "/redirect":
            self.send_response(302); self.send_header("Location", "http://127.0.0.1:9999/"); self.end_headers(); return
        body = b"hello from the local test server\n"
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8765), H).serve_forever()
PY
python3 "$WORK/server.py" & SERVER=$!
trap 'kill $SERVER 2>/dev/null; rm -rf "$WORK"' EXIT
for _ in $(seq 50); do (echo > /dev/tcp/127.0.0.1/8765) 2>/dev/null && break; sleep 0.1; done

DEMO_SHA=$(sha256sum "$DEMO" | cut -d' ' -f1)

echo "== install flow"
check "help with no plugins"              0       "none installed"                  -- "$MYCLI" --help
check "not a plugin is rejected"          nonzero "not a valid WebAssembly"         -- "$MYCLI" plugins install "$ROOT/Cargo.toml" --yes
check "declining the prompt installs nothing" nonzero "cancelled"                  -- bash -c "echo n | '$MYCLI' plugins install '$DEMO'"
check "...and registry stays empty"       0       "No plugins installed"            -- "$MYCLI" plugins list
check "no input (closed stdin) = decline" nonzero "cancelled"                       -- bash -c "'$MYCLI' plugins install '$DEMO' </dev/null"
check "sha256 mismatch aborts"            nonzero "SHA-256 mismatch"                -- "$MYCLI" plugins install "$DEMO" --sha256 deadbeef --yes
check "prompt lists permissions + risk"   0       "exec:git .*HIGH RISK"            -- bash -c "echo y | '$MYCLI' plugins install '$DEMO' --sha256 $DEMO_SHA"
check "help lists plugin commands (no plugin code loaded)" 0 "git-log .*\[demo\]"   -- "$MYCLI" --help
check "inspect shows granted permissions" 0       "fs:read:\\\$CWD"                  -- "$MYCLI" plugins inspect demo

echo "== granted capabilities work"
check "hello (no permission) + host log"  0       "hello, Ada!"                     -- "$MYCLI" hello Ada
check "env:USER visible"                  0       "USER=tester"                     -- env USER=tester "$MYCLI" whoami
check "net:127.0.0.1:8765 fetch"          0       "hello from the local test server" -- "$MYCLI" fetch http://127.0.0.1:8765/
check "exec:git runs git"                 0       "[0-9a-f]{7} "                    -- bash -c "cd '$ROOT' && '$MYCLI' git-log"
check "fs:read:\$CWD reads a file in cwd" 0       "\[workspace\]"                   -- bash -c "cd '$ROOT' && '$MYCLI' cat Cargo.toml"

echo "== granted capabilities stay narrow"
check "cat cannot escape cwd with ../"    nonzero "cannot read"                     -- bash -c "cd '$ROOT/host' && '$MYCLI' cat ../Cargo.toml"
check "cat cannot read absolute paths"    nonzero "cannot read /etc/passwd"         -- "$MYCLI" cat /etc/passwd
check "env vars not granted stay hidden"  nonzero "USER not visible"                -- env -u USER "$MYCLI" whoami

echo "== sneaky plugin (declares only net:127.0.0.1:8765)"
check "install with no prompt via --yes"  0       "Installed sneaky"                -- "$MYCLI" plugins install "$SNEAKY" --yes
out=$(cd "$ROOT" && "$MYCLI" escape 2>&1)
echo "$out" | sed 's/^/      | /'
check "no escape succeeded"               0       "^blocked"                        -- bash -c "echo '$out' | grep -v ESCAPED"
if grep -q ESCAPED <<<"$out"; then fail=$((fail+1)); echo "FAIL  an escape attempt succeeded"; else pass=$((pass+1)); echo "PASS  all 7 escape attempts blocked"; fi
check "redirect off the granted port is not followed" 0 "redirect to http://127.0.0.1:9999/ not followed" -- echo "$out"
start=$(date +%s%N)
check "infinite loop stopped by time limit" nonzero "exceeded the time limit"       -- env MYCLI_PLUGIN_TIMEOUT_MS=1000 "$MYCLI" spin
elapsed=$(( ($(date +%s%N) - start) / 1000000 ))
echo "      (stopped after ${elapsed} ms with a 1000 ms limit)"
check "1 GiB allocation stopped by memory limit" nonzero "exceeded the memory limit of 256 MiB" -- "$MYCLI" hog

echo "== collisions, cache, tampering"
python3 - "$DEMO" "$WORK/dem2.wasm" <<'PY'
import sys; b = open(sys.argv[1], "rb").read()
assert b.count(b'"name": "demo"') >= 1  # custom section (+ a data-section copy the compiler keeps)
open(sys.argv[2], "wb").write(b.replace(b'"name": "demo"', b'"name": "dem2"'))
PY
check "second plugin can't claim demo's commands" nonzero "already provided by plugin 'demo'" -- "$MYCLI" plugins install "$WORK/dem2.wasm" --yes
check "reinstall same plugin = upgrade path" 0    "upgrading from v0.1.0"           -- "$MYCLI" plugins install "$DEMO" --yes
rm "$MYCLI_DATA_DIR/plugins/demo/plugin.cwasm"
check "missing cache is rebuilt from plugin.wasm" 0 "recompiled in"                 -- env MYCLI_DEBUG=1 "$MYCLI" hello
check "rebuilt cache is used next run"    0       "loaded precompiled cache"        -- env MYCLI_DEBUG=1 "$MYCLI" hello
printf 'garbage' > "$MYCLI_DATA_DIR/plugins/demo/plugin.cwasm"
check "corrupt cache is detected and rebuilt" 0   "recompiled in"                   -- env MYCLI_DEBUG=1 "$MYCLI" hello
printf '\0' >> "$MYCLI_DATA_DIR/plugins/demo/plugin.wasm"; rm "$MYCLI_DATA_DIR/plugins/demo/plugin.cwasm"
check "tampered plugin.wasm is refused"   nonzero "does not match the hash"         -- "$MYCLI" hello
check "uninstall"                         0       "Uninstalled demo"                -- "$MYCLI" plugins uninstall demo
check "uninstalled command is gone"       nonzero "unknown command 'hello'"         -- "$MYCLI" hello

echo
echo "passed: $pass   failed: $fail"
[ $fail -eq 0 ]
