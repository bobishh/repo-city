## Current Code

- `city_boards.rs` draws the two planes and handles scroll. The document source is the current README or a staged or shared sketch. The library provides its own placement.
- `agent_session.rs` and `agent_engine` already accept Codex app-server notifications for turns, plans, commands and output, edits, tools, approvals, and delegation. The projection accepts a registered child thread; current registration is driven by collaboration events on the primary thread. This is evidence for live events when the provider emits them. Availability of complete child transcripts and past events needs separate verification.
- VibePad already supports private text drafts and explicit Apply to file for a live worktree. The Git worktree watcher already indexes new non-ignored files. Empty directories have no Git file entry.

## Decisions

- Feature Planning is a City mode. The primary session coordinates the work. An actual Architect subagent reviews the goal and proposed plan against repository conventions, overlapping work, constraints, and acceptance criteria. The user keeps final approval. The approved plan remains the reference throughout construction.
- Use one Foreman per active feature. The Foreman follows checklist items across the work and reports evidence or blockers; assign disjoint tasks to parallel Workers. Reuse the runner's execution and permission controls. Require explicit plan approval and a start action before dispatching implementation work.
- Scope the feature to the selected local checkout, with a plan revision and task IDs connecting assignments and evidence. Keep the approved plan and task state as app data. Project the same state to VibePad and the document board.
- Scope activity to the feature's root thread and its verified descendants. Discover child IDs from harness events. Bind roles from the spawn message when the harness provides it, or from the verified child's own output. A coordinator relaying a Foreman report must cite evidence that arrived from that Foreman. Use the supported child history API when available. Keep output bounded and local, and label missing coverage explicitly. Use files and line locations reported by the harness for building links.
- Use City placement and typography for the board enlargement. Put the boards in front of the first row of buildings with a clear street approach. Preserve the shared-room projection and the alternate world placements. In solo City provide a way to switch between the feature and repository documents.
- Create Path is an explicit worktree operation, available from the City actions menu, including empty street space. Validate a repository-relative path, reject existing destinations and symlinks, and use exclusive creation for files and directories. Require an existing directory as parent so the user can create nested directories in explicit steps. The existing editor opens for a new non-ignored file once its worktree entry appears. The creation result confirms empty directories and paths outside the city index immediately.

## Release Verification

Verify planning, child attribution, scope changes, board readability and Create Path on desktop. Verify the larger City boards in the production web build. Verify the published web revision and the applicable desktop build artifacts through the repository release workflow.
