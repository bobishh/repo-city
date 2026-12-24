#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ $# -gt 1 || (${1:-} != "" && $1 != --prune) ]]; then
  echo "Usage: $0 [--prune]" >&2
  exit 2
fi
output="${REPO_CITY_WEB_ROOT:-web/dist}"
mkdir -p "$output/assets"
mkdir -p "$output/licenses"
cp LICENSE-MIT LICENSE-APACHE THIRD_PARTY.md licenses/stb-textedit-MIT.txt licenses/resvg-MIT.txt licenses/pulldown-cmark-MIT.txt licenses/merman-MIT.txt licenses/bevy-markup-MIT.txt licenses/bevy-markup-APACHE.txt licenses/MPL-2.0.txt licenses/qrcodegen-MIT.txt "$output/licenses/"
cp assets/fonts/*-LICENSE web/assets/OFL-Caveat.txt "$output/licenses/"
cp web/style.css web/app.mjs web/github.mjs web/syntax.mjs web/github-picker.mjs web/pointer.mjs web/touch.mjs web/progress.mjs web/review.mjs web/pr-review.mjs web/tablet.mjs web/tablet-view.mjs web/audio.mjs web/audio-worklet.mjs "$output/"
cp web/review-party-client.mjs web/review-party-mesh.mjs web/review-party-ui.mjs "$output/"
sh ./scripts/stage-room-mesh.sh "${REPO_CITY_MESH_SDK:-../mesh}" "$output/mesh"
cargo build --locked -p repo-city-room-web --profile web-release --target wasm32-unknown-unknown
wasm-bindgen --target web --remove-name-section --remove-producers-section \
  --out-dir "$output/mesh" --out-name room_host \
  "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/web-release/room-host.wasm"
cp web/browser-graphics.mjs "$output/"
cp web/connection-syntax.mjs web/connection-worker.js "$output/"
cp config/connection-grammars.json "$output/"
mkdir -p "$output/connections"
connection_grammars=web/node_modules/@vscode/tree-sitter-wasm
connection_parser=web/node_modules/web-tree-sitter
cp "$connection_parser"/tree-sitter{.js,.wasm} "$output/connections/"
cp "$connection_grammars"/wasm/tree-sitter-{javascript,typescript,tsx,rust}.wasm "$output/connections/"
cp "$connection_parser"/LICENSE "$output/licenses/web-tree-sitter-MIT.txt"
cp "$connection_grammars"/LICENSE "$output/licenses/tree-sitter-wasm-MIT.txt"
rm -f "$output/analytics.mjs" "$output/analytics-config.mjs"
rm -f "$output/github-markdown.css" "$output/github-markdown-LICENSE.txt"
# Keep the worker and each language out of the initial game download.
node web/build-syntax.mjs
rm -rf "$output/syntax-chunks"
rm -rf "$output/syntax-licenses" "$output/syntax-source"
web/node_modules/.bin/esbuild web/syntax-worker.mjs web/syntax.mjs web/audio-worklet.mjs --bundle --format=esm --splitting \
  --minify --legal-comments=linked --target=chrome122 --out-extension:.js=.mjs \
  --chunk-names='syntax-chunks/[name]-[hash]' --outdir="$output"
mkdir -p "$output/syntax-licenses"
mkdir -p "$output/syntax" "$output/syntax-source"
cp web/node_modules/vscode-oniguruma/release/onig.wasm "$output/syntax/"
cp web/node_modules/@wooorm/starry-night/license "$output/syntax-licenses/starry-night-MIT.txt"
cp web/node_modules/@wooorm/starry-night/notice "$output/syntax-licenses/GRAMMAR-NOTICES.txt"
cp licenses/linguist-MIT.txt "$output/syntax-licenses/"
cp web/node_modules/vscode-oniguruma/LICENSE.txt "$output/syntax-licenses/vscode-oniguruma.txt"
cp web/node_modules/vscode-textmate/LICENSE.md "$output/syntax-licenses/vscode-textmate.txt"
cp web/node_modules/@wooorm/starry-night/lang/*.js "$output/syntax-source/"
cp web/assets/repo-city-start.webp web/assets/caveat-latin-wght.woff2 web/assets/OFL-Caveat.txt "$output/assets/"
cp assets/repo-polis-cover.webp "$output/assets/repo-polis-start.webp"
cp assets/abyss-cover.webp "$output/assets/"
cp web/assets/robot-head.svg web/assets/apple-touch-icon.png "$output/assets/"
cp assets/fonts/GFSDidot-Regular.ttf "$output/assets/"
# WebGL shader bindings require a separate build without the WebGPU feature.
for renderer in webgpu webgl2; do
  directory=game
  if [[ "$renderer" == webgl2 ]]; then directory=game-gl; fi
  cargo build --locked -p repo-city --bin repo-city --profile web-release --target wasm32-unknown-unknown --features "$renderer"
  wasm-bindgen --target web --remove-name-section --remove-producers-section \
    --out-dir "$output/$directory" --out-name repo_city \
    "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/web-release/repo-city.wasm"
  if [[ "$renderer" == webgpu ]]; then node web/build-webgpu.mjs "$output/$directory/repo_city.js"; fi
done

node scripts/package-web.mjs "$output" "${1:-}"
