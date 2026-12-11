## ADDED Requirements

### Requirement: Start a room and share an invitation

Repo City SHALL let a participant start an ordinary room and optionally pin a GitHub repository comparison, including an open or historical pull request. The host SHALL be able to copy an invitation link or show its QR code. Repo City SHALL create and redeem invitations over MetaMesh. Each invitation SHALL be time limited, single use, and revocable by the host. Anyone holding a valid unused invitation can join, and the invite UI SHALL make that audience clear. Admission SHALL follow measured network and client budgets.

#### Scenario: Another participant joins the host's room

- **GIVEN** a host has started an ordinary room
- **WHEN** another participant scans the host's QR code or opens the copied invitation link
- **THEN** Repo City connects to the host through MetaMesh and adds the participant to the roster without requiring a GitHub account

#### Scenario: Invitation is already used, expired, or revoked

- **WHEN** a participant opens an invitation that cannot be redeemed
- **THEN** Repo City reports that the invitation is unavailable and keeps the participant outside the room

### Requirement: Adapt party traffic to available resources

Repo City SHALL evaluate room admission and voice availability using the deployed topology, member count, concurrent talkers, negotiated media rates, presence fanout, and measured endpoint/service network and CPU budgets. Measurement windows, headroom, quality targets, and operational ceilings SHALL be configurable and justified by reproducible tests. Counts used in test fixtures SHALL NOT become product limits. The service SHALL prioritize membership, focus, and line cues over coalescible poses, adapt traffic to connection health, and distinguish unavailable voice from unavailable party membership.

#### Scenario: Admit another reviewer beyond a baseline fixture size

- **WHEN** an authorized invitee joins a party within its measured resource budgets, including a party larger than the baseline test fixtures
- **THEN** Repo City admits the reviewer without rejecting the join solely because the fixture's member count was exceeded

#### Scenario: More simultaneous talkers strain a connection

- **WHEN** concurrent voice senders or worsening link conditions exceed an endpoint's configured quality budget
- **THEN** Repo City coalesces pose traffic and adapts supported media settings while preserving priority room events
- **AND** if acceptable voice remains unavailable, the affected reviewer sees why and can continue presence and shared navigation when those budgets permit

#### Scenario: A proposed join exceeds a resource budget

- **WHEN** a proposed join would exceed a measured endpoint or service budget after available adaptation
- **THEN** Repo City explains the affected resource and recovery action, offering presence without voice when feasible or declining the join when presence itself cannot be sustained
- **AND** existing healthy members retain their session and authorization checks continue

#### Scenario: A client does not report a bandwidth estimate

- **WHEN** a browser or native adapter lacks a requested capacity statistic
- **THEN** Repo City treats the value as unknown and uses observed traffic, media health, and the configured fallback policy
- **AND** it does not treat missing data as zero capacity, unlimited capacity, or a fabricated measurement

### Requirement: Keep participants on a pinned comparison

When a room pins a comparison, members SHALL enter its shared repository view only after loading the exact base and head under their own repository authorization and selecting a compatible layout. Repo City SHALL suspend repository navigation if the required access or snapshot becomes unavailable. Ordinary rooms SHALL allow conversation independently of a repository.

#### Scenario: PR head changes during review

- **WHEN** a new commit arrives after the room starts
- **THEN** the room keeps the pinned comparison and shared locations continue to resolve against it

#### Scenario: Invitee cannot open a private comparison

- **WHEN** GitHub denies access or the pinned snapshot cannot be loaded
- **THEN** Repo City reports the error and keeps the repository view unavailable

#### Scenario: A member loses GitHub read access

- **WHEN** the repository integration reports that read access has ended
- **THEN** Repo City closes the shared repository view and disables repository navigation

### Requirement: Share live presence and review focus

Repo City SHALL show each member's name and live position in the city. Each member SHALL be able to opt in to showing their current reading focus to their party. While they are viewing code, focus SHALL identify the file and side and include an anchor when known. Repo City SHALL show this focus at the building and in the party roster. Each member SHALL be able to explicitly share a fixed file, side, and line range. Either indicator SHALL offer a jump for a recipient while leaving the recipient's camera under their control until selected.

#### Scenario: See and join a teammate's current reading view

- **WHEN** a member with live focus enabled opens code on a building
- **THEN** teammates see that member's indicator on the building and the current file and side in the roster
- **AND** selecting the indicator flies the teammate to that side and uses the current line anchor when available

#### Scenario: Switch between code views

- **WHEN** a member with live focus enabled switches to another file or side
- **THEN** their badge and roster entry reflect the new focus and no badge remains at their former view

#### Scenario: Clear live reading focus

- **WHEN** a member leaves the active code view to fly, goes idle, turns off live focus, or disconnects
- **THEN** their reading indicator clears from the building and roster
- **AND** any line range they explicitly shared during the party remains available

#### Scenario: Keep reading focus private

- **WHEN** a member views code with live focus disabled
- **THEN** their presence stays visible to the party without broadcasting their current file or side

#### Scenario: Join a teammate at a diff

- **WHEN** a member shares a line range and another selects that cue
- **THEN** Repo City flies the recipient to the same file and positions the camera at that range on the specified side

#### Scenario: Keep flying after a teammate changes focus or shares lines

- **WHEN** another member changes their live focus or shares a range and the recipient keeps flying
- **THEN** the focus indicator or cue updates without moving the recipient's camera

#### Scenario: Remove a member from the party

- **WHEN** the host removes a member
- **THEN** Repo City ends that member's room and media connections, removes their avatar from other clients, and rejects reconnect attempts without a new invitation

### Requirement: Speak on demand in the party

Where voice is available, Repo City SHALL request microphone access only when a member explicitly enables voice. The microphone SHALL send audio only while that member holds push-to-talk. Members SHALL be able to see who is speaking and mute another member locally. Repo City SHALL stop sending audio on release, focus loss, leave, removal, or explicit disable. The service SHALL keep voice ephemeral.

#### Scenario: Speak and release the control

- **WHEN** an enabled member holds push-to-talk and then releases it
- **THEN** unmuted listeners hear audio and see the speaker indicator while the control is held, and transmission stops on release

#### Scenario: Microphone permission is denied

- **WHEN** a member denies microphone permission
- **THEN** Repo City displays that voice is unavailable and the member can continue using presence and shared locations

#### Scenario: Leave or lose focus while speaking

- **WHEN** the transmitting client leaves the room or loses window focus
- **THEN** audio transmission stops and any later transmission requires a fresh push-to-talk press

### Requirement: Mute the local microphone for the room

Repo City SHALL provide a room microphone mute control. On desktop, F9 SHALL toggle it outside text entry. While muted, the local microphone SHALL send no audio to the room, including during push-to-talk. Room playback and the local agent conversation SHALL continue. A reconnect SHALL preserve the room microphone mute.

#### Scenario: Mute the room microphone while talking to an agent

- **GIVEN** a desktop member is transmitting to a room and has an active local agent conversation
- **WHEN** the member presses F9 outside text entry
- **THEN** microphone transmission to the room stops, the member still hears the room, and the local agent continues to receive the member's speech

### Requirement: Route conversation independently to party and agent

Repo City SHALL provide independent party and local agent audio destinations. An enabled and connected agent MAY receive both the local participant and remote participants after the room visibly indicates that the conversation is forwarded to that agent and participants have enabled sharing their voice with party agents. Disconnected or disabled agents SHALL receive no audio. Agent-generated speech SHALL NOT be fed to any agent input. Human conversation SHALL continue when an agent disconnects.

#### Scenario: Two participants connect their agents

- **GIVEN** two participants have enabled party voice and consented to sharing it with party agents
- **WHEN** both enable conversation input to their connected local agents
- **THEN** both agents receive the two participants' speech without duplicate forwarding or agent-generated speech

#### Scenario: One participant has no agent

- **GIVEN** both participants have enabled human party voice
- **WHEN** one participant has no connected agent
- **THEN** the participants still hear each other and no audio is sent to that absent agent

### Requirement: Share agent voice with the room on demand

Repo City SHALL play a connected agent's voice privately by default. A member whose provider exposes agent audio SHALL be able to explicitly share that voice with the room as a separate track identified by member and agent. Repo City SHALL show the current audience and stop transmitting the track when sharing is disabled or the agent disconnects. Listeners SHALL be able to mute the track and adjust its volume independently. Sharing the agent's output SHALL leave the room microphone mute and all room-to-agent consent settings intact. Repo City SHALL show when the provider does not support sharing agent audio.

#### Scenario: Change who hears the agent

- **GIVEN** a member is in a room with a supported local agent and the room microphone is muted
- **WHEN** the member enables agent voice sharing and later disables it
- **THEN** the member hears the agent throughout, the room hears the agent only while sharing is enabled, and the member's microphone stays muted for the room

### Requirement: Keep draft notes and publication under the author's control

Party traffic MAY carry membership, presence, opt-in reading focus, explicitly shared locations, chat, shared sketches, collaboration metadata, and voice signaling. Focus indicators and line cues SHALL carry location metadata without source text or diffs. Draft bodies and reading progress SHALL stay with the reviewer. Entering a party SHALL suspend auto-publication for the session. Each GitHub publication SHALL require the author to choose the existing publish action.

#### Scenario: Paint code while talking

- **WHEN** a party member creates a review draft and shares that location
- **THEN** other members receive only the location, and GitHub receives a comment only if its author chooses to publish it

### Requirement: Reconnect or end a party

Repo City SHALL allow a previously admitted endpoint to resume while its membership is still valid. Closing the party or the end of the host's reconnect window SHALL terminate room access and remove temporary room cues.

#### Scenario: Brief interruption

- **WHEN** a member reconnects before the room ends and their access is still valid
- **THEN** they regain the current roster and presence without duplicate membership or replay of previous audio

#### Scenario: Host closes the room

- **WHEN** the host closes the room
- **THEN** members return to solo mode, their drafts stay available, and outstanding invites no longer admit anyone
