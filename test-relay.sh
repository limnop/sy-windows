#!/bin/sh
set -eu
cd "$(dirname "$0")"
server=../sy-server/target/release/sy-server
export TEST_PORT=${TEST_PORT:-38912}
dir=$(mktemp -d)
trap 'if [ -n "${pid:-}" ]; then kill "$pid" || true; wait "$pid" || true; fi; rm -rf "$dir"' EXIT
"$server" init --dir "$dir" --listen "127.0.0.1:$TEST_PORT" >/dev/null
export TEST_FP=$("$server" fingerprint --dir "$dir")
"$server" run --dir "$dir" >"$dir/test.log" 2>&1 &
pid=$!
sleep 0.4
kill -0 "$pid"
cargo test --no-run
timeout 20 cargo test net::relay -- --ignored
