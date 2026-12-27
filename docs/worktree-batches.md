# Batched local worktree integration

`integrate_agent_projects` keeps its existing `all_projects` and `folders` scopes. For a narrower batch that includes a human-named branch, pass `projects` with each repository and its exact, nonempty branch list:

```json
{
  "projects": [
    { "folder": "C:/work/app", "branches": ["agent/task-123", "feature/reviewed"] },
    { "folder": "C:/work/tools", "branches": ["codex/fix-456"] }
  ]
}
```

The selection is sealed as one local approval. Each branch must be pending and checked out in a linked worktree; repeated repository roots, duplicate branches, missing branches, or any scope mixed with `projects` are refused rather than widened. Every selected project uses its own full verification plan against local `main`. Branches and worktrees are kept; this flow does not push or discard uncommitted work. Busy, dirty, policy-blocked, or otherwise unsafe branches remain excluded and are reported per project.
