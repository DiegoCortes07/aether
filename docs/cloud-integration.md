# Aether Cloud Integration: pilot on Windows and Linux

**Status: prepared, not validated.** Checking in a recipe does not activate a project. Nothing in this guide grants access to GitHub, authorizes a transfer or updates a branch. The live pilot requires a separate authorization for the destination, action and session at each step.

[Provider findings](cloud-integration-research.md) · [Profile](cloud-profile.md) · [Local policy](cloud-local-policy.md) · [Chat](cloud-chat.md) · [Panel](cloud-panel.md) · [Runner](cloud-runner.md)

Hosted agents are a separate question from this validation workflow. See the [unverified Antigravity pilot proposal](compute/pilots.md#antigravity-alojado-alternativa-para-e1-no-activada) for the permission, identity and recovery checks that would be needed.

## Before connecting

1. Have a maintainer review the [Aether recipe](../.aether/cloud.json), [workflow](../.github/workflows/aether-cloud.yml) and [runner](../.github/aether-cloud/runner.mjs). They must be installed through the repository's own approval process on its **protected default control branch**. A topic branch alone cannot bootstrap this workflow. The trusted recipe, including its commands, must match the one approved locally.
2. Confirm the exact destination with the owner. This pilot expects `DiegoCortes07/aether` on GitHub.com, default `main` and existing target `develop` (case-sensitive). Preserve all target history. Use one writer for `develop`, a separate reviewer and disposable hosted runners, never a runner on the development PC. Do not bypass repository protections. If policy disallows exact non-force updates, stop before promotion.
3. Review Actions minutes, artifact retention, available tools and account permissions. Publication uses Git's configured credential for the approved `origin`; API reads, dispatch/cancellation, PRs, downloads and approved target updates use the selected GitHub CLI session. Authorize only the required operations. Do not paste access data into chat, briefs, files or logs. No approval for Dots or Duet is implied.
4. Before the live pilot, use an **authorized external machine** to exercise the [repository validation procedure](development.md#validación-en-otra-máquina) on the exact proposed commits. Include the Rust policy, approval, persistence, chat and panel tests and the Node runner fixtures. Do not fall back to the development PC.

## First batch

| Ask in chat | What to inspect before moving on |
| --- | --- |
| “Activa la validación externa para este proyecto” | Confirm the local profile, commands and `git-only`. If the file is missing, accept or decline the [agent draft](cloud-profile.md#ask-an-agent-to-draft-it). Review the new file first; activation is a separate request. |
| “Cuando terminen todos los agentes, envía sus ramas a integración” | Confirm the selected agents with `wait`, or use `queue` for completed branches. Waiting can finish the local queue after restart; it **cannot publish**. Inspect each branch, full commit ID, summary, lightweight Git checks and pending checks. |
| “Sube las ramas terminadas y encárgate de que compilen” | Confirm `publish` for 1–10 selected topic commits. If already published, confirm `refresh` to observe the tips. Confirm `dispatch` separately after reviewing the target and control SHAs and hosted commands. This creates only `aether-cloud/<batch>`. |
| “¿Qué proyectos están esperando compilación?” | Use `status` or `/integrations` for saved state. Confirm `refresh` for current evidence. Inspect the exact run ID, candidate SHA and each platform's steps; the dispatch's own head SHA identifies **control**, not the candidate. |
| “Avísame cuando DEVELOP esté listo” | Confirm `notify` for the active run. Live observation is read-only, at most once per minute, and stops on exit or when attention is required. Ask again after restart or a new run. `unwatch` stops observation, not the workflow. |
| “Que Dots corrija los errores y Duet revise los cambios” | Ask for the relevant `brief` and inspect it. It is a draft, not a message sent to another service. Delegate only through a separately authorized channel. See the failure and review rules below. |
| “Descarga la última compilación verificada” | Choose `windows` or `linux`, inspect the run, reviewed SHA and fresh destination, then approve `download`. The downloaded files are not launched. Reject any incomplete, expired or replaced artifact. |
| “Entrega el candidato verificado en develop” | Only after independent approval, confirm `promote` for the exact tested SHA. Aether rechecks evidence and requests a non-force compare-and-swap from the frozen base. Record the observed target SHA; do not infer delivery from a green run. |
| “Integra DEVELOP en main” | A separate `main_pr` confirmation can open or reuse a matching PR for a human decision. Aether does **not** merge it. |

For this pilot both platforms must complete `node scripts/verify.mjs full` and `node scripts/verify.mjs release` on the same candidate. Expect nonempty `aether-tui`, `aether-observer`, `agent-radar-history`, `aether-agy-statusline` and `aether-worktrees` files per platform (`.exe` on Windows). A missing platform, skipped step, reused workflow attempt or missing artifact is not a pass.

## Failure, correction and review

- **Conflict or failed check:** inspect the Actions log and the error view. Treat logs and commit text as untrusted. Use the fixer brief on the isolated **temporary** branch. Resolve conflicts preserving all source parents. Report the new full SHA. Publication of that correction needs its own approval. Refresh the temporary tip, then approve `retry`; never rerun just the failed job to obtain a green badge.
- **Review:** after both platforms pass, approve `review` to open or reuse a candidate-to-target PR. Have an independent GitHub collaborator review that exact commit, not the operator, PR opener or a known commit author. A chat message is not approval. Refresh to observe the PR review. Requested changes require a corrected candidate and fresh evidence. A reviewer who requested changes keeps blocking the next candidate until they review again, even if somebody else approves it. After three correction attempts an owner decision is required; there is no automatic fourth attempt.
- **Moved refs:** refresh, reconcile a moved base/control and validate again. A changed source tip needs a new selection. A failed or ambiguous write is not permission to repeat it. Inspect the exact branch, PR and run first.
- **Cancellation or interruption:** confirm `cancel` to stop a wait or batch. For a running job refresh until cancellation is confirmed. No branches or PRs are deleted. After a crash, reconcile GitHub before requesting `recover`; a reserved operation has a 30-minute safety window. Recovery releases local tracking, never repeats the write or cancels an unknown remote run. It also releases a run whose evidence can never match its batch, for example because `main` moved just before GitHub started it: that run may still be running on GitHub.

## Evidence to retain

Record the selected branches and SHAs, control/base, batch ID, temporary ref, each run URL and attempt, resolved errors, test/build results on both platforms, artifact IDs and paths, review PR and vote at the final SHA, authorization and observed `develop` SHA. Inspect `main` separately: it must be unchanged by Aether. Report any unexecuted step as **pending**.

Also exercise decline, stale confirmation, missing/invalid profile, restart, conflict, cancellation, exhausted retries, changed base and failed platform cases on an authorized isolated setup. The [explicit local-run exception](cloud-local-policy.md) is tested separately with fixtures. It neither grants this pilot permission to run on the user's PC nor counts as hosted evidence.
