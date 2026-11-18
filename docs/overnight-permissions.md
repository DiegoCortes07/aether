# Overnight permissions (S1)

## Explicit local instructions

A typed `/send` (`message_agent`) instruction no longer asks for a second yes when all of these hold:

- The original text passes the existing `policy::is_task_text` rule: plain, non-approval-shaped text, up to 800 characters, with `Danger::None`.
- Radar identifies the live agent through its feed ownership, not just a native launch placeholder.
- Its folder passes `projects::guarded` using saved roots only, `mission_repo_allowed`, and the canonical strict-inside-root check. Seen events alone do not authorize local writes; a root itself is not a project.
- Neither the event feed nor the terminal screen indicates a permission question. An unreadable screen retains confirmation.

The command then uses the existing supervised single-use token and execution path. The audit records one explicitly approved action before writing, and execution rechecks terminal ownership. This does not enable autonomy settings, consume an automatic-action rate slot, or change model proposals.

## Retained confirmations and denials

Destructive instructions (`rm -rf`, `git reset --hard`, `git clean -fd`), external/network/publication instructions (`git push --force`, `npm publish`), administrator operations (`sudo`), and secret-file mentions retain their existing danger confirmation. Credential transmission and download-and-execute forms remain denied. Short approval answers such as `yes`, permission prompts, unobserved native owners, outside-root folders, secret ancestors such as Windows AppData, and shell/control syntax do not take the local shortcut.

`/approve`, stop/restart/forget, merge, and discard retain their existing guards. In particular, discarding uncommitted work still requires the danger phrase. This is not blanket approval of an agent's tools or a shell-command parser: `Danger` remains a conservative heuristic, and the terminal host still enforces owner/profile checks. Prompt observations are snapshots, not atomic proof of the agent's next input mode.

## Typed launches and missions

`direct::run_direct` carries a code-owned `LaunchAuthorization::Typed`, never a JSON field, model explanation, or telemetry-derived approval. A typed `/new` in a canonical saved project runs without another yes when its original task is plain and safe. Omitting the task means launch only: no followup is queued, no task audit is written, and the result says `sin tarea`. An explicitly empty task still asks what work is intended; model launches always require a task.

Launches still issue and consume the existing single-use proposal token with an explicitly approved audit row. A risk discovered by the proposal gate retains confirmation. Profile validation and host-side ACK are unchanged; requesting a profile is not proof it bound successfully.

Routine missions use the existing audited operation path after validation. Both the canonical repository and the planned destination must be inside saved roots. If only the repository itself is a saved root, its sibling worktree destination is not implicitly authorized: the mission still asks. Model missions additionally require effective `auto_spawn` and `auto_message` settings. Neither model wording nor display-only external worktree associations grant permission.

## Root causes

`direct::run_direct` forced typed messages and launches through confirmation-only routes even after the user specified the operation. `first_task` also mixed task risk with autonomy settings, while `dispatch_mission` unconditionally asked. Explicit typed provenance now distinguishes approval of a routine local operation from permission to perform arbitrary model proposals. Destructive/network/admin/secret tasks and unknown scope do not take the shortcut.

Verification uses mocked terminal hosts and synthetic local fixtures; it does not demonstrate execution by real Claude, Codex, or Gentle Shell agents.
