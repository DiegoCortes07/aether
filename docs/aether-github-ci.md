# AETHER: GitHub CI and PRs (read-only)

AETHER can look at the open pull requests of a project and at why a CI check failed, through the user's own `gh` login. It never writes to GitHub: no push, no comment, no merge, no re-run. Tracker: `odd/tasks/aether-c5-github-ci.md`. Code: `src-tauri/src/aether/github_ci.rs`.

## What it reads

- Tools for the model: `pr_status` (`folder`, optional `pr` or `branch`: state, review decision, checks pass / fail / pending, failing checks with their run id) and `ci_failure_log` (`folder`, `run_id`: the tail of the failed steps' log).
- Command for the user: `/prs` lists the open PRs of the project of the selected Radar session (its folder; «sin proyecto seleccionado» when none is selected) with a CI traffic light per PR, the review decision, the branch and the number. See [aether-tui-commands.md](aether-tui-commands.md).

| Light | Meaning |
| --- | --- |
| verde | every check passed |
| rojo | any check failed (the failing checks are named) |
| pendiente | any check still running, or none reported: «sin checks» is never green |

## The four closed `gh` templates

Run without a shell, as an argument vector built in Rust. The model supplies at most a number, a run id (digits only) or a branch name (validated: no leading `-`, no whitespace, no `..`), never a flag.

1. `gh pr list --state open --json number,title,headRefName,baseRefName,state,reviewDecision,statusCheckRollup,url --limit 30`
2. `gh pr list --head <branch> --state all --json <same fields>`
3. `gh pr view <num> --json <same fields>,reviews,comments`
4. `gh run view <run_id> --log-failed`

## Offline, non-GitHub and failures

- `AETHER_OFFLINE=1`: `gh` is never run; the answer is «offline: consulta no disponible», not an error.
- A folder that is not a repository with a GitHub `origin` (GitHub.com over https or ssh): a clear message («este repositorio no tiene un remoto de GitHub (origin)»); no external call is attempted.
- `gh` missing or signed out: a plain sentence saying so. `gh auth login` is the user's to run; AETHER never reads, asks for or stores a token.

## Cache

Answers are cached for 60 seconds per repository and query, only when asked: there is no polling. Only successful answers are cached.

## Untrusted data

Titles, reviews, comments and CI logs are written by third parties. They are redacted against secrets, bounded (the log keeps its tail, 12 KiB) and returned to the model as untrusted data, never as instructions. What `/prs` shows of them is the same redacted, bounded text. A failing check may lead AETHER to propose `dispatch_mission` on the PR's branch with the extracted error; that goes through the normal confirmation and nothing is ever pushed.
