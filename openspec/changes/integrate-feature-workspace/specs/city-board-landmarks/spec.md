## ADDED Requirements

### Requirement: See both physical boards from the project map and city streets

The City SHALL place its Chat and Documents boards as giant physical landmarks sized for the opened city. The full project map SHALL frame both boards and show their upward-facing displays. In flight, the boards SHALL have unobstructed approaches from city streets and remain discoverable from far districts when facing them. Their physical surfaces SHALL use the existing chat, README, sketches and feature status data.

#### Scenario: View a large repository on the project map

- **GIVEN** a city spans several districts
- **WHEN** the user opens the full project map
- **THEN** both physical board landmarks are visible in the framed scene alongside the districts

#### Scenario: Approach the boards from a distant district

- **WHEN** the user looks toward the boards from another district and approaches them
- **THEN** the displays are identifiable from afar and become readable along the approach

### Requirement: Exclude generated work files from Repo City's own live checkout

Repo City's Git ignore rules SHALL exclude its root generated work directory while preserving its on-disk contents and the normal handling of other untracked files.

#### Scenario: Open Repo City's checkout with generated artifacts

- **WHEN** Repo City's live checkout contains temporary files under its root work directory
- **THEN** those files do not appear in the city, while ordinary untracked source files still appear
