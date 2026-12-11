## Why

Participants and agents working in the same Repo City room need to share and integrate parallel changes while keeping each participant's in-progress edits safe.

## What Changes

- Start collaborative work from a common Git commit and provision an isolated branch for each participating worktree.
- Let agents use MCP to publish a change set, inspect the room's accepted revision, and update their assigned worktree. Show published diffs and integration status in the room.
- Advance the shared branch automatically after the exact integration candidate passes the room's configured checks.
- Let participants accept or defer available updates. Offer automatic acceptance in settings and an always-accept action in the update notification.

## Capabilities

### New Capabilities

- `room-branch-collaboration` defines the Git and MCP workflow for changes produced in a multiplayer room.

### Modified Capabilities

## Impact

Git owns branches, commits, and integration. The room shares change identities and status. Git access and the participant's settings govern which changes they can inspect or apply.
