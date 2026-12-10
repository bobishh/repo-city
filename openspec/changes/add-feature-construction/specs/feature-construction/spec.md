## ADDED Requirements

### Requirement: Plan and approve a city feature

Repo City SHALL provide Feature Planning mode for an eligible local checkout. The mode SHALL record the goal and use a dedicated Architect subagent to inspect the code and propose or review a plan with acceptance criteria, affected areas and constraints. The user SHALL be able to request revisions and explicitly approve the current plan revision. Construction SHALL require an approved revision and an explicit start action.

#### Scenario: Architect returns a plan for review

- **GIVEN** Feature Planning is available for the current City checkout
- **WHEN** the user submits a feature goal
- **THEN** the coordinator asks a dedicated Architect subagent to review the plan and Repo City presents the resulting goal, checklist and any unresolved constraints for review
- **AND** implementation starts only after the user approves that revision and starts construction

#### Scenario: The plan needs revision

- **WHEN** the user requests changes to a plan under review
- **THEN** the revised plan is presented for a new approval before it can be used for construction

#### Scenario: The harness cannot launch the Architect

- **WHEN** the selected provider cannot confirm a dedicated Architect subagent
- **THEN** Repo City shows why planning is blocked and preserves the goal for retry

### Requirement: Coordinate and inspect construction

Repo City SHALL track the approved plan with one Foreman per active feature and support multiple Workers assigned to its tasks. The Foreman SHALL report progress and blockers against checklist items using observable evidence. Repo City SHALL identify the approved plan revision, task, assigned role, and its status where known. The City SHALL distinguish the Foreman with a red hard hat and Workers with yellow hard hats wherever verified activity can be placed.

#### Scenario: Two Workers build one feature

- **GIVEN** the user approved a plan with independent tasks
- **WHEN** the user starts construction
- **THEN** the coordinator runs two Workers and one Foreman for that feature and shows their assignments and confirmed progress
- **AND** selecting available evidence opens the relevant activity or source location

#### Scenario: Work is blocked

- **WHEN** a task fails, needs a decision, or cannot be verified
- **THEN** the user can see the affected checklist item and available evidence
- **AND** the app keeps the task visibly unresolved

### Requirement: Inspect scoped harness events

Repo City SHALL expose supported lifecycle, plan, command output, tool, approval and file events for the feature's session and verified subagents. Events SHALL identify their actual source and use reported locations for City links. Repo City SHALL show when history or child events are unavailable, disconnected, or incomplete. Feature data and harness output SHALL remain scoped to the authorized local checkout and SHALL stay out of room chat and shared documents.

#### Scenario: Inspect a Worker event

- **WHEN** an identified Worker's harness reports a failed command with an explicit file location
- **THEN** the user can inspect that Worker's reported event and navigate to the location when it resolves in the current checkout

#### Scenario: Events are unavailable or belong to another checkout

- **WHEN** a harness disconnects, lacks a supported child event stream or returns an event for an unrelated session
- **THEN** Repo City shows available evidence and the coverage gap while keeping unrelated activity out of the feature view
