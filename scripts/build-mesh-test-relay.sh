#!/bin/sh
set -eu

project=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
fixture=$project/fixtures/metamesh-interop
checkout=$1
dest=$2
scratch=$(mktemp -d "${TMPDIR:-/tmp}/repo-city-mesh-test-relay.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
sh "$fixture/prepare.sh" "$scratch" "$checkout" relay
target=${CARGO_TARGET_DIR:-$project/target/metamesh-interop}
profile=${REPO_CITY_MESH_PROFILE:-dev}
CARGO_TARGET_DIR="$target" cargo build --locked --profile "$profile" --manifest-path "$scratch/fixture/Cargo.toml" --bin repo-city-mesh-test-relay
if [ "$profile" = dev ]; then profile=debug; fi
mkdir -p "$dest"
cp "$target/$profile/repo-city-mesh-test-relay" "$dest/"
sh "$project/scripts/stage-room-mesh.sh" "$checkout" "$dest/mesh"
