## 1. Git and room state

- [ ] 1.1 Model the dedicated shared branch, accepted revision, assigned worktrees, and published change sets on the room transport.
- [ ] 1.2 Provision participant branches and worktrees after explicit activation. Verify existing branches, worktrees, and uncommitted changes are preserved.
- [ ] 1.3 Integrate changes in a disposable candidate, verify its exact commit, and atomically advance the shared branch. Verify conflicts, failed checks, and concurrent advancement.

## 2. MCP and update controls

- [ ] 2.1 Expose scoped MCP actions to publish a change set, inspect updates, and update the assigned worktree. Verify unauthorized worktrees and inaccessible Git objects are rejected.
- [ ] 2.2 Show change status and available diffs. Add Accept, Defer, and Always accept to the update notification and persist the equivalent setting per room and worktree.
- [ ] 2.3 Verify safe automatic acceptance, visible pending conflicts and dirty worktrees, and automatic retry when safe. Inspect desktop controls and verify browser read-only behavior.
