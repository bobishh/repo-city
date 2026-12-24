#!/usr/bin/env bash
set -euo pipefail

project=$(cd "$(dirname "$0")/.." && pwd)
cd "$project"
if [[ -z "${RUST_RELEASE_DIR:-}" ]]; then
    exec rust-release -- ./scripts/release.sh "$@"
fi

fail() { printf '%s\n' "$*" >&2; exit 1; }
[[ $# -eq 0 ]] || fail "Usage: ./scripts/release.sh"
[[ "$(uname -s)" == Darwin ]] || fail "The combined release requires macOS to install the local app."
[[ "$(git branch --show-current)" == main ]] || fail "Run the release from main."
revision=$(git rev-parse HEAD)
remote=$(git ls-remote --exit-code origin refs/heads/main)
[[ "${remote%%$'\t'*}" == "$revision" ]] || fail "Push the release commit to origin/main first."

source_dir="$RUST_RELEASE_DIR/source"
mkdir "$source_dir"
git archive "$revision" | tar -xf - -C "$source_dir"
REPO_CITY_BUILD_REVISION="$revision" VIBE_CITY_BUILD_PROFILE=release "$source_dir/scripts/build-macos.sh" --locked

repository=bobishh/repo-city
run=$(gh workflow run release.yml --repo "$repository" --ref main -f "expected_revision=$revision")
printf '%s\n' "$run"
[[ "$run" =~ ^https://github\.com/bobishh/repo-city/actions/runs/([0-9]+)$ ]] ||
    fail "GitHub did not return the release run ID. Use an updated GitHub CLI and check Actions before retrying."
run_id="${BASH_REMATCH[1]}"

for delay in 600 900 1200 1200; do
    sleep "$delay"
    result=$(gh run view "$run_id" --repo "$repository" --json headSha,status,conclusion \
        --jq '[.headSha, .status, .conclusion] | @tsv')
    IFS=$'\t' read -r run_revision status conclusion <<< "$result"
    [[ "$run_revision" == "$revision" ]] || fail "GitHub started the release for $run_revision."
    if [[ "$status" == completed ]]; then break; fi
done
[[ "$status" == completed ]] || fail "GitHub is still running the release. See $run."
[[ "$conclusion" == success ]] || fail "GitHub release ended with $conclusion. See $run."

headers=$(curl --fail --silent --show-error --max-time 15 --head https://repo-city.meta-uber-engineer.dev/up)
deployed=$(awk 'tolower($1) == "x-repo-city-revision:" { sub(/\r$/, "", $2); print $2 }' <<< "$headers")
[[ "$deployed" == "$revision" ]] || fail "Production reports ${deployed:-no revision}, expected $revision."

"$CARGO_TARGET_DIR/install-macos" "$source_dir/dist/Repo City.app" \
    "$project/dist/Repo City.app" "/Applications/Repo City.app"
printf 'Released %s\n' "$revision"
