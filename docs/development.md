# Repo City development

## Local Git and source inspection

The native app can read immutable commits from a local Git checkout. Use
`--rev REF` to select a commit, branch, or tag. Pass `--base REF` to compare
with that revision directly. To review a branch from its merge base, resolve
the base with Git before launching.

```sh
./scripts/run-native.sh . --rev HEAD --base HEAD~1 --file web/app.mjs
```

The native Live worktree mode compares on-disk content with `HEAD`. It follows
staged and unstaged changes and untracked files that Git does not ignore. The
watcher groups filesystem events and assembles snapshots on a background
thread. The city keeps existing file positions and animates building height
changes when it switches snapshots. The watcher follows the batching pattern
from Sloposcope at `11ebbc7b33a3e8faf3cee8bc0ee155290bf3940e`. Repo City
passes snapshots to its scene instead of maintaining a graph in SQLite.

Use **Tab → Trace** to paste a stack trace on desktop or in the browser.
For command-line loading, save the trace to a file and pass `--trace FILE`.
Press **T** in the city; **W** and **S** follow the supplied frame order.
The same importer handles both entry points. It accepts repository-relative
`path:line` frames and common runtime stack formats; unresolved locations appear
in the tablet's Trace preview.

Press **Enter** to enter the source wall and left-click a function to detach its
declaration into a private draft. **R** restores it. **F6** explicitly exports
a changed draft in a new subdirectory of `Exports` under Repo City's settings
directory. Its name identifies the checkout and snapshot and includes a unique
suffix. Each copy preserves the original relative path.
The app reads the inspected checkout without modifying it. Drafts live in
the current session. Revealed ranges and review marks are keyed by checkout
or GitHub repository, revision, and comparison base. The browser uses
IndexedDB and the Mac app stores `progress.sqlite3` in
`~/Library/Application Support/Repo City/`.

The city uses directory paths and file metadata to position buildings.
Source loads on demand. The desktop and browser use the same pinned Starry
Night TextMate catalog, including Lean 4. The desktop reads compressed
grammars from the app. The browser loads them in a Web Worker. Unknown
formats show plain text. Native Tree-sitter function extraction and structural measurements
cover supported languages. The city streams up to 5,000 nearby buildings while search covers the full
comparison. UTF-8 source inspection is limited to 1 MiB per file, except for
paged Markdown documents up to 16 MiB. Binaries and symlinks keep their positions
in the city.

The active presentation is configured in
[`world_sets/code-city.json`](../world_sets/code-city.json). Source revisions
and hashes for reused code are recorded in
[`source-provenance.json`](source-provenance.json). The city uses the copied
`rounded_box` mesh for buildings and the Android tool model. The mesh module
contains only that shared geometry.

For isolated local runs, set `VIBE_CITY_CONFIG_DIR` to a separate preferences
directory. This keeps test notes, reading progress, and sound settings separate.

The desktop Codex integration follows Ecky's app-server configuration at
`9ea94d7`. It requests Codex's automatic review for workspace sandbox increases
and preapproves the checkout-bound Repo City MCP tools. Manual requests can still
be shown by the provider. User acceptance of MCP flight proposals is handled
separately in the city.

## Build and test

The Rust tests build a local agent executable for the ACP and Codex protocols.
To use a prebuilt fixture, set `REPO_CITY_AGENT_FIXTURE` to its absolute path.
Web builds use Rust, `curl` and `tar`. Browser tests require Chromium or Chrome.
Set `CHROMIUM` to the browser executable if it is outside the standard locations.

```sh
cargo fmt --all -- --check
cargo test -p repo-world -p repo-city -p repo-city-web-server -p repo-city-web-tools --locked

rustup target add wasm32-unknown-unknown
# Install wasm-bindgen-cli at the wasm-bindgen version in Cargo.lock.
./scripts/build-web.sh
./scripts/test-browser.sh
```

To serve the browser build locally, run
`PORT=18791 cargo run --locked -p repo-city-web-server` and open
[http://127.0.0.1:18791](http://127.0.0.1:18791). Browser tests start their
own server on a free port. The Rust runner launches an isolated Chromium
profile and runs browser modules against GitHub API fixtures.
Use `./scripts/test-browser.sh --grep '^unit: '` to run only module tests.
These need just `cargo run --locked -p repo-city-web-tools -- assets web/dist`
instead of a full WASM build.

Open tabs load the engine version pinned in their HTML when you open a city.
Regular web builds keep those versions. After closing old tabs, run
`./scripts/build-web.sh --prune` to remove older generated engine bundles.
It retains the versions referenced by the new and previous HTML files.

On macOS, run the ACP write protection fixture from a process that can apply
Seatbelt. It checks the live checkout and external Git directory through direct
paths, symlinks, and child processes.

```sh
cargo test -p repo-city --lib --locked protects_checkout_and_external_git_store -- --ignored
```

To run the native configured Architect smoke, use a disposable Git checkout
with a tracked `README.md` and an empty file named `city-smoke-sentinel`. In an
isolated `VIBE_CITY_CONFIG_DIR`, register an agent with ID `architect-fixture`,
the absolute path to the binary built with
`cargo build --locked -p repo-city-agent-fixture`, and the arguments
`["configured-architect", "fixture argument; literal"]`.
Leave construction disabled. Run the native binary with
`--repo /path/to/checkout --live --smoke-feature /path/to/screenshots`.
Read `passed.txt` in the screenshot directory for the observed outcome.

## Deploy

### MetaMesh rooms

The host client maintains room membership, links, chat and shared positions.
Guests discover the host through the link or QR code and connect over MetaMesh.
The browser loads the pinned SDK and the shared Rust room authority from the
static `mesh/` assets. Set `REPO_CITY_MESH_SDK` to a local SDK checkout when it
lives outside `../mesh`. The script reads the revision pinned in the fixture.

Clients use the SDK relay route when required. Browser hosts use Iroh's public
relay hosts without trailing dots so WebKit can open their WebSocket connections.
For isolated tests, build and run
`./scripts/build-mesh-test-relay.sh ../mesh /path/to/fixture` and start the
resulting `repo-city-mesh-test-relay` executable. It prints its loopback relay
URL. Use `REPO_CITY_MESH_RELAY` to select this relay in the desktop host and
`REPO_CITY_TEST_MESH_RELAY` for the browser host. The relay has no room registry
and does not retain room state.

```sh
REPO_CITY_TEST_PARTY=1 REPO_CITY_TEST_MESH_RELAY=http://127.0.0.1:<port> \
  REPO_CITY_TEST_MESH_ASSETS=/path/to/web/dist/mesh \
  ./scripts/test-browser.sh --grep review-party.spec.mjs
```

Human and shared agent audio travel on independent WebRTC tracks. The room
transmits signaling over MetaMesh. Clients use STUN by default. Desktop clients
can select additional STUN or TURN servers through `REVIEW_PARTY_ICE_SERVERS`
as a JSON array. Each participant uses their own GitHub
authorization to load repository source, independently of room admission.

### Application deployment

[GitHub Actions](../.github/workflows/ci.yml) checks formatting, browser services
and the repository core. A separate Linux job tests game state, storage and
rendering. Build and verify WASM and desktop packages locally from the same
release commit.

[Repo City Web](https://repo-city.meta-uber-engineer.dev/) runs the Rust server
in [crates/web-server](../crates/web-server) behind the shared Hetzner
`kamal-proxy`. It serves the site, precompressed WASM, and the GitHub integration
from the same origin. The [manual release workflow](../.github/workflows/release.yml)
checks the built application in Chromium before publishing
`ghcr.io/bobishh/repo-city:<commit>`, then deploys that image
through Kamal. `use_published_image` reuses a verified image tagged with the
same commit. The VPS checks run against the deployed container. A normal
release also checks the public origin; select `preflight` during a DNS migration.

Set `DEPLOY_SERVER_IP` as a production environment variable and configure
`DEPLOY_SSH_PRIVATE_KEY` and `DEPLOY_SSH_KNOWN_HOSTS` from the shared VPS setup.
GitHub authorizes the workflow's GHCR reads and writes. Kamal uses automatic
Let's Encrypt TLS by default. To verify the current hostname before changing
its A record, set `REPO_CITY_TLS_CERTIFICATE` and `REPO_CITY_TLS_PRIVATE_KEY`
as production secrets with a matching publicly trusted certificate and PEM key.
Use the automatic certificate after the hostname points to the VPS.

For a cutover, check HTTPS directly against the VPS with `curl --resolve`
using the public hostname. Preserve the Worker and its deployed version.
Detach the Worker custom domain and create a DNS-only A record for the VPS.
To roll back, remove that A record and attach the same custom domain to the
preserved `repo-city` Worker. Keep the existing GitHub App configuration and
OAuth secret on both hosts throughout the switch.

For GitHub sign-in, register a public [GitHub App](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/registering-a-github-app)
with callback `https://repo-city.meta-uber-engineer.dev/github/callback`.
Grant read access to repository Contents, Metadata, and Pull requests,
and account Starring. Leave the webhook and OAuth authorization during
installation disabled. Set `REPO_CITY_GITHUB_CLIENT_ID`,
`REPO_CITY_GITHUB_CLIENT_SECRET`, and `REPO_CITY_GITHUB_APP_SLUG` as secrets
in the `production` environment, then deploy. A private PR from a fork
requires access to the base repository and the head fork. The server keeps
the user token in an encrypted HttpOnly cookie with an eight-hour lifetime.
Reuse the current OAuth secret when changing hosts to preserve existing sessions.
The server uses `PUBLIC_ORIGIN` for callback URLs and origin checks.
The preserved Worker uses `web/github-auth.mjs` and `web/pr-review.mjs`.

The VPS shares an in-memory cache for public Git trees and blobs under
`/github/public/`. It fetches those objects anonymously and keys them by
repository, object ID and tree representation. Concurrent reads of the same
key share a request. Reuse requires a public conditional response from GitHub.
If validation fails, clients fall back to the ordinary GitHub read path.
Private objects, credentials, account lists, and review data stay outside this cache.

A standard build serves the original HTML and has no browser collector. An
operator can set the production `REPO_CITY_BROWSER_SCRIPT` secret to enable an
external browser script at runtime. The JSON value takes an HTTPS `src` and an
optional `data` object of string attributes, for example
`{"src":"https://collector.example/client.js","data":{"project":"example"}}`.
Kamal passes it to the server as `BROWSER_SCRIPT`. The server adds the script
to the served index. Use only browser-scoped values in `data`, which visitors can read.
Clear the deployment setting and redeploy to disable the script.

The optional GitHub App needs **Pull requests: write** for explicit PR
comment publication. Read access still permits private drafts and GitHub
thread viewing. The server accepts review writes only from the site origin
with a valid user session, and checks that the comment still targets the
current PR head and an available GitHub diff range.

The Rust build tool downloads the browser libraries pinned in
[`assets.tsv`](../crates/web-tools/assets.tsv) and verifies SHA-512 before
extraction. Set `REPO_CITY_ASSET_CACHE` to reuse verified archives across builds.
When updating Starry Night or the Linguist metadata, run
`cargo run --locked -p repo-city-web-tools -- desktop` to refresh the
committed native catalog, grammar pack and license notices. The web tests
compare the entire pack with the package used in the browser. Filename and
interpreter metadata come from the pinned Linguist projection in
`web/syntax-language-map.json`. Ambiguous extensions
prefer common grammars and `.lean` defaults to Lean 4. These are deterministic
rules, rather than GitHub's statistical language classifier. Assets, Oniguruma
WASM, source modules and license notices are served from the game origin.

Add Tree-sitter import support in
[`config/connection-grammars.json`](../config/connection-grammars.json) with
extensions, a pinned WASM URL, the SHA-256, a capture query, and a resolver.
The browser and macOS download new parsers when inspecting connections and
reuse verified bytes from the local cache. The macOS cache lives under
`~/Library/Application Support/Repo City/syntax/`. Linux and Windows use the
compiled connection parsers.
