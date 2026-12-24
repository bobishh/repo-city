#!/usr/bin/env bash
set -euo pipefail
project_dir="$(cd "$(dirname "$0")/.." && pwd)"
output="${1:-/tmp/repo-city-review-smoke}"
[[ "$output" == /* ]] || output="$PWD/$output"
REPO_CITY_SMOKE_OUTPUT="$output" VIBE_CITY_BUILD_PROFILE=dev "$project_dir/scripts/build-macos.sh" --offline
