#!/usr/bin/env bash
set -euo pipefail
project_dir="$(cd "$(dirname "$0")/.." && pwd)"
cd "$project_dir"
if [[ -z "${REPO_CITY_BUILD_REVISION:-}" ]] && [[ "$(git rev-parse --show-toplevel 2>/dev/null)" == "$project_dir" ]]; then
    revision=$(git rev-parse HEAD)
    if ! git diff --quiet HEAD --; then revision+="+dirty"; fi
    export REPO_CITY_BUILD_REVISION="$revision"
fi
profile="${VIBE_CITY_BUILD_PROFILE:-release}"
cargo build -p repo-city --bin vibe-city --profile "$profile" "$@"
profile_dir="$profile"
[[ "$profile" != dev ]] || profile_dir=debug
target_dir="${CARGO_TARGET_DIR:-$project_dir/target}"
bundle="$project_dir/dist/Repo City.app"
mkdir -p "$project_dir/dist"
staging=$(mktemp -d "$project_dir/dist/.repo-city-build.XXXXXX")
trap 'rm -rf "$staging"' EXIT
candidate="$staging/Repo City.app"
mkdir -p "$candidate/Contents/MacOS" "$candidate/Contents/Resources"
cp "$target_dir/$profile_dir/vibe-city" "$candidate/Contents/MacOS/repo-city"
cp "$project_dir/assets/RepoCity.icns" "$candidate/Contents/Resources/RepoCity.icns"
licenses="$candidate/Contents/Resources/licenses"
mkdir -p "$licenses"
cp "$project_dir/LICENSE-MIT" "$project_dir/LICENSE-APACHE" "$project_dir/THIRD_PARTY.md" "$licenses/"
cp "$project_dir/licenses/"*.txt "$licenses/"
cp "$project_dir/assets/fonts/"*-LICENSE "$licenses/"
cat > "$candidate/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Repo City</string>
  <key>CFBundleDisplayName</key><string>Repo City</string>
  <key>CFBundleIdentifier</key><string>dev.meta-uber-engineer.repo-city</string>
  <key>CFBundleExecutable</key><string>repo-city</string>
  <key>CFBundleIconFile</key><string>RepoCity.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Use the microphone for a review room or coding agent after you enable voice.</string>
</dict></plist>
PLIST
if [[ -n "${REPO_CITY_SMOKE_OUTPUT:-}" ]]; then
    bundle="$project_dir/dist/RepoCitySmoke.app"
    info="$candidate/Contents/Info.plist"
    plutil -replace CFBundleName -string RepoCitySmoke "$info"
    plutil -replace CFBundleDisplayName -string RepoCitySmoke "$info"
    plutil -replace CFBundleIdentifier -string dev.meta-uber-engineer.repo-city-smoke "$info"
    printf '%s' "$REPO_CITY_SMOKE_OUTPUT" > "$candidate/Contents/Resources/smoke-output.txt"
fi
codesign --force --sign - "$candidate"
rustc --edition 2024 scripts/install-macos.rs -o "$target_dir/install-macos"
"$target_dir/install-macos" "$candidate" "$bundle"
printf '%s\n' "$bundle"
