## ADDED Requirements

### Requirement: Read City boards from the street

The City SHALL enlarge its existing Chat and Documents boards, giving the Documents board more space. A person approaching from the normal street position SHALL be able to read the board titles and the current feature goal, checklist status, and blocker summary when the feature view is selected. Chat and document scrolling SHALL remain usable. Board placement SHALL remain stable when their contents change.

#### Scenario: Approach the boards during construction

- **WHEN** the user approaches the boards during a feature
- **THEN** the Chat board is larger and the larger document board shows the current goal, approved checklist status, and an available blocker
- **AND** the user can read those summaries before standing directly beside the boards

#### Scenario: Open repository documents

- **WHEN** the user chooses repository documents
- **THEN** the document board shows the staged document or README for the current checkout and retains its reading controls

#### Scenario: A review party is active

- **WHEN** the user joins a review party
- **THEN** the boards continue to show room chat and the room document with their usual scroll controls
