## Why

Browser and desktop participants need to create and join a room from a link or QR code. MetaMesh carries discovery, admission, membership, room events, poses, and signaling. WebRTC carries human and agent voice as separate media tracks.

## What Changes

- Pin one MetaMesh revision for the browser and native interoperability fixture and record its local adaptations.
- Run direct and relay exchanges with browser and native peers, exercise a three-member room, and compare pose and Opus packet delivery before and during load.
- Let the host client own room state. Use expiring single-use invitations and endpoint-bound membership leases.
- Verify room entry with static hosting and the MetaMesh relay. Use the Opus probe to characterize the MetaMesh route under load. Verify real audio over WebRTC.

## Capabilities

### New Capabilities

- `metamesh-room-transport` defines the transport and authority contract.

### Modified Capabilities

## Impact

Browser and desktop adapters use the same host-to-peer room protocol over MetaMesh. The web origin serves static assets. GitHub remains the source of repository access and review publication. The solo checkout and local agent voice keep their current storage and transport.
