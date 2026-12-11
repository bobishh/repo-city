## ADDED Requirements

### Requirement: Create and join rooms through MetaMesh

The host client SHALL create a room and own its authority on an authenticated MetaMesh endpoint. Browser and desktop clients SHALL use MetaMesh for discovery, admission, membership, invitations, room events, and WebRTC signaling. The clients SHALL work with a static web origin and the supported MetaMesh route, with no Repo City HTTP room API or room directory.

#### Scenario: Two participants use separate networks

- **GIVEN** a static web client and a desktop client have access to the supported MetaMesh relay
- **WHEN** one starts a room and the other opens its invitation
- **THEN** the invitee joins through the host's authenticated endpoint and exchanges room events without a Repo City HTTP room backend

### Requirement: Share and redeem a room invitation

The host SHALL be able to copy an invitation link or show a QR code containing that same link. Its versioned fragment SHALL carry the room ID, authority endpoint and verification key, relay routing information, and an expiring single-use invitation. The authority SHALL consume the invitation atomically with issuing a membership lease bound to the connecting endpoint. The host SHALL be able to revoke unused invitations. Invitation secrets SHALL stay out of HTTP requests, logs, analytics, and repository requests. Room membership SHALL grant no access to GitHub source, diffs, credentials, or private drafts.

#### Scenario: Join by scanning the host's QR code

- **GIVEN** the host has a current invitation for an open room
- **WHEN** the invitee scans the QR or opens its copied link
- **THEN** Repo City connects to the named MetaMesh authority and redeems the same invitation

#### Scenario: The invitation cannot authorize another endpoint

- **GIVEN** an invitation was consumed, revoked, or expired
- **WHEN** another endpoint presents the invitation
- **THEN** the authority rejects it without disclosing the roster, chat, shared review state, or media signaling

### Requirement: Bound authenticated room messages by lane

Clients SHALL accept messages only from authenticated endpoints with a current lease and authority roster entry. Control messages SHALL be reliable, bounded, ordered by an authority cursor, and deduplicated on retry. Focus, cues, chat, and sketches SHALL use existing user controls. Poses SHALL coalesce under load, use per-member generation and sequence ordering across routes, and function with the microphone off. Room voice status and authorized WebRTC signaling SHALL be room control messages. Human and shared agent audio SHALL flow on separate WebRTC tracks under the current membership and consent state. WebRTC playout SHALL discard late audio without replay. Local agent voice SHALL use its independent provider transport.

#### Scenario: Pose and voice compete with room traffic

- **GIVEN** three admitted reviewers share a room and leave microphones off by default
- **WHEN** control traffic and fast pose updates share a constrained route and one reviewer explicitly enables push-to-talk
- **THEN** control events preserve order, each receiver keeps the latest valid pose, voice packets past their playout deadlines are discarded, and the other microphones remain off

### Requirement: Reconnect with current authority state

Clients SHALL reauthenticate the endpoint, verify current membership and resume control from the last applied contiguous cursor or a bounded snapshot. Reconnect SHALL preserve pose high-water marks within the current membership generation and discard buffered audio. Clients SHALL reject removed, expired, displaced, or unconfirmed memberships and stop sending room traffic when authority freshness expires.

#### Scenario: An old connection sends messages after route change and revocation

- **GIVEN** a peer has seen a pose on a direct path and the sender loses that path
- **WHEN** the peer resumes through a Mesh relay and receives a stale pose, then the authority removes the sender
- **THEN** the stale pose cannot move the renderer, the removed sender cannot update room state or deliver voice, and a later transport reconnect cannot restore that membership

### Requirement: Prove transport and media support before cutover

The pinned fixture SHALL exercise bidirectional browser/browser, native/native, and browser/native connectivity on the SDK's supported direct and Mesh relay routes, including a room with more than two participants. It SHALL measure baseline and loaded pose and audio behavior and record any SDK gap. Shipping multiplayer SHALL cut over only after verified behavior and access parity. Room voice SHALL require verified capture, playout and congestion behavior across supported routes.

#### Scenario: A MetaMesh relay can echo Opus payloads

- **GIVEN** the fixture transfers Opus packets over reliable SDK streams
- **WHEN** the fixture reports deadline misses under load
- **THEN** record packet delivery and timing as transport evidence and verify capture and playout separately on the WebRTC media path
