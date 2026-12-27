# Approve a set of actions once

Ask for the group together, for example “oculta todos esos agentes” or “lanza ambos agentes, cada uno con su tarea”. Review the numbered targets, tasks and effects. A typed **sí** covers only that list. **No** cancels it. If any item requires an exact phrase, the whole group waits for that phrase.

For [worktrees in several projects](worktree-batches.md), review each project's branches and local main before approving. A job starting is not a successful verification: use `agent_integration_status` for the per-project outcome.

## Tool selection

Use one `batch_actions` call for 2–16 independent actions. Supply the same arguments as for each standalone tool. For example:

```json
{"actions":[
  {"tool":"hide_agent","args":{"session":"session-a"}},
  {"tool":"hide_agent","args":{"session":"session-b"}}
]}
```

Read the tool schema for supported planners. Prefer `targets` for the same message or stop, and `integrate_agent_projects` for worktrees going into main. Do not nest batches. An invalid proposal stops preparation. After approval each item runs through its ordinary checks; failures are reported independently, without rolling back successful items. Dependent steps, separate decisions and typed-only commands stay outside model batches.
