## ADDED Requirements

### Requirement: Start and inspect a saved feature on VibePad

Repo City SHALL provide a Features tab on VibePad for an eligible solo live checkout. Sending a goal SHALL create and save the feature before provider startup and show its current phase, including waiting, connected work, review, blocked and complete. Approval and construction start SHALL remain explicit. Closing the tab SHALL keep the feature and active sessions available when it reopens. The feature detail area SHALL support scrolling for overflowing content and avoid showing scrollbar controls for an empty or fitting view.

#### Scenario: Submit a goal and reopen while planning

- **GIVEN** VibePad is open in a solo live checkout
- **WHEN** the user sends a goal, closes VibePad, and reopens Features
- **THEN** the same goal and its current status are visible, with an approval control when the plan is ready

#### Scenario: Provider startup fails

- **WHEN** a provider fails to start or returns an unusable plan
- **THEN** the saved goal remains visible with the failure and a way to retry

### Requirement: Run feature roles through the selected provider

Repo City SHALL use the selected agent provider for dedicated Architect, Foreman and Worker sessions, using the existing adapter interface. Repo City SHALL identify each role by its actual session and show provider-reported status, task ownership, activity and missing coverage. Construction SHALL use the approved checklist and allow independent Worker tasks to run concurrently.

#### Scenario: Plan using a provider connected through ACP

- **WHEN** the user starts a feature with an eligible ACP provider selected
- **THEN** the provider's Architect session runs and the feature view exposes its actual activity and returned plan

#### Scenario: Inspect construction

- **WHEN** construction starts from an approved checklist with two independent tasks
- **THEN** the feature view shows the Foreman, both Worker sessions, their assignments and confirmed task progress
