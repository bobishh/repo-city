## ADDED Requirements

### Requirement: Send live poses over MetaMesh

Authenticated room members SHALL exchange current positions and facing direction through the MetaMesh pose lane. The host SHALL accept poses only from current members and coalesce updates by sender. Receivers SHALL discard older sequence numbers for the same membership generation. Pose delivery SHALL continue across a direct-to-relay route change and leave the microphone closed.

#### Scenario: Two room members have voice disabled

- **GIVEN** two participants joined the same authenticated room without enabling audio
- **WHEN** their pose channel opens and one changes position
- **THEN** the other receives the pose without microphone access

#### Scenario: A peer loses its direct path

- **WHEN** an authenticated peer switches to the MetaMesh relay
- **THEN** the peer receives the latest poses and delayed poses from the old path cannot overwrite them
