#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

cargo --config 'profile.dev.package."*".opt-level=0' build --locked -p repo-city-web-server -p repo-city-browser-tests
bin="${CARGO_TARGET_DIR:-target}/debug"
tmp=$(mktemp -d)
cleanup() {
  if [[ -n "${server:-}" ]]; then
    kill "$server" 2>/dev/null || true
    wait "$server" 2>/dev/null || true
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT
mkfifo "$tmp/origin"
PORT=0 BIND_ADDRESS=127.0.0.1 "$bin/repo-city-web-server" >"$tmp/origin" &
server=$!
read -r -t 20 origin <"$tmp/origin"
"$bin/repo-city-browser-tests" --base-url "$origin" "$@"
