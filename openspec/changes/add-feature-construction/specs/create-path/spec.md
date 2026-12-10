## ADDED Requirements

### Requirement: Create a file or folder through the City

Repo City SHALL offer Create Path in the City on an active live desktop worktree. The user SHALL choose File or Folder, enter a repository-relative path and explicitly confirm. Repo City SHALL require an existing parent directory within the checkout and refuse invalid, occupied, metadata or symlink paths. A failed operation SHALL leave the dialog editable and display a reason.

#### Scenario: Create and edit a new file

- **GIVEN** the City is displaying a live worktree with an indexed source directory
- **WHEN** the user confirms a new file path in that directory
- **THEN** the worktree contains a new empty file, its building appears when indexed, and Repo City opens its VibePad editor
- **AND** the user can type code and explicitly apply the draft to that file

#### Scenario: Create an empty directory

- **WHEN** the user confirms a new folder path
- **THEN** Repo City confirms the folder exists and the user can use it as a parent for a later Create Path operation

#### Scenario: A path is occupied or escapes the checkout

- **WHEN** the user supplies an occupied path, an absolute path, traversal, or a path through a symlink
- **THEN** Repo City displays the reason, preserves the entered path, and leaves existing files and folders intact

#### Scenario: The current view is read only

- **WHEN** the user is in the browser or inspecting a pinned desktop revision
- **THEN** Create Path is unavailable and the user can still work with private drafts
