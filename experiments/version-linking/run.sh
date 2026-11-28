#!/usr/bin/env bash
# Builds one guest component per exp:plugin version, then links each against hosts that provide
# other versions. Prints a results table. Requires the wasm32-wasip2 target.
set -euo pipefail
cd "$(dirname "$0")"

build_guest() { # version [shout]
  local version=$1 features=()
  [ "${2:-}" = shout ] && features=(--features shout)
  rm -rf guest/wit && cp -r "wit/$version" guest/wit
  GUEST_WIT_VERSION=$version cargo build -q --release -p guest --target wasm32-wasip2 "${features[@]}"
  mkdir -p out && cp target/wasm32-wasip2/release/guest.wasm "out/guest-$version.wasm"
}

build_guest 0.1.0
build_guest 0.1.3
build_guest 1.0.0
build_guest 1.1.0 shout
cp out/guest-1.1.0.wasm out/guest-1.1.0-shout.wasm
build_guest 1.1.0
cp out/guest-1.1.0.wasm out/guest-1.1.0-plain.wasm
build_guest 2.0.0
rm -rf guest/wit
cargo build -q --release -p host
HOST=target/release/host

row() { # case guest provided export expectation
  local result
  result=$("$HOST" "out/guest-$2.wasm" "$3" "$4" 2>&1 | tail -1)
  printf '| %s | %s | %s | %s | %s | %s |\n' "$1" "$2" "$3" "$4" "$5" "$result"
}

echo "| # | Guest built against | Host provides | Host looks up export | Expected (semver) | Result |"
echo "| --- | --- | --- | --- | --- | --- |"
row 1  0.1.0 0.1.0             0.1.0 "link"
row 2  0.1.0 0.1.3             0.1.0 "link (newer patch)"
row 3  0.1.3 0.1.0             0.1.3 "link (older patch)"
row 4  0.1.0 0.2.0             0.1.0 "refuse (0.x minor is breaking)"
row 5  1.0.0 1.4.0+shout       1.0.0 "link (newer minor)"
row 6  1.1.0-shout 1.4.0+shout 1.1.0 "link"
row 7  1.1.0-shout 1.0.0       1.1.0 "refuse (host lacks shout)"
row 8  1.0.0 2.0.0             1.0.0 "refuse (new major)"
row 9  1.0.0 1.4.0+shout,2.0.0 1.0.0 "link (two majors side by side)"
row 10 2.0.0 1.4.0+shout,2.0.0 2.0.0 "link (two majors side by side)"
row 11 1.0.0 1.4.0+shout       1.4.0 "export found by semver?"
row 12 1.0.0 1.4.0+shout       2.0.0 "export not found"
row 13 1.1.0-plain 1.0.0       1.1.0 "? (built against 1.1.0, never calls shout)"
