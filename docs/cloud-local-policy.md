# Git-only local execution policy

When a repository opts into `localPolicy: "git-only"`, Aether keeps managed integration, automatic checks and builds off this PC. The active policy comes from the Cloud Integration record saved by Aether, not a fresh read of `.aether/cloud.json`. A file that says `standard` does not override a saved Git-only policy. Check the project's Cloud Integration status for its enabled state and policy. Linked worktrees inherit the repository policy.

## Request one local run

1. Name the intended project in chat or select it, then type **«quiero recompilar en local»** to build the current checkout, or **«verifica en local»** for a check. These are separate requests. A bare “compile”, a failed cloud job, a quoted example or an earlier permission does not qualify.
2. Review the **one-time local** card: folder, command, every declared step, variables and time limit. Existing plan, edits/commands switch, project, command and safety checks still apply. If the switch was off, enabling it does not authorize the build; repeat the specific request.
3. Confirm in writing or decline. Aether uses its normal bounded local executor. Voice, an agent or a model cannot supply the confirmation. If the recipe or the approved project record changes before confirmation, ask again.

For a build, `run_command` selects `build.steps` from the local [project recipe](../.aether/project.json). In Aether this is `node scripts/verify.mjs release`. No declared build means no local build. Checks use `verify.quick`, `verify.full` or an existing allowed test command. No cloud setup steps are run locally. These steps can execute project code and write files; inspect them before accepting.

This runs **only what is already in that checkout**. It does not bring in other branches, integrate, publish, change `git-only`, or turn a local result into external evidence. New runs require new requests and confirmations.

## What remains available

**In the interactive chat, the request you type is the confirmation**: each item below runs as one of its steps, without a card. A supervised host still asks in writing for each one.

- Lightweight, read-only Git inspection through Aether's command tool (status, diff, log, show, branch listing, top-level/prefix lookup, and worktree listing).
- In chat, `project_process` can [switch to an existing local branch or update the current branch](aether-chat-processes.md#cambiar-de-rama-o-traer-cambios). Request `git switch <branch>` or `git pull`. Both require a clean working tree and recheck the repository before starting. Pull only fast-forwards the current branch from its verified GitHub HTTPS `origin`. This does not enable arbitrary Git commands, builds or servers through `project_process`.
- Aether's file edits.
- [Orders](aether-encargos.md) (*encargos*): agents, then the join of their branches, checks and the branch you named, up to the end. Branches are joined with plain Git in a folder of the order, nothing of the project runs on this PC, and checks and builds go to the cloud. An order that asks for them here, or names no place, asks you first. A cloud failure never moves the work to this PC.
- [Stage or commit selected files](aether-chat-processes.md#elegir-archivos-y-crear-un-commit) through `project_process`. Use `git add` with explicit paths for new files, then `git commit` with the intended paths and message. Unrelated staged files stay out of the commit.
- Delegated missions. Git-only mission instructions require committed work, the exact commit SHA, a concise summary, honest observed check results and pending checks, and prohibit agents from integrating or publishing on their own.
- [Merge a named local branch](aether-chat-processes.md#fusionar-ramas-locales) into the clean, checked-out branch with `git merge <branch>` through `project_process`, one source at a time. Aether checks both tips and probes for conflicts before merging. This does not publish or run project verification.
- Read-only integration plans report the managed restriction even when Git finds no blockers. To merge a single local branch, ask **«Fusiona la rama feature/ui en main sin pruebas ni recompilación»**. Aether keeps the source branch and its worktree.

For one eligible worktree branch named in `only`, with merge strategy, explicit `verify: "none"` and no rebuild, the plan shows `manualAlternative`. Applying those arguments runs that same manual merge in the checked-out base. It never switches branches, publishes or cleans up. Batch, rebase, discard, verification and build requests cannot use this exception. Cloud validation, mission `/merge` and scheduled integration are unchanged.

## Limits

This is an Aether chat policy, not a terminal sandbox. It does not block direct terminal commands, independent worktree CLI use, commands run by another application, or work performed by an agent outside Aether's local execution path. It does not itself start or authorize external validation or publication. Aether rechecks policy before executing a confirmed check or integration, but cannot control other processes.
