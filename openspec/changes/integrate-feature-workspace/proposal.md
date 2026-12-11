## Why

Feature work should start and remain inspectable in VibePad with the user's selected coding agent. The existing city boards are too far from the area people fly through and sit outside the camera framing of the project map.

## What Changes

- Give VibePad a Features tab. Submitting a goal creates a saved feature immediately and shows its plan, progress, role sessions and available activity.
- Use the existing provider adapters for Architect, Foreman and Worker sessions. Preserve explicit approval and construction start.
- Enlarge both physical boards into city landmarks, make the project map frame them, and keep their content readable from the street. The camera can look at the boards directly.
- Exclude this repository's generated work directory from its live city through Git ignore rules.

## Capabilities

### New Capabilities

- `feature-workspace` covers feature sessions, status and controls on VibePad.
- `city-board-landmarks` covers physical board placement and map framing.

### Modified Capabilities

## Impact

The change touches agent session orchestration, VibePad navigation, the City presentation adapter and the project map. Existing saved plans remain readable.
