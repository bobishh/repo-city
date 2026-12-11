#!/bin/sh
set -eu

project=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
checkout=$1
dest=$2
pin=$(cat "$project/fixtures/metamesh-interop/mesh.rev")
path=packages/mesh-transport/transport-wasm

git -C "$checkout" cat-file -e "$pin^{commit}"
mkdir -p "$dest"
for file in meta_mesh.js meta_mesh_bg.wasm; do
  git -C "$checkout" show "$pin:$path/$file" > "$dest/$file"
done
