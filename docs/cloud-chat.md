# Cloud operations from chat

Cloud integration is available only when a request is about external validation, queued deliveries, hosted runs, review, or verified downloads. Unrelated conversations do not receive this tool or its instructions.

## Ask for an operation

Ask in chat or open [the panel](cloud-panel.md) with `/integrations`. These are examples of the internal tool arguments, **not** slash commands:

```json
{"action":"status"}
{"action":"draft","folder":"C:\\src\\NewProject"}
{"action":"brief","folder":"C:\\src\\Aether"}
{"action":"queue","folder":"C:\\src\\Aether","branches":["feature/example"]}
{"action":"dispatch","folder":"C:\\src\\Aether","branches":["feature/example"]}
{"action":"download","folder":"C:\\src\\Aether","platform":"windows"}
```

`status` can list all enabled projects and needs no folder. `brief` and every other action require an absolute primary-repository folder. `branches` selects topic branches; `platform` names a configured platform. The action names are `status`, `brief`, `draft`, `enable`, `disable`, `queue`, `wait`, `remove`, `publish`, `refresh`, `dispatch`, `retry`, `review`, `promote`, `cancel`, `notify`, `unwatch`, `download`, `main_pr`, and `recover`.

Ask “Que un agente prepare `.aether/cloud.json` para este proyecto” to request a [draft](cloud-profile.md#ask-an-agent-to-draft-it). `draft` also accepts a saved project folder without Git. It is not an external correction `brief` and never enables Cloud.

## Safety and limits

Local `status` and `brief` snapshots do not contact an account or mutate state. Every other operation, including remote reads, asks for explicit typed user confirmation. A model's tool call is only a proposal; it cannot approve itself. Plan mode refuses Cloud actions. Stopped or expired work cannot proceed. Cloud/DEVELOP requests never fall back to legacy local `worktrees_integrate_apply`; local worktree tools remain available for ordinary local requests. `main_pr` is a request about the configured manual-control branch, not authorization to update it. Hosted operations can publish code or incur provider charges; inspect the confirmation card before approving.

Natural-language examples: “Activa la validación externa para este proyecto”, “Cuando terminen todos los agentes, envía sus ramas a integración”, “Que Dots corrija los errores y Duet revise los cambios”, “Avísame cuando DEVELOP esté listo”, and “Integra DEVELOP en main”. English equivalents include “enable external validation”, “queue the agents' branches”, “have Dots fix and Duet review”, “notify me when DEVELOP is ready”, and “integrate DEVELOP into main”. These are intent examples, not standing authorization.

The adapter does not execute commands locally as a substitute for hosted CI. For a separate, [one-time local build or check](cloud-local-policy.md), type «quiero recompilar en local» or «verifica en local» and inspect the written confirmation. This does not change the batch status.
