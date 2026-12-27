# Git-only local execution policy

When a repository opts into `localPolicy: "git-only"`, Aether keeps managed integration, automatic checks and builds off this PC. Explicit Git operations in chat still require written approval for each change. Linked worktrees inherit the repository policy.

## Request one local run

1. Name the intended project in chat or select it, then type **«quiero recompilar en local»** to build the current checkout, or **«verifica en local»** for a check. These are separate requests. A bare “compile”, a failed cloud job, a quoted example or an earlier permission does not qualify.
2. Review the **one-time local** card: folder, command, every declared step, variables and time limit. Existing plan, edits/commands switch, project, command and safety checks still apply. If the switch was off, enabling it does not authorize the build; repeat the specific request.
3. Confirm in writing or decline. Aether uses its normal bounded local executor. Voice, an agent or a model cannot supply the confirmation. If the recipe or the approved project record changes before confirmation, ask again.

For a build, `run_command` selects `build.steps` from the local [project recipe](../.aether/project.json). In Aether this is `node scripts/verify.mjs release`. No declared build means no local build. Checks use `verify.quick`, `verify.full` or an existing allowed test command. No cloud setup steps are run locally. These steps can execute project code and write files; inspect them before accepting.

This runs **only what is already in that checkout**. It does not bring in other branches, integrate, publish, change `git-only`, or turn a local result into external evidence. New runs require new requests and confirmations.

## What remains available

- Lightweight, read-only Git inspection through Aether's command tool (status, diff, log, show, branch listing, top-level/prefix lookup, and worktree listing).
- In chat, `project_process` can [switch to an existing local branch or update the current branch](aether-chat-processes.md#cambiar-de-rama-o-traer-cambios). Request `git switch <branch>` or `git pull` and confirm each operation in writing. Both require a clean working tree and recheck the repository before starting. Pull only fast-forwards the current branch from its verified GitHub HTTPS `origin`. This does not enable arbitrary Git commands, builds or servers through `project_process`.
- Aether's existing edit and confirmation flows.
- [Stage or commit selected files](aether-chat-processes.md#elegir-archivos-y-crear-un-commit) through `project_process`. Use `git add` with explicit paths for new files, then `git commit` with the intended paths and message. Each action needs written confirmation; unrelated staged files stay out of the commit.
- Delegated missions. Git-only mission instructions require committed work, the exact commit SHA, a concise summary, honest observed check results and pending checks, and prohibit agents from integrating or publishing on their own.
- [Merge a named local branch](aether-chat-processes.md#fusionar-ramas-locales) into the clean, checked-out branch with `git merge <branch>` through `project_process`. Confirm one source at a time. Aether checks both tips and probes for conflicts after approval, before merging. This does not publish or run project verification.
- Read-only managed integration planning; applying that plan is still refused for an opted-in project.

## Limits

This is an Aether chat policy, not a terminal sandbox. It does not block direct terminal commands, independent worktree CLI use, commands run by another application, or work performed by an agent outside Aether's local execution path. It does not itself start or authorize external validation or publication. Aether rechecks policy before executing a confirmed check or integration, but cannot control other processes.
