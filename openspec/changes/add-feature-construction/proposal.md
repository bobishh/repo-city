## Why

Repo City shows a checkout and its agent dialogue, but a person coordinating a feature still has to reconstruct the goal, the approved plan, who owns each task, and why work is blocked. Starting a new file from the city also requires leaving the editor for the terminal.

## What Changes

- Add Feature Planning mode to the existing City. The user supplies a goal; a dedicated Architect subagent proposes a plan; the user can request revisions or approve it before construction.
- Run an approved feature with one Foreman and multiple Workers. Show task ownership, verified progress, blockers, and the scoped harness events behind them.
- Increase the size of both street boards. Use the larger document board for the feature goal and checklist while planning or building, with README and staged documents still accessible.
- Add Create Path to the City on a live desktop worktree. Let the user explicitly create a file or folder and open a new text file in the existing editor.

## Capabilities

### New Capabilities

- `feature-construction` covers the planning mode, Architect, Foreman, Workers, and scoped harness activity.
- `city-boards` covers the readable City street boards and the feature view.
- `create-path` covers explicit file and directory creation and the draft-editor handoff.

## Impact

The City presentation uses the existing checkout watcher, VibePad editor, boards, native agent session, and Codex transport. The public web build gets the larger City boards. Planning with local subagents and checkout writes use native capabilities.
