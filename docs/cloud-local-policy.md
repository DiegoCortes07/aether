# Git-only local execution policy

When a repository opts into the Cloud Integration profile with `localPolicy: "git-only"`, Aether chat refuses its own local branch integration, integration verification, rebuild, and project checks. The project profile is resolved through the repository root so linked Git worktrees inherit the opt-in. Projects without the opt-in keep their existing behavior.

## What remains available

- Lightweight, read-only Git inspection through Aether's command tool (status, diff, log, show, branch listing, top-level/prefix lookup, and worktree listing).
- Aether's existing edit and confirmation flows.
- Delegated missions. Git-only mission instructions require committed work, the exact commit SHA, a concise summary, honest observed check results and pending checks, and prohibit agents from integrating or publishing on their own.
- Read-only integration planning; applying that plan is refused for an opted-in project.

## Limits

This is an Aether chat policy, not a terminal sandbox. It does not block direct terminal commands, independent worktree CLI use, commands run by another application, or work performed by an agent outside Aether's local execution path. It does not itself start or authorize external validation or publication. Aether rechecks policy before executing a confirmed check or integration, but cannot control other processes.
