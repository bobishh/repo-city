#!/bin/sh
set -eu

fixture=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
project=$fixture/../..
mode=matrix
if [ "${1:-}" = --check ]; then
  mode=check
  shift
fi
if [ "$#" -gt 1 ]; then
  echo 'Usage: sh fixtures/metamesh-interop/run.sh [--check] [MetaMesh checkout]' >&2
  exit 2
fi

stage=$(mktemp -d "${TMPDIR:-/tmp}/repo-city-mesh.XXXXXX")
trap 'rm -rf "$stage"' EXIT
sh "$fixture/prepare.sh" "$stage" "${1:-$project/../mesh}"
target=${CARGO_TARGET_DIR:-$project/target/metamesh-interop}
mkdir -p "$target"
export CARGO_TARGET_DIR=$(CDPATH= cd -- "$target" && pwd)

if [ "$mode" = check ]; then
  cargo test --locked --manifest-path "$stage/fixture/Cargo.toml" --bin repo-city-mesh-interop
  cargo build --locked --manifest-path "$stage/fixture/Cargo.toml" --bin repo-city-mesh-harness
else
  cargo build --locked --manifest-path "$stage/fixture/Cargo.toml" --bin repo-city-mesh-harness --bin repo-city-mesh-interop
fi

printf 'MetaMesh %s\n' "$(cat "$fixture/mesh.rev")"
"$CARGO_TARGET_DIR/debug/repo-city-mesh-harness" "$mode" "$stage" "$fixture" "$CARGO_TARGET_DIR/debug/repo-city-mesh-interop"
