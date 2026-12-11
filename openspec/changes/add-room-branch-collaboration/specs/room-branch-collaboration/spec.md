## ADDED Requirements

### Requirement: Isolate parallel work by room and worktree

The host SHALL explicitly start collaboration on a dedicated shared branch at a pinned Git commit. Each participant who enables editing SHALL have an isolated working branch based on that revision. Agent actions SHALL be scoped to the participant's assigned worktree. Repo City SHALL preserve existing checked-out branches and uncommitted changes when setting up the collaboration. Browsers and other clients without a writable worktree MAY inspect published changes.

#### Scenario: Two participants begin parallel work

- **GIVEN** a room pins a comparison and two participants enable editing
- **WHEN** each starts agent work
- **THEN** each agent edits its own worktree and both worktrees start from the room's accepted revision

### Requirement: Publish and inspect change sets through MCP

Repo City SHALL provide MCP actions to publish a change set from the assigned room worktree, inspect available and accepted revisions, and request a worktree update. A publication SHALL identify the room, repository, worktree, publisher, base, and tip. Publishing SHALL require an authorized action and share only the selected Git changes. The room SHALL distinguish published changes, integration candidates, and accepted revisions. Clients SHALL obtain source and diffs through their own authorized Git access. MetaMesh room events SHALL carry only the metadata required to identify the published changes.

#### Scenario: An agent publishes a change set

- **GIVEN** a participant has committed changes on their room branch
- **WHEN** the authorized agent publishes that change set through MCP
- **THEN** room participants see its author and status, and participants with Git access can inspect its diff

### Requirement: Advance the shared branch after verification

Repo City SHALL integrate published changes in an isolated candidate based on the current accepted revision. The configured checks SHALL run for the exact candidate revision. Successful checks SHALL automatically advance the dedicated shared branch only if its current tip still equals the candidate's tested base. If the branch advances concurrently, Repo City SHALL rebuild the candidate and run checks again. A conflict or failed check SHALL keep the shared branch at its accepted tip and show the affected changes and status.

#### Scenario: Two compatible changes pass checks

- **GIVEN** two participants publish compatible changes from the same accepted revision
- **WHEN** their combined integration candidate passes the configured checks
- **THEN** Repo City advances the dedicated shared branch to the tested commit and makes that update available to each worktree

#### Scenario: The shared branch moves before publication

- **GIVEN** an integration candidate passed checks against an earlier accepted revision
- **WHEN** the shared branch advances before the candidate can be published
- **THEN** Repo City integrates against the new accepted revision and rechecks the combined result before publishing

### Requirement: Let each worktree accept updates manually or automatically

Repo City SHALL show available updates in the room and surface a notification with **Accept**, **Defer**, and **Always accept** actions. Settings SHALL expose the same automatic acceptance preference. **Always accept** SHALL enable automatic acceptance for this room and worktree and apply the pending update when safe. With automatic acceptance enabled, Repo City SHALL apply newer accepted revisions without prompting for each update. An active edit, dirty worktree, conflict, or missing Git access SHALL leave the update pending and preserve the participant's work. Repo City SHALL automatically retry safe pending updates when the blocking condition clears. Participant updates SHALL preserve local commits and avoid rewriting branch history.

#### Scenario: A participant enables automatic acceptance from a notification

- **GIVEN** an accepted update is available for a participant with automatic acceptance disabled
- **WHEN** the participant chooses **Always accept** in the notification
- **THEN** the current update applies when safe, the setting is enabled for that worktree, and further safe updates apply without an additional prompt

#### Scenario: An update arrives while a participant has uncommitted work

- **GIVEN** a participant enabled automatic acceptance and is editing their assigned worktree
- **WHEN** the room accepts a new shared revision
- **THEN** Repo City keeps the update pending, explains the blocker in the room, and applies the revision once the worktree can update safely
