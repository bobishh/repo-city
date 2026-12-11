## ADDED Requirements

### Requirement: See both physical boards from the project map and city streets

The City SHALL place the live Chat and Documents displays in world space above the skyline as luminous writing on a transparent sky. The displays SHALL be placed around the city so ground-level players can find both in every compass direction when looking toward the sky. The full project map SHALL frame both upward-facing displays. Each view of a display SHALL share its content and scroll position. Scrolling over a display SHALL move its contents while ordinary camera controls remain available elsewhere.

#### Scenario: View a large repository on the project map

- **GIVEN** a city spans several districts
- **WHEN** the user opens the full project map
- **THEN** both physical board landmarks are visible in the framed scene alongside the districts

#### Scenario: Read sky writing from street level

- **GIVEN** the player stands at street level in a distant district
- **WHEN** the player looks toward the sky in any compass direction
- **THEN** the live Chat and Documents headings are visible at skyline scale
- **WHEN** the player scrolls over a long document
- **THEN** all views of that document show the new position

### Requirement: Exclude generated work files from Repo City's own live checkout

Repo City's Git ignore rules SHALL exclude its root generated work directory while preserving its on-disk contents and the normal handling of other untracked files.

#### Scenario: Open Repo City's checkout with generated artifacts

- **WHEN** Repo City's live checkout contains temporary files under its root work directory
- **THEN** those files do not appear in the city, while ordinary untracked source files still appear
