## Why

A Repo City party lets reviewers fly through the same pinned repository comparison and see which building and side a teammate is reading. Reviewers can fly to a teammate's current view and discuss the code over voice.

## What Changes

- Let participants start a room and share a link or QR code. A review room can pin a GitHub repository comparison, with or without a pull request.
- Put authorized reviewers in the same pinned comparison. When a reviewer enables live focus, show the file and side they are reading on the building and in the party roster. Selecting the indicator flies to that view.
- Let reviewers share a specific line range as a separate cue for the group to revisit.
- Add opt-in push-to-talk with a speaking indicator, a room microphone mute on F9 on desktop, individual peer mute, and host controls to remove a member or close the room.
- Use MetaMesh for invitation redemption and room traffic. Participants load a pinned repository comparison through their own GitHub access.
- Let participants separately enable sending their voice to the party and sending the party conversation to their connected local coding agent. Both participants' agents can receive the conversation when enabled; an absent or disconnected agent receives no audio.
- Keep each agent's output private by default. Let members explicitly share their connected agent's voice as a separate room audio track.
- Keep party cues ephemeral. Each reviewer continues to control their own GitHub comments and local drafts.
- Provide browser and desktop adapters for the same room protocol; enable voice only after interoperability verification. Derive supported room capacity from measured network, client, and service budgets instead of a fixed account count.
- Adapt pose traffic and voice quality to connection health. Explain resource limits and keep shared navigation available when voice cannot be sustained.

## Capabilities

### New Capabilities

- `review-parties` covers invitations, shared review presence and navigation, and voice.

### Modified Capabilities

## Impact

The change adds MetaMesh room membership, presence, and invitations to the city UI. WebRTC transports human and agent audio. GitHub remains the source of repository access and published reviews.
