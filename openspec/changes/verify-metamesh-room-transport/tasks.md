## 1. Pin and contract

- [x] 1.1 Pin one SDK commit for native source and browser WASM and lock fixture dependencies.
- [x] 1.2 Define host authority, link and QR admission, message budgets, expiry, revocation, and reconnect semantics.
- [x] 1.3 Implement room creation and admission in the host client and remove HTTP room routes from both clients. Verify that link and QR entry work with static hosting.
- [x] 1.4 Verify concurrent invitation redemption, expiry, revocation, and rejection of lease replay on another MetaMesh endpoint.

## 2. Interoperability and media

- [x] 2.1 Add direct and relay matrix checks, mixed three-peer reconnect, and baseline/load probes.
- [x] 2.2 Verify the live matrix, capture pose and Opus delivery measurements, and check the mixed direct transport gap on a host with loopback networking.
- [ ] 2.3 Verify mixed room control over the intended production relay and verify the separate WebRTC room and agent audio tracks before cutover.
