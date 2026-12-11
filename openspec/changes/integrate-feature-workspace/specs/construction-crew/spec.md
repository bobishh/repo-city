## ADDED Requirements

### Requirement: Show the construction crew at observed work sites

The City SHALL represent active Foreman and Worker sessions with distinct animated robot models at files reported by the selected provider. Crew models SHALL have original silhouettes and retain the red Foreman and yellow Worker role colors. Multiple Workers SHALL appear as separate figures, including when they report activity at the same file. Crew figures SHALL disappear when their observed work ends.

#### Scenario: Three sessions report activity at one file

- **GIVEN** a Foreman and two Workers are active in the live checkout
- **WHEN** their sessions report work at the same file
- **THEN** the City shows one Foreman and two recognizable Workers next to each other at that file
- **AND** completed sessions leave the work site

### Requirement: Show what the crew is doing at a file

The City SHALL place the crew at the file facade and show work actions tied to observed provider events. The Foreman SHALL consult a checklist. Workers SHALL scan the facade during reported reads or searches, work on the facade during reported edits, and operate a terminal during reported commands. Waiting or unspecified activity SHALL use a neutral pose.

During edits, the monitor Worker SHALL hammer a crutch and the painter Worker SHALL weld a bicycle frame. Both workpieces SHALL be mounted at the reported facade. The monitor's pupil SHALL follow its work action. When a session reports a different file, the same robot SHALL teleport to the new facade.

#### Scenario: Watch two Workers perform different operations

- **GIVEN** one Worker is reading a file and another is editing it
- **WHEN** the provider reports those operations
- **THEN** the City shows a scan and edit work at the facade
- **WHEN** the first Worker starts a command
- **THEN** that Worker switches from the scan to the terminal
