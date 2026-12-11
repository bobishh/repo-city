#!/bin/sh
set -eu

fixture=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
stage=$1
checkout=$2
revision=$(cat "$fixture/mesh.rev")
git -C "$checkout" cat-file -e "$revision^{commit}"
mkdir "$stage/sdk" "$stage/fixture"
git -C "$checkout" archive -o "$stage/sdk.tar" "$revision" \
  crates/meta-mesh-core crates/meta-mesh-native \
  packages/mesh-transport/package.json packages/mesh-transport/transport-wasm
tar -xf "$stage/sdk.tar" -C "$stage/sdk"
rm "$stage/sdk.tar"
cp "$fixture/Cargo.toml" "$fixture/Cargo.lock" "$fixture/native.rs" "$fixture/relay.rs" "$stage/fixture/"
room="$fixture/../../crates/game/src/repo_city/review_party"
cp "$room/room_authority.rs" "$room/room_protocol.rs" "$room/room_rpc.rs" "$room/room_state.rs" "$stage/fixture/"
cp -R "$room/room_state" "$stage/fixture/"

# Keep the room fixture's replication frame cap at the application limit.
patch -s -d "$stage/sdk" -p1 < "$fixture/native-room-limit.patch"
if [ "${3:-lab}" = lab ]; then
  patch -s -d "$stage/sdk" -p1 < "$fixture/native-lab.patch"
fi
