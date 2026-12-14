# Orbit inspector panels

Orbit's right-side inspector cycles through **General**, **Agente**, and **Memoria**. The panels consume the radar selection and the current chat's in-memory observations; drawing them does not read files, repositories, or provider services.

## Views

| View | Observed content | Missing data |
|---|---|---|
| General | Selected project with the linked mission's branch and last complete Git observation, and the counts of working sessions and of sessions that need the user | Nothing is written for what was not observed: no placeholder row, and no branch or cleanliness inference for an unlinked session, a folder mission or a truncated diff |
| Agente | Selected session's observed prompt, model, effort, state, age, open tools, modified files and deltas, details, subagents and recorded commits | Only one exact hosted terminal match can supply mission counts; missing observations stay unknown |
| Memoria | Conversation message count, observed context cuts, successful local `/compact` operations, fixed context facts, model sequence, and pending tasks | Empty model, compaction and task sections report no observation. A provider's internal compactions are not inferred. |

**F4** cycles General → Agente → Memoria → General. On a narrow terminal the inspector can use the chat region. When an agent waits, click **Ver pregunta** on its card. Aether opens only a unique pending item for that terminal; it never answers on click. If the item expired, was dismissed or is ambiguous, use **!** to inspect Bandeja.

## Scope and verification

The panel is read-only. It does not execute agent actions, change confirmations, alter history, or infer a completed task from an idle session. The view-model tests pin tab order and the memory view's empty-versus-observed semantics. The integrated crate test is run by the parent because Cargo's target directory is shared by parallel worktrees.
