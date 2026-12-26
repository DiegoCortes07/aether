# Working on Aether

**Edit locally. Test, fix and build on a separate machine. Deliver the verified result on `develop`.**
This policy applies to this repository and its worktrees, not to other projects managed by Aether.

## Local work (default)

- Read and edit code, tests and docs. Inspect the diff and use lightweight Git checks such as `git diff --check`. Keep changes on the assigned topic branch.
- Do not install dependencies, run tests, compile, or start verification, integration or rebuild jobs on the user's PC. This includes focused tests, `cargo check`, `npm test` and `verify --quick`. Do not queue them through another local agent. A generic handoff checklist is not an explicit request to run locally.
- Report the branch, exact commit (or uncommitted changes), checks actually performed and **remote validation pending**. Do not claim the branch is verified or ready to integrate.
- If the execution location is unclear, stay in local mode. Only an explicit user request for a particular local run overrides this default.

## External validation

Use this role only when the user assigns the work to a separate build machine. Follow the [handoff procedure](docs/development.md#validación-en-otra-máquina). Confirm that the requested source commits are available there; never silently test a stale checkout.

1. Prepare an isolated candidate containing the requested work and any existing `develop` history. Do not replace existing work. Coordinate a single writer for `develop`.
2. Run the full project tests and build all release binaries. Fix failures in scope, commit the fixes and repeat both checks on the final candidate. Report blockers and missing platform coverage.
3. Only advance `develop` to the exact tested commit when all required checks passed and the update is authorized. If the branch moved, reconcile and revalidate. Never force-push or update `main` as part of validation.

These instructions do not authorize a transfer, remote access, a push, publishing packages or using credentials. If the external environment is unavailable, report what is missing; do not fall back to the user's PC.
