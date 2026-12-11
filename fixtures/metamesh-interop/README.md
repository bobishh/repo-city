# MetaMesh room transport fixture

Run from the Repo City root with Rust 1.98 or newer, CMake, Node 22, Chromium, and a shell allowed to bind TCP and UDP loopback sockets.

```sh
npm ci --prefix web
npm --prefix web exec playwright install chromium
node fixtures/metamesh-interop/run.mjs ../mesh
```

Use `REPO_CITY_MESH_CHROME_CHANNEL=chrome` to use installed Chrome in a fresh Playwright profile. Omit the checkout argument when MetaMesh is in `../mesh`. The checkout needs the Git object for `643273a6a851408d0d38ead99ecd6f8965dff035`. It may be dirty or checked out at another revision. Use the `--check` flag before the checkout argument to initialize the pinned WASM and run the native Opus and probe checks without opening sockets.

The runner archives source and checked-in browser WASM from [the pinned revision](mesh.rev) into a temporary directory. [The room frame limit](native-room-limit.patch) caps the native SDK reader at the room protocol budget. [The loopback patch](native-lab.patch) disables public discovery, binds native direct peers to loopback UDP only, and disables IP routes for relay peers. The room authority uses only the frame limit patch. Native Iroh and the lab relay use `1.2.0`. The pinned browser WASM uses Iroh `0.98.2`. The fixture adds the relay and Opus test dependencies to the SDK's native lock. The Playwright version comes from Repo City's web lockfile. The tests use synthetic accounts and room data.

## Route checks

| Peers | Direct | Mesh relay |
| --- | --- | --- |
| Browser ↔ browser | Require the SDK's `webrtc` route. Bootstrap uses the loopback relay. | Explicit `dialRelay` and relay byte counters. |
| Native ↔ native | Only loopback QUIC with the relay disabled. | Native endpoints have no IP transport. Relay byte counters corroborate payload delivery. |
| Browser ↔ native | Check the pinned `NativeNode` bootstrap gap. Its router does not register the browser WebRTC bootstrap protocol. | Dial in both directions using the browser `match/sync/0` protocol and verify relay byte counters. |

Each pair must echo exact bytes with both peers acting as dialer. A mixed room of two browser peers and one native peer sends control-shaped messages over all six directed links, closes and reopens one link with the same endpoints, and verifies delivery on every link again. The fixture uses synthetic messages and open loopback-native admission. The [room contract](../../openspec/changes/verify-metamesh-room-transport/design.md) defines production authorization and replay separately.

A separate scenario checks single-use invitations, endpoint-bound leases,
signed snapshots, chat deduplication, pose delivery, session replacement, and
revocation over the same MetaMesh relay. Playwright also exercises mixed rooms
with the desktop client and browser authority in turn.

## Pose and audio probes

Each probe runs a two-second baseline and a two-second loaded sample window. The sender offers poses at 20 Hz and 20 ms frames of synthetic 48 kHz mono Opus audio at 50 Hz. The Rust check decodes the Opus fixture. On each lane the sender keeps one exchange in flight and skips the next sample if it would queue behind an unfinished exchange. Each report includes scheduled samples, verified replies, skipped and failed samples, RTT percentiles, and how many completed within 100 ms of the scheduled send. Loaded probes exchange competing 32 KiB frames on the same connection. For relay probes the lab caps each client's ingress at 96 KiB/s and requires the relay's rate-limited byte counter to rise. The direct probe gives a loopback comparison under competing stream traffic.

The probe measures byte carriage and round-trip timing. It does not measure one-way latency, microphone capture, jitter-buffer playout, or internet NAT coverage. `mesh-calling` at the pin signs offer, answer, ICE, reject, and end signals. It provides no room audio transport. Browser `BrowserStream` I/O is reliable and FIN-delimited. It does not expose a datagram lane or media tracks. Native `NativeNode` exposes Iroh RPC, gossip, and blobs. The vendored WebRTC facade has a separate native adapter, outside the public `NativeNode` runtime exercised by this fixture. A complete room media path and real playout verification remain prerequisites for voice cutover.
