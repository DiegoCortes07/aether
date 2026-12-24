# Aether agent-branch integration discovery

The multi-project integration planner finds local agent work; it does not execute it.

## Discovery rules

- Automatic discovery is bounded to saved/known projects and direct Git-project children of saved roots. It does not recursively scan a user's filesystem.
- Every candidate goes through Aether's existing allowed-project guard before repository inspection. Explicit folders remain ordered; an explicitly empty list stays empty.
- Eligible refs use recognizable agent namespaces (`aether/`, `agent/`, `agents/`, `mission/`, and supported agent names). Aether mission records also contribute their exact project/branch association, including settled prior runs.
- Active mission branches are blockers. Human-looking branches outside those namespaces are not selected. A branch already integrated is not proposed for cleanup.

## Integration plan safety

Each project plan requests `main`, merge strategy, full verification, all selected branches, retained worktrees, and no ignored-file discard. Missing verification or any planner blocker is reported rather than weakened. The plan carries the observed base and branch commit IDs so approval-time code can compare them and rebuild the plan. Applying integrations, approval, concurrency, and final guards belong to the caller; discovery itself does not write Git state or push.
