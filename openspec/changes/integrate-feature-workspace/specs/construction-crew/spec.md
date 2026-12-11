## ADDED Requirements

### Requirement: Show the construction crew at observed work sites

The City SHALL represent active Foreman and Worker sessions with distinct animated robot models at files reported by the selected provider. Crew models SHALL have original silhouettes and retain the red Foreman and yellow Worker role colors. Multiple Workers SHALL appear as separate figures, including when they report activity at the same file. Crew figures SHALL disappear when their observed work ends.

#### Scenario: Three sessions report activity at one file

- **GIVEN** a Foreman and two Workers are active in the live checkout
- **WHEN** their sessions report work at the same file
- **THEN** the City shows one Foreman and two recognizable Workers next to each other at that file
- **AND** completed sessions leave the work site
